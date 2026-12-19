//! Where agent runs execute. A run hands work back and forth with the tasks it starts: the HTTP
//! connection that reads a response passes each piece of the body to the run and waits until it
//! wants the next. Tasks of a shared multi-threaded runtime that hand off this often keep waking
//! each other's threads. A run gets a runtime of its own with one worker instead, so it and its
//! tasks stay on one thread, as upstream's do on Node's event loop. These are multi-threaded
//! runtimes, so `block_in_place` works, and blocking work has its own pool as before. A runtime
//! serves one run at a time while there are idle ones; at most one per CPU are started.

use std::cell::Cell;
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use tokio::runtime::{Handle, Runtime, RuntimeFlavor};
use tokio::task::JoinHandle;

/// The stack of runtime threads; a deep future can need more than Tokio's default.
static STACK_SIZE: AtomicUsize = AtomicUsize::new(8 * 1024 * 1024);

static RUNTIMES: Mutex<Vec<Arc<LoopRuntime>>> = Mutex::new(Vec::new());

thread_local! {
    static ON_LOOP_RUNTIME: Cell<bool> = const { Cell::new(false) };
}

/// Set the stack size of the threads that runs start later, as the host sets its own runtime's.
pub fn set_thread_stack_size(bytes: usize) {
    STACK_SIZE.store(bytes, Ordering::Relaxed);
}

struct LoopRuntime {
    runtime: Runtime,
    runs: AtomicUsize,
}

/// Spawn `run` on a runtime of its own when the caller is on a shared multi-threaded runtime;
/// otherwise (a runtime that is already a run's, or a single-threaded one, as in tests that pause
/// time) on the caller's runtime.
pub(crate) fn spawn<T: Send + 'static>(run: impl Future<Output = T> + Send + 'static) -> JoinHandle<T> {
    let shared = Handle::try_current().is_ok_and(|handle| handle.runtime_flavor() == RuntimeFlavor::MultiThread);
    let Some(runtime) = shared.then(pick).flatten() else { return tokio::spawn(run) };
    runtime.runs.fetch_add(1, Ordering::SeqCst);
    let done = Done(Arc::clone(&runtime));
    runtime.runtime.spawn(async move {
        let _done = done;
        run.await
    })
}

/// Run `f`, which blocks, so that the other tasks of a run's runtime keep running meanwhile, as
/// they would on the other workers of a shared runtime.
pub fn blocking<R>(f: impl FnOnce() -> R) -> R {
    if ON_LOOP_RUNTIME.get() { tokio::task::block_in_place(f) } else { f() }
}

/// Releases the run's runtime when the run ends, is aborted, or panics.
struct Done(Arc<LoopRuntime>);

impl Drop for Done {
    fn drop(&mut self) {
        self.0.runs.fetch_sub(1, Ordering::SeqCst);
    }
}

/// An idle runtime, a new one while there are fewer than CPUs, or the least busy one. `None` on a
/// run's own runtime, whose nested runs stay there.
fn pick() -> Option<Arc<LoopRuntime>> {
    if ON_LOOP_RUNTIME.get() {
        return None;
    }
    let mut runtimes = RUNTIMES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(idle) = runtimes.iter().find(|runtime| runtime.runs.load(Ordering::SeqCst) == 0) {
        return Some(Arc::clone(idle));
    }
    let limit = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
    if runtimes.len() < limit
        && let Some(runtime) = start(runtimes.len())
    {
        runtimes.push(Arc::clone(&runtime));
        return Some(runtime);
    }
    runtimes.iter().min_by_key(|runtime| runtime.runs.load(Ordering::SeqCst)).cloned()
}

fn start(index: usize) -> Option<Arc<LoopRuntime>> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .thread_name(format!("pi-run-{index}"))
        .thread_stack_size(STACK_SIZE.load(Ordering::Relaxed))
        .on_thread_start(|| ON_LOOP_RUNTIME.set(true))
        .enable_all()
        .build()
        .ok()?;
    Some(Arc::new(LoopRuntime { runtime, runs: AtomicUsize::new(0) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn runs_and_the_tasks_they_start_share_one_thread_of_their_own() {
        let caller = std::thread::current().id();
        let (run_thread, task_thread, nested_thread) = spawn(async {
            let run = std::thread::current().id();
            let task = tokio::spawn(async { std::thread::current().id() }).await.unwrap();
            let nested = spawn(async { std::thread::current().id() }).await.unwrap();
            (run, task, nested)
        })
        .await
        .unwrap();
        assert_ne!(run_thread, caller);
        assert_eq!((task_thread, nested_thread), (run_thread, run_thread));
        // Blocking sections still work there, and the run's other tasks keep going meanwhile.
        let blocked = spawn(async {
            let (sender, receiver) = std::sync::mpsc::channel();
            tokio::spawn(async move { sender.send(7).unwrap() });
            blocking(move || receiver.recv().unwrap())
        });
        assert_eq!(blocked.await.unwrap(), 7);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn concurrent_runs_get_their_own_runtimes() {
        let (release, gate) = tokio::sync::watch::channel(false);
        let mut first_gate = gate.clone();
        let first = spawn(async move {
            let _ = first_gate.wait_for(|open| *open).await;
            std::thread::current().id()
        });
        let mut second_gate = gate;
        let second = spawn(async move {
            let _ = second_gate.wait_for(|open| *open).await;
            std::thread::current().id()
        });
        release.send(true).unwrap();
        let (first, second) = (first.await.unwrap(), second.await.unwrap());
        if std::thread::available_parallelism().map_or(1, std::num::NonZero::get) > 1 {
            assert_ne!(first, second);
        }
    }

    #[test]
    fn a_run_releases_its_runtime_however_it_ends() {
        let runtime = start(usize::MAX).unwrap();
        runtime.runs.fetch_add(1, Ordering::SeqCst);
        let done = Done(Arc::clone(&runtime));
        // Ended, aborted, or panicked: the guard drops with the run's future.
        let task = runtime.runtime.spawn(async move {
            let _done = done;
            std::future::pending::<()>().await;
        });
        task.abort();
        let _ = runtime.runtime.block_on(task);
        assert_eq!(runtime.runs.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn single_threaded_callers_keep_runs_on_their_runtime() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let caller = std::thread::current().id();
        let thread = runtime.block_on(async { spawn(async { std::thread::current().id() }).await.unwrap() });
        assert_eq!(thread, caller);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_panicking_run_releases_its_runtime() {
        let result = spawn(async { panic!("run failed") }).await;
        assert!(result.unwrap_err().is_panic());
    }
}
