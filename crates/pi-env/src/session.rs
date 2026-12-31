//! The daemon process of one session: its stdin writer, stdout frame reader, stderr log, exit watch, and pings.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;

use ring::rand::{SecureRandom, SystemRandom};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot};

use crate::connection::{ConnectionOptions, Inner, PING_INTERVAL, RemoteError, Session, lock};
use crate::frame::FrameReader;
use crate::stderr_tail::{Utf8Stream, push_tail};

pub(crate) fn write_frame(session: &Session, bytes: Vec<u8>) {
    if session.live.load(Ordering::SeqCst)
        && let Some(writer) = lock(&session.writer).as_ref()
    {
        let _ = writer.send(bytes);
    }
}

pub(crate) fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    let _ = SystemRandom::new().fill(&mut buffer);
    buffer.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn teardown(inner: &Weak<Inner>, session: &Arc<Session>, error: RemoteError) {
    match inner.upgrade() {
        Some(inner) => inner.teardown(session, error),
        None => {
            session.teardown(error);
        }
    }
}

/// Spawn `command serve --token <hex>` and the tasks that serve its pipes.
pub(crate) fn start_session(
    inner: Weak<Inner>,
    options: &ConnectionOptions,
    command: &[String],
    id: u64,
) -> Result<Arc<Session>, RemoteError> {
    let Some((program, args)) = command.split_first() else {
        return Err(RemoteError::with("spawn_error", "No daemon command", false));
    };
    let token = random_hex(16);
    let mut child = Command::new(program)
        .args(args)
        .args(["serve", "--token", &token])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| RemoteError::with("spawn_error", &error.to_string(), true))?;
    let (writer, mut outgoing) = mpsc::unbounded_channel::<Vec<u8>>();
    let (kill, killed) = oneshot::channel();
    let session = Arc::new(Session {
        id,
        pending: Mutex::new(HashMap::new()),
        live: AtomicBool::new(true),
        writer: Mutex::new(Some(writer)),
        kill: Mutex::new(Some(kill)),
        last_seen: Mutex::new(Instant::now()),
        ready: AtomicBool::new(false),
        stderr_tail: Mutex::default(),
        ended: Mutex::default(),
    });
    let (mut stdin, mut stdout, mut stderr) =
        (child.stdin.take().expect("piped"), child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));
    tokio::spawn(async move {
        while let Some(bytes) = outgoing.recv().await {
            if stdin.write_all(&bytes).await.is_err() {
                break;
            }
        }
        let _ = stdin.shutdown().await;
    });
    let (stderr_session, stderr_log) = (session.clone(), options.on_log.clone());
    let stderr_ended = tokio::spawn(async move {
        let log = |text: String| {
            if text.is_empty() {
                return;
            }
            // Under the tail's lock, as `start` sets `ready` and clears the tail: a ready session keeps no tail.
            let mut tail = lock(&stderr_session.stderr_tail);
            if !stderr_session.ready.load(Ordering::SeqCst) {
                push_tail(&mut tail, &text);
            }
            drop(tail);
            if let Some(on_log) = &stderr_log {
                on_log(&text);
            }
        };
        let mut decoder = Utf8Stream::default();
        let mut buffer = vec![0u8; 16 * 1024];
        while let Ok(read) = stderr.read(&mut buffer).await {
            if read == 0 {
                break;
            }
            log(decoder.push(&buffer[..read]));
        }
        log(decoder.finish());
    });
    let (reader_inner, reader_session, on_log) = (inner.clone(), session.clone(), options.on_log.clone());
    let stdout_ended = tokio::spawn(async move {
        let mut frames = FrameReader::new(&token);
        let mut buffer = vec![0u8; 256 * 1024];
        let mut synced = false;
        loop {
            let read = match stdout.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(read) => read,
            };
            if !reader_session.live.load(Ordering::SeqCst) {
                return;
            }
            *lock(&reader_session.last_seen) = Instant::now();
            frames.push(&buffer[..read]);
            if !synced {
                let (found, noise) = frames.sync();
                if let (Some(noise), Some(on_log)) = (noise, &on_log) {
                    on_log(&noise);
                }
                if !found {
                    continue;
                }
                synced = true;
            }
            loop {
                match frames.next() {
                    Ok(Some(incoming)) => {
                        reader_session.dispatch(incoming.kind, incoming.id, incoming.json, incoming.payload)
                    }
                    Ok(None) => break,
                    Err(_) => {
                        teardown(&reader_inner, &reader_session, RemoteError::lost("Corrupt frame from pi-env"));
                        return;
                    }
                }
            }
        }
        // Before `hello`, the exit watch reports the end with the exit code and stderr.
        if reader_session.ready.load(Ordering::SeqCst) {
            teardown(&reader_inner, &reader_session, RemoteError::lost("pi-env connection lost"));
        }
    });
    let (exit_inner, exit_session) = (inner.clone(), session.clone());
    tokio::spawn(async move {
        let status = tokio::select! {
            status = child.wait() => status.ok(),
            _ = killed => {
                let _ = child.start_kill();
                child.wait().await.ok()
            }
        };
        // A ready session fails as soon as the daemon exits, even while a process it started keeps a pipe open.
        if exit_session.ready.load(Ordering::SeqCst) || !exit_session.live.load(Ordering::SeqCst) {
            teardown(&exit_inner, &exit_session, RemoteError::lost("pi-env connection lost"));
            return;
        }
        // Before `hello`, both pipes end first, as upstream's `close`: an answer the daemon wrote is read, and the
        // stderr tail is complete. A failure the reader found meanwhile stays the error.
        let _ = tokio::join!(stdout_ended, stderr_ended);
        let code = status.and_then(|status| status.code()).map_or("null".to_string(), |code| code.to_string());
        // `start` sets `ready` under the tail's lock, so a request sent after `hello` never gets the startup error.
        let tail = lock(&exit_session.stderr_tail);
        let error = if exit_session.ready.load(Ordering::SeqCst) {
            RemoteError::lost("pi-env connection lost")
        } else {
            RemoteError::lost(&format!("pi-env exited with code {code} before it was ready"))
        };
        teardown(&exit_inner, &exit_session, error);
        drop(tail);
    });
    let ping_session = session.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval_at(tokio::time::Instant::now() + PING_INTERVAL, PING_INTERVAL);
        loop {
            interval.tick().await;
            let Some(inner) = inner.upgrade() else { return };
            if !inner.ping(&ping_session) {
                return;
            }
        }
    });
    Ok(session)
}
