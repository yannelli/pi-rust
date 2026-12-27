//! `worker_threads.Worker`: a new pi-js runtime on its own OS thread. The parent's JavaScript
//! builds the worker's start-up code; this runs it and reports online, output, and exit.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use rquickjs::{Ctx, Function, Object, Persistent, Value};
use serde::Deserialize;

use super::{heap_events, ports::StartupPorts, set_fn, worker_limits};
use crate::error::JsError;
use crate::runtime::convert::{bytes_to_js, error_value, throw};
use crate::runtime::state::{Message, ModuleEnvironment, state};
use crate::runtime::{JsHandle, JsRuntime, JsRuntimeOptions, OutputSink, OutputStream, UncaughtKind, report_error};

type Sender = std::sync::mpsc::Sender<Message>;
type Slot = Arc<Mutex<Option<JsHandle>>>;

static THREAD_IDS: AtomicU64 = AtomicU64::new(1);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpawnOptions {
    name: String,
    loader: bool,
    argv: Vec<String>,
    env: BTreeMap<String, String>,
    init: String,
    ports: [u64; 2],
    memory_limit: Option<usize>,
    /// Bytes allocated between GC runs, from `maxYoungGenerationSizeMb`.
    #[serde(default)]
    young_bytes: usize,
    stack_size: usize,
}

struct WorkerEntry {
    referenced: bool,
    handle: Slot,
    terminated: Arc<AtomicBool>,
    /// The worker has finished initialization and can run the entry point.
    started: Arc<AtomicBool>,
}

impl WorkerEntry {
    fn terminate(&self) {
        self.terminated.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.lock().unwrap_or_else(|poison| poison.into_inner()).as_ref() {
            handle.terminate_worker();
        }
    }
}

impl Drop for WorkerEntry {
    fn drop(&mut self) {
        // The parent can exit with unreferenced children still running.
        self.terminate();
    }
}

/// What the worker's thread needs besides its runtime options.
struct WorkerThread {
    init: String,
    ports: StartupPorts,
    parent: Sender,
    id: u64,
    slot: Slot,
    stop: Arc<AtomicBool>,
    started: Arc<AtomicBool>,
    limited: bool,
    young_bytes: usize,
}

enum Event {
    Online,
    Output(OutputStream, Vec<u8>),
    Error(JsError),
    Exit(i32),
}

fn post(sender: &Sender, id: u64, event: Event) {
    let _ = sender.send(Message::Task(Box::new(move |ctx| deliver(ctx, id, event))));
}

fn deliver(ctx: &Ctx<'_>, id: u64, event: Event) {
    let state = state();
    let callback = state.callbacks.borrow().get(&id).cloned();
    let Some(function) = callback.and_then(|callback| callback.restore(ctx).ok()) else { return };
    let result = match event {
        Event::Online => function.call::<_, ()>(("online",)),
        Event::Output(stream, bytes) => {
            let name = if stream == OutputStream::Stdout { "stdout" } else { "stderr" };
            bytes_to_js(ctx, bytes).and_then(|bytes| function.call::<_, ()>((name, bytes)))
        }
        Event::Error(error) => error_value(ctx, &error).and_then(|error| function.call::<_, ()>(("error", error))),
        Event::Exit(code) => {
            if let Some(resource) = state.resources.borrow_mut().remove(&id)
                && resource.downcast_ref::<WorkerEntry>().is_some_and(|entry| entry.referenced)
            {
                state.remove_busy();
            }
            state.callbacks.borrow_mut().remove(&id);
            function.call::<_, ()>(("exit", code))
        }
    };
    if let Err(error) = result {
        report_error(ctx, UncaughtKind::Exception, error);
    }
}

/// The worker's output goes to the parent's `worker.stdout`/`stderr` streams, which the parent
/// pipes to its own unless the worker was created with `stdout`/`stderr`, as in Node.
struct WorkerOutput {
    parent: Sender,
    id: u64,
    sink: Arc<dyn OutputSink>,
    started: Arc<AtomicBool>,
}

