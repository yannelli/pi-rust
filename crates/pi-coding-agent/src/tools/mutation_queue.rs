//! Serializes mutations that target the same file. Different files still run in parallel.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

use futures::FutureExt;
use futures::future::{BoxFuture, Shared, join_all};
use tokio::sync::oneshot;

/// Settles once a mutation and every mutation queued before it on any of its files have finished.
type Turn = Shared<BoxFuture<'static, ()>>;

/// The last mutation queued on a file, by queue key.
static TAILS: LazyLock<Mutex<HashMap<PathBuf, (u64, Turn)>>> = LazyLock::new(Default::default);
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

/// The canonical path; a path that doesn't resolve (missing, a link loop, a name too long) is queued by its lexical
/// place, so it never fails the mutation: the lookup reports what is wrong with the place it picks.
fn queue_key(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Ends a mutation's turn, also when its future is dropped, and forgets the files it is still last on.
struct Release {
    id: u64,
    keys: Vec<PathBuf>,
    done: Option<oneshot::Sender<()>>,
}

impl Drop for Release {
    fn drop(&mut self) {
        if let Some(done) = self.done.take() {
            let _ = done.send(());
        }
        let mut tails = TAILS.lock().unwrap_or_else(|e| e.into_inner());
        for key in &self.keys {
            if tails.get(key).is_some_and(|(id, _)| *id == self.id) {
                tails.remove(key);
            }
        }
    }
}

/// Run `f` after every mutation of `path` requested before it. Waiters are served in request order.
pub async fn with_file_mutation_queue<F, Fut, T>(path: &Path, f: F) -> T
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = T>,
{
    with_file_mutation_queues(&[path.to_path_buf()], f).await
}

/// Serialize a mutation with every mutation of any of `paths` requested before it, in request order: for a tool that
/// picks its file among a path's spellings (`read_candidates`) inside `f`. The first is the path as written; the
/// others are places the lookup may pick. Operations whose files share none of these still run in parallel. The
/// mutation takes its place when the call is first polled.
pub async fn with_file_mutation_queues<F, Fut, T>(paths: &[PathBuf], f: F) -> T
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = T>,
{
    let mut keys: Vec<PathBuf> = Vec::new();
    for key in paths.iter().map(|path| queue_key(path)) {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    let (release, previous) = {
        let mut tails = TAILS.lock().unwrap_or_else(|e| e.into_inner());
        let previous: Vec<Turn> = keys.iter().filter_map(|key| tails.get(key).map(|(_, turn)| turn.clone())).collect();
        let (done, finished) = oneshot::channel::<()>();
        let before = join_all(previous.clone());
        let turn: Turn = async move {
            before.await;
            let _ = finished.await;
        }
        .boxed()
        .shared();
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        for key in &keys {
            tails.insert(key.clone(), (id, turn.clone()));
        }
        (Release { id, keys, done: Some(done) }, previous)
    };
    join_all(previous).await;
    let result = f().await;
    drop(release);
    result
}
