//! State owned by the JavaScript thread, reached through a thread-local.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Instant;

use rquickjs::{Ctx, Function, Object, Persistent, Value};

use super::timers::{Immediates, Timers};
use super::{OutputSink, RuntimeConfig};
use crate::error::JsError;
use crate::host::HostFunctions;
use crate::resolve::ModuleResolver;
use crate::transpile::TranspileCache;
use crate::virtual_modules::VirtualModules;

/// Work for the JavaScript thread, run inside the context.
pub(crate) type Task = Box<dyn for<'js> FnOnce(&Ctx<'js>) + Send>;

pub(crate) enum Message {
    Task(Task),
    /// A referenced native operation completed during poll.
    Completion(Task),
    Port(u64),
    /// A `JsRef` was dropped on some thread.
    Release(u64),
    /// Reply once nothing keeps the event loop busy.
    Idle(tokio::sync::oneshot::Sender<()>),
    Shutdown,
}

/// The internal loader resolves against the importing runtime's live registrations and cwd.
pub(crate) struct ModuleEnvironment {
    pub cwd: RwLock<PathBuf>,
    pub virtual_modules: RwLock<VirtualModules>,
    pub source_files: RwLock<HashMap<String, Arc<str>>>,
}

/// State reachable from any thread through a `JsHandle`.
pub(crate) struct Shared {
    pub tokio: tokio::runtime::Handle,
    pub modules: Arc<ModuleEnvironment>,
    pub host_functions: RwLock<HostFunctions>,
    pub transpiler: TranspileCache,
    pub resolver: ModuleResolver,
    pub prefetch: crate::modules::prefetch::Prefetch,
    pub interrupt: Arc<AtomicBool>,
    pub terminating: AtomicBool,
    pub shutdown_requested: AtomicBool,
    /// When a `vm` timeout ends, for the interrupt handler; 0 when none is set.
    pub vm_deadline: Arc<std::sync::atomic::AtomicU64>,
    pub alive: AtomicBool,
    pub config: RuntimeConfig,
    pub output: Arc<dyn OutputSink>,
    /// Files opened through `fs.open`, by descriptor.
    pub files: crate::node::fs::FileTable,
    pub http: crate::node::fetch::Clients,
    pub loop_times: LoopTimes,
}

/// The start of the process clock behind `process.hrtime` and `performance.now`.
pub(crate) fn clock_start() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

/// When the event loop started (nanoseconds on the process clock, 0 before it starts) and how
/// long it has waited for work, for `eventLoopUtilization` in this thread and in a worker's parent.
#[derive(Default)]
pub(crate) struct LoopTimes {
    start: AtomicU64,
    idle: AtomicU64,
}

impl LoopTimes {
    pub fn start(&self) {
        let nanos = u64::try_from(clock_start().elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.start.store(nanos.max(1), Ordering::Relaxed);
    }

    // One writer. Store elapsed idle time while active and the complement of elapsed
    // active time while idle, so another thread can sample an unfinished wait atomically.
    pub fn transition(&self, at: Instant) {
        let elapsed = self.elapsed(at);
        let previous = self.idle.load(Ordering::Relaxed);
        let next =
            if previous >> 63 == 0 { !elapsed.saturating_sub(previous) } else { elapsed.saturating_sub(!previous) };
        self.idle.store(next, Ordering::Release);
    }

    fn elapsed(&self, at: Instant) -> u64 {
        let nanos = at.saturating_duration_since(clock_start()).as_nanos() as u64;
        nanos.saturating_sub(self.start.load(Ordering::Relaxed))
    }

    /// Both durations use the same instant, including when the parent samples a sleeping worker.
    pub fn millis(&self) -> [f64; 2] {
        if self.start.load(Ordering::Relaxed) == 0 {
            return [0.0; 2];
        }
        loop {
            let sample = self.idle.load(Ordering::Acquire);
            let elapsed = self.elapsed(Instant::now());
            if sample == self.idle.load(Ordering::Acquire) {
                let idle = if sample >> 63 == 0 { sample } else { elapsed.saturating_sub(!sample) };
                return [idle as f64 / 1e6, elapsed.saturating_sub(idle) as f64 / 1e6];
            }
        }
    }
}

pub(crate) struct PendingPromise {
    pub resolve: Persistent<Function<'static>>,
    pub reject: Persistent<Function<'static>>,
}

/// Everything holding JavaScript values lives here, so shutdown can release it all before the
/// QuickJS runtime is freed.
pub(crate) struct LoopState {
    pub shared: Arc<Shared>,
    pub sender: Sender<Message>,
    next_id: Cell<u64>,
    /// Installed with module hooks to identify typed modules in native stack frames.
    pub stack_types: RefCell<Option<Persistent<Function<'static>>>>,
    pub refs: RefCell<HashMap<u64, Persistent<Value<'static>>>>,
    pub promises: RefCell<HashMap<u64, PendingPromise>>,
    pub callbacks: RefCell<HashMap<u64, Persistent<Function<'static>>>>,
    /// Rust-side resources (child processes, hashes, file handles) by id.
    pub resources: RefCell<HashMap<u64, Box<dyn Any>>>,
    /// Async operations and resources that keep the loop busy.
    pub busy: Cell<usize>,
    /// Closes once the last spawned async operation was first polled.
    pub last_start: RefCell<Option<tokio::sync::oneshot::Receiver<()>>>,
    pub timers: RefCell<Timers>,
    pub immediates: RefCell<Immediates>,
    pub closing: RefCell<Vec<Persistent<Function<'static>>>>,
    pub emit_before_exit: Cell<bool>,
    pub(super) rejections: RefCell<super::rejections::Rejections>,
    /// The bootstrap's internal API object (`__pi_internal`).
    pub internal: RefCell<Option<Persistent<Object<'static>>>>,
    /// Source text for modules evaluated from strings, by module name.
    pub inline_sources: RefCell<HashMap<String, String>>,
    pub idle_waiters: RefCell<Vec<tokio::sync::oneshot::Sender<()>>>,
    pub shutting_down: Cell<bool>,
    /// `process.nextTick` callbacks are queued; they run before the next microtasks.
    pub ticks_pending: Cell<bool>,
    /// JavaScript asked to run `internal.runIdle` the next time the loop has no work.
    pub idle_hooks: Cell<bool>,
    /// `module.register` added resolve or load hooks.
    pub module_hooks: Cell<bool>,
    pub rejection_slot: RefCell<Option<Persistent<Object<'static>>>>,
    /// Only needed at host callback boundaries after async_hooks loads.
    pub reset_async_frame: RefCell<Option<Persistent<Function<'static>>>>,
}

thread_local! {
    static STATE: RefCell<Option<Rc<LoopState>>> = const { RefCell::new(None) };
}

impl LoopState {
    pub fn install(shared: Arc<Shared>, sender: Sender<Message>) -> Rc<Self> {
        let state = Rc::new(Self {
            shared,
            sender,
            next_id: Cell::new(1),
            stack_types: RefCell::default(),
            refs: RefCell::default(),
            promises: RefCell::default(),
            callbacks: RefCell::default(),
            resources: RefCell::default(),
            busy: Cell::new(0),
            last_start: RefCell::default(),
            timers: RefCell::default(),
            immediates: RefCell::default(),
            closing: RefCell::default(),
            emit_before_exit: Cell::new(false),
            rejections: RefCell::default(),
            internal: RefCell::default(),
            inline_sources: RefCell::default(),
            idle_waiters: RefCell::default(),
            shutting_down: Cell::new(false),
            ticks_pending: Cell::new(false),
            idle_hooks: Cell::new(false),
            module_hooks: Cell::new(false),
            rejection_slot: RefCell::default(),
            reset_async_frame: RefCell::default(),
        });
        STATE.with(|slot| *slot.borrow_mut() = Some(state.clone()));
        state
    }