impl OutputSink for WorkerOutput {
    fn write(&self, stream: OutputStream, bytes: &[u8]) {
        if stream == OutputStream::Stderr && !self.started.load(Ordering::SeqCst) {
            self.write_process_stderr(bytes);
        } else {
            post(&self.parent, self.id, Event::Output(stream, bytes.to_vec()));
        }
    }

    fn write_process_stderr(&self, bytes: &[u8]) {
        self.sink.write_process_stderr(bytes);
    }

    /// A worker's children inherit the process's descriptors in Node, whatever the worker's streams.
    fn is_process_stdio(&self) -> bool {
        self.sink.is_process_stdio()
    }
}

fn run_worker(options: JsRuntimeOptions, thread: WorkerThread, modules: Option<Arc<ModuleEnvironment>>) {
    let WorkerThread { init, ports, parent, id, slot, stop, started, limited, young_bytes } = thread;
    let code = Arc::new(AtomicI32::new(i32::MIN));
    let mut options = options;
    let exit_code = code.clone();
    options.on_exit = Some(Arc::new(move |value| {
        let _ = exit_code.compare_exchange(i32::MIN, value, Ordering::SeqCst, Ordering::SeqCst);
    }));
    let runtime = match JsRuntime::with_modules(options, modules) {
        Ok(runtime) => runtime,
        Err(error) => {
            drop(ports);
            post(&parent, id, Event::Error(error));
            return post(&parent, id, Event::Exit(1));
        }
    };
    let out_of_memory = Arc::new(AtomicBool::new(false));
    let flag = limited.then(|| out_of_memory.clone());
    let setup = runtime.post(move |scope| {
        ports.claim();
        state().emit_before_exit.set(true);
        if limited || young_bytes > 0 {
            heap_events::limit_worker(scope.ctx(), young_bytes, flag);
        }
    });
    *slot.lock().unwrap_or_else(|poison| poison.into_inner()) = Some(runtime.handle());
    let result = if let Err(error) = setup {
        Err(error)
    } else if stop.load(Ordering::SeqCst) {
        Err(JsError::new("terminated"))
    } else {
        let sender = parent.clone();
        futures::executor::block_on(async {
            runtime
                .with(move |scope| {
                    let start = scope
                        .eval_script(&init, "<eval>")?
                        .into_function()
                        .ok_or_else(|| JsError::type_error("workerStart is not a function"))?;
                    started.store(true, Ordering::SeqCst);
                    post(&sender, id, Event::Online);
                    start.call::<_, ()>(()).map_err(|error| scope.caught(error))
                })
                .await?;
            runtime.idle().await?;
            runtime.eval("process.exit(); void 0").await.map(|_| ())
        })
    };
    slot.lock().unwrap_or_else(|poison| poison.into_inner()).take();
    drop(runtime);
    let stored = code.load(Ordering::SeqCst);
    if out_of_memory.load(Ordering::SeqCst) {
        let message = "Worker terminated due to reaching memory limit: JS heap out of memory";
        post(&parent, id, Event::Error(JsError::new(message).with_code("ERR_WORKER_OUT_OF_MEMORY")));
    }
    let code = match () {
        () if stop.load(Ordering::SeqCst) || out_of_memory.load(Ordering::SeqCst) => 1,
        () if stored != i32::MIN => stored,
        () => i32::from(result.is_err()),
    };
    post(&parent, id, Event::Exit(code));
}

