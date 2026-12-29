//! Interrupted remote overwrites and the stagedWrite protocol.

use std::sync::Arc;
use std::task::{Context, Wake, Waker};
use std::time::Duration;

use crate::support::{ctx, environment};
use pi_chord::{AbortController, with_abort_signal};
use pi_durable::env::FileSystem;
use pi_env::{Connection, RemoteError, Reply, RequestOptions};
use serde_json::{Value, json};
use tokio::sync::Notify;

const CHUNK: usize = 512 * 1024;

#[tokio::test]
async fn abort_after_sending_the_first_chunk_preserves_the_file() {
    let (env, guard) = environment();
    let path = guard.dir.path().join("big.txt");
    std::fs::write(&path, b"before").unwrap();
    guard.connection.info().await.unwrap();
    let controller = AbortController::new();
    let context = with_abort_signal(&controller.signal(), &ctx());
    let content = vec![b'x'; CHUNK + 1];
    let mut write = env.write_file("big.txt", &content, &context);
    // With hello complete the first poll sends the opening write, but cannot yet receive its reply.
    assert!(futures::poll!(&mut write).is_pending());
    controller.abort(None);
    assert_eq!(write.await.unwrap_err().code.as_str(), "aborted");
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 6);
    assert_eq!(std::fs::read(path).unwrap(), b"before");
}

// Advance the transfer to a reply without letting it send the next request yet.
async fn wait_for_reply<F: Future + Unpin>(write: &mut F) {
    struct Ready(Notify);
    impl Wake for Ready {
        fn wake(self: Arc<Self>) {
            self.0.notify_one();
        }
    }
    let ready = Arc::new(Ready(Notify::new()));
    let waker = Waker::from(ready.clone());
    assert!(std::pin::Pin::new(write).poll(&mut Context::from_waker(&waker)).is_pending());
    tokio::time::timeout(Duration::from_secs(10), ready.0.notified()).await.unwrap();
}

#[tokio::test]
async fn disconnect_after_open_preserves_the_file() {
    let (env, guard) = environment();
    let path = guard.dir.path().join("big.txt");
    std::fs::write(&path, b"before").unwrap();
    guard.connection.info().await.unwrap();
    let content = vec![b'x'; CHUNK + 1];
    let context = ctx();
    let mut write = env.write_file("big.txt", &content, &context);
    wait_for_reply(&mut write).await;
    guard.connection.close();
    assert_eq!(write.await.unwrap_err().code.as_str(), "unknown");
    assert_eq!(std::fs::read(path).unwrap(), b"before");
}

#[tokio::test]
async fn abort_before_commit_does_not_create_the_target_or_its_parent() {
    let (env, guard) = environment();
    guard.connection.info().await.unwrap();
    let controller = AbortController::new();
    let context = with_abort_signal(&controller.signal(), &ctx());
    let content = vec![b'x'; CHUNK + 1];
    let mut write = env.write_file("new/big.txt", &content, &context);
    wait_for_reply(&mut write).await;
    wait_for_reply(&mut write).await;
    controller.abort(None);
    assert_eq!(write.await.unwrap_err().code.as_str(), "aborted");
    assert!(!guard.dir.path().join("new").exists());
}

async fn request(connection: &Connection, op: &str, json: Value, payload: &[u8]) -> Result<Reply, RemoteError> {
    let options = RequestOptions { payload: payload.to_vec(), ..Default::default() };
    connection.request(op, json.as_object().unwrap().clone(), options).await
}

#[tokio::test]
async fn dropping_the_write_discards_its_staging_buffer() {
    let (env, guard) = environment();
    let conn = &guard.connection;
    conn.info().await.unwrap();
    let context = ctx();
    let content = vec![b'x'; CHUNK + 1];
    let mut write = env.write_file("big.txt", &content, &context);
    wait_for_reply(&mut write).await;
    // The first handle of a fresh daemon is 1. Probe it without advancing the transfer.
    let probe = || request(conn, "stageChunk", json!({"handle": 1, "offset": CHUNK}), &[]);
    probe().await.unwrap();
    drop(write);
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Err(error) = probe().await {
                assert_eq!(error.code, "EBADF");
                break;
            }
        }
    })
    .await
    .unwrap();
    assert!(!guard.dir.path().join("big.txt").exists());
}

#[tokio::test]
async fn commit_writes_complete_nonoverlapping_chunks_once() {
    let (_env, guard) = environment();
    let conn = &guard.connection;
    let path = guard.dir.path().join("big.txt");
    std::fs::write(&path, b"before").unwrap();
    let write = json!({"path": path, "stage": true, "size": 9});
    let reply = request(conn, "write", write, b"abc").await.unwrap();
    let handle = &reply.json["handle"];
    let chunk = |offset| json!({"handle": handle, "offset": offset});
    request(conn, "stageChunk", chunk(6), b"ghi").await.unwrap();
    assert_eq!(request(conn, "stageChunk", chunk(5), b"xxx").await.unwrap_err().code, "EINVAL");
    request(conn, "stageChunk", chunk(3), b"def").await.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"before");
    request(conn, "commit", json!({"handle": handle}), &[]).await.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"abcdefghi");
    assert_eq!(request(conn, "commit", json!({"handle": handle}), &[]).await.unwrap_err().code, "EBADF");
}

#[tokio::test]
async fn incomplete_commit_and_close_both_discard_the_handle() {
    let (_env, guard) = environment();
    let conn = &guard.connection;
    let path = guard.dir.path().join("big.txt");
    std::fs::write(&path, b"before").unwrap();
    for op in ["commit", "close"] {
        let write = json!({"path": path, "stage": true, "size": 9});
        let reply = request(conn, "write", write, b"abc").await.unwrap();
        let handle = json!({"handle": reply.json["handle"]});
        let result = request(conn, op, handle.clone(), &[]).await;
        if op == "commit" {
            assert_eq!(result.unwrap_err().code, "EINVAL");
        } else {
            result.unwrap();
        }
        assert_eq!(request(conn, "commit", handle, &[]).await.unwrap_err().code, "EBADF");
        assert_eq!(std::fs::read(&path).unwrap(), b"before");
    }
}

#[tokio::test]
async fn legacy_overwrites_write_each_chunk_without_a_commit() {
    let (_env, guard) = environment();
    let conn = &guard.connection;
    let path = guard.dir.path().join("big.txt");
    std::fs::write(&path, b"before").unwrap();
    let mut content = vec![b'x'; CHUNK];
    let write = json!({"path": path, "append": false, "keep": true});
    let opened = request(conn, "write", write, &content).await.unwrap();
    let handle = json!({"handle": opened.json["handle"]});
    assert_eq!(std::fs::read(&path).unwrap(), content);

    request(conn, "writeChunk", handle.clone(), b"tail").await.unwrap();
    request(conn, "close", handle, &[]).await.unwrap();
    content.extend_from_slice(b"tail");
    assert_eq!(std::fs::read(path).unwrap(), content);
}

#[tokio::test]
async fn one_chunk_overwrites_and_large_appends_use_direct_writes() {
    let (env, guard) = environment();
    let path = guard.dir.path().join("big.txt");
    let content = vec![b'x'; CHUNK + 1];
    env.write_file("big.txt", &content[..CHUNK], &ctx()).await.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), &content[..CHUNK]);
    env.append_file("big.txt", &content, &ctx()).await.unwrap();
    assert_eq!(std::fs::read(path).unwrap(), vec![b'x'; 2 * CHUNK + 1]);
}