    /// Drop every persistent value; required before the QuickJS runtime is freed.
    pub fn release_all(&self) {
        crate::node::ports::close_owned();
        self.stack_types.borrow_mut().take();
        self.refs.borrow_mut().clear();
        self.promises.borrow_mut().clear();
        self.callbacks.borrow_mut().clear();
        self.resources.borrow_mut().clear();
        self.timers.borrow_mut().clear();
        self.immediates.borrow_mut().clear();
        self.closing.borrow_mut().clear();
        self.rejections.take();
        self.internal.borrow_mut().take();
        self.rejection_slot.borrow_mut().take();
        self.reset_async_frame.borrow_mut().take();
        STATE.with(|slot| slot.borrow_mut().take());
    }

    pub(super) fn is_stopping(&self) -> bool {
        // A parent's terminate request can interrupt JS before we receive Shutdown.
        self.shutting_down.get() || self.shared.terminating.load(Ordering::SeqCst)
    }

    pub fn next_id(&self) -> u64 {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        id
    }

    pub fn cwd(&self) -> std::sync::RwLockReadGuard<'_, PathBuf> {
        self.shared.modules.cwd.read().unwrap_or_else(|poison| poison.into_inner())
    }

    pub fn add_busy(&self) {
        self.busy.set(self.busy.get() + 1);
    }

    pub fn remove_busy(&self) {
        self.busy.set(self.busy.get().saturating_sub(1));
    }

    pub fn internal<'js>(&self, ctx: &Ctx<'js>) -> rquickjs::Result<Object<'js>> {
        let internal = self.internal.borrow().clone();
        match internal {
            Some(object) => object.restore(ctx),
            None => Err(rquickjs::Exception::throw_internal(ctx, "pi-js bootstrap has not run")),
        }
    }

    pub fn insert_resource(&self, resource: Box<dyn Any>) -> u64 {
        let id = self.next_id();
        self.resources.borrow_mut().insert(id, resource);
        id
    }

    /// Run `f` on a resource of type `T`, failing when it is gone or of another type.
    pub fn with_resource<T: 'static, R>(&self, id: u64, f: impl FnOnce(&mut T) -> R) -> Result<R, JsError> {
        let mut resources = self.resources.borrow_mut();
        let resource = resources
            .get_mut(&id)
            .and_then(|resource| resource.downcast_mut::<T>())
            .ok_or_else(|| JsError::new(format!("resource {id} is closed")).with_code("ERR_INVALID_STATE"))?;
        Ok(f(resource))
    }
}

/// The state of the current JavaScript thread. Only called from code running on that thread.
pub(crate) fn state() -> Rc<LoopState> {
    STATE.with(|slot| slot.borrow().clone()).expect("pi-js state used outside its JavaScript thread")
}

/// The state when called on a JavaScript thread, for code that may run elsewhere.
pub(crate) fn try_state() -> Option<Rc<LoopState>> {
    STATE.with(|slot| slot.borrow().clone())
}