fn spawn<'js>(ctx: Ctx<'js>, options: Value<'js>, callback: Function<'js>) -> rquickjs::Result<u64> {
    let spawn: SpawnOptions = super::net::parse_options(&ctx, options)?;
    let state = state();
    let id = state.next_id();
    let shared = state.shared.clone();
    let mut options = JsRuntimeOptions::new(state.cwd().clone());
    options.name = spawn.name;
    options.argv = spawn.argv;
    options.env = Some(spawn.env);
    options.tokio = Some(shared.tokio.clone());
    options.transpile = shared.transpiler.options().clone();
    options.host_functions = shared.host_functions.read().unwrap_or_else(|poison| poison.into_inner()).clone();
    options.memory_limit = spawn.memory_limit;
    options.max_stack_size = spawn.stack_size;
    let parent = state.sender.clone();
    let started = Arc::new(AtomicBool::new(false));
    options.output =
        Arc::new(WorkerOutput { parent: parent.clone(), id, sink: shared.output.clone(), started: started.clone() });
    let slot: Slot = Arc::default();
    let terminated = Arc::new(AtomicBool::new(false));
    let thread = WorkerThread {
        init: spawn.init,
        ports: StartupPorts::take(spawn.ports),
        parent,
        id,
        slot: slot.clone(),
        stop: terminated.clone(),
        started: started.clone(),
        limited: spawn.memory_limit.is_some(),
        young_bytes: worker_limits::gc_interval(spawn.young_bytes),
    };
    // Only the internal loader resolves files on behalf of the importing runtime.
    let modules = if spawn.loader {
        let mut files = shared.modules.source_files.write().unwrap_or_else(|poison| poison.into_inner());
        for (key, source) in state.inline_sources.borrow_mut().drain() {
            files.insert(key, source.into());
        }
        Some(shared.modules.clone())
    } else {
        options.virtual_modules =
            shared.modules.virtual_modules.read().unwrap_or_else(|poison| poison.into_inner()).clone();
        None
    };
    std::thread::Builder::new()
        .name(format!("pi-js-worker-{id}"))
        .spawn(move || run_worker(options, thread, modules))
        .map_err(|error| throw(&ctx, &JsError::from_io(&error, "spawn", None)))?;
    state.add_busy();
    let entry = WorkerEntry { referenced: true, handle: slot, terminated, started };
    state.resources.borrow_mut().insert(id, Box::new(entry));
    state.callbacks.borrow_mut().insert(id, Persistent::save(&ctx, callback));
    Ok(id)
}

fn terminate(id: u64) {
    let _ = state().with_resource(id, |entry: &mut WorkerEntry| entry.terminate());
}

fn set_ref(id: u64, referenced: bool) {
    let state = state();
    let changed =
        state.with_resource(id, |entry: &mut WorkerEntry| std::mem::replace(&mut entry.referenced, referenced));
    match changed {
        Ok(previous) if previous != referenced && referenced => state.add_busy(),
        Ok(previous) if previous != referenced => state.remove_busy(),
        _ => {}
    }
}

/// Whether the worker started and its event loop's idle and active milliseconds.
fn thread_state(id: u64) -> Option<(bool, [f64; 2])> {
    state()
        .with_resource(id, |entry: &mut WorkerEntry| {
            let handle = entry.handle.lock().unwrap_or_else(|poison| poison.into_inner()).clone();
            let times = handle.map_or([0.0; 2], |handle| handle.shared().loop_times.millis());
            (entry.started.load(Ordering::SeqCst), times)
        })
        .ok()
}

/// `[requested, effective]` limits for the limits a script passed, in Node's order.
fn resource_limits(raw: Vec<f64>) -> Vec<Vec<f64>> {
    let mut limits = [-1.0; 4];
    for (slot, value) in limits.iter_mut().zip(raw) {
        *slot = value;
    }
    let requested = worker_limits::requested(limits);
    vec![requested.to_vec(), worker_limits::effective(requested).to_vec()]
}

pub(super) fn natives(object: &Object<'_>) -> rquickjs::Result<()> {
    set_fn(object, "nextThreadId", || THREAD_IDS.fetch_add(1, Ordering::Relaxed))?;
    set_fn(object, "options", crate::runner::worker_options)?;
    set_fn(object, "spawn", spawn)?;
    set_fn(object, "terminate", terminate)?;
    set_fn(object, "ref", set_ref)?;
    set_fn(object, "started", |id: u64| thread_state(id).is_some_and(|(started, _)| started))?;
    set_fn(object, "loopTimes", |id: u64| thread_state(id).map(|(_, times)| times.to_vec()))?;
    set_fn(object, "resourceLimits", resource_limits)?;
    set_fn(object, "outOfMemory", heap_events::out_of_memory)?;
    Ok(())
}
