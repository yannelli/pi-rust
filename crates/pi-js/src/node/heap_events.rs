//! QuickJS's runtime event hook (a pi-rust addition to quickjs.c). GC runs become perf_hooks
//! 'gc' entries, a worker's young generation size sets how much it allocates between GC runs,
//! and a worker that reaches its memory limit stops with an uncatchable error, as in Node.
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::c_int;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use rquickjs::{Ctx, Function, Persistent, qjs};

use crate::runtime::state::{LoopState, Message, clock_start, state};
use crate::runtime::{UncaughtKind, report_error};

const GC_START: c_int = 0;
const GC_END: c_int = 1;
const OUT_OF_MEMORY: c_int = 2;

type Hook = unsafe extern "C" fn(*mut qjs::JSRuntime, c_int, qjs::size_t) -> c_int;

unsafe extern "C" {
    fn JS_SetRuntimeEventHook(runtime: *mut qjs::JSRuntime, hook: Option<Hook>, external_buffers: bool);
}

/// What the hook does on this JavaScript thread.
#[derive(Default)]
struct Events {
    runtime: Weak<LoopState>,
    /// The perf_hooks callback (in `state.callbacks`) that takes GC entries, while 'gc' is observed.
    gc_callback: Option<u64>,
    gc_started: Option<Instant>,
    /// GC runs not yet delivered, as `[startTime, duration]` in milliseconds.
    pending: Vec<[f64; 2]>,
    /// Bytes allocated between GC runs, from `maxYoungGenerationSizeMb`; 0 keeps QuickJS's rule.
    young_bytes: usize,
    /// Set when this worker reaches its memory limit.
    out_of_memory: Option<Arc<AtomicBool>>,
}

impl Events {
    fn wanted(&self) -> bool {
        self.gc_callback.is_some() || self.young_bytes > 0 || self.out_of_memory.is_some()
    }
}

thread_local! {
    static EVENTS: RefCell<Events> = RefCell::default();
}

fn millis(at: Instant) -> f64 {
    at.saturating_duration_since(clock_start()).as_secs_f64() * 1000.0
}

/// Called by QuickJS in the middle of an allocation, so it runs no JavaScript.
unsafe extern "C" fn hook(runtime: *mut qjs::JSRuntime, event: c_int, malloc_size: qjs::size_t) -> c_int {
    let fatal = EVENTS.try_with(|events| {
        let Ok(mut events) = events.try_borrow_mut() else { return false };
        match event {
            GC_START if events.gc_callback.is_some() => events.gc_started = Some(Instant::now()),
            GC_END => {
                if events.young_bytes > 0 {
                    // SAFETY: QuickJS passes its live runtime.
                    unsafe { qjs::JS_SetGCThreshold(runtime, malloc_size.saturating_add(events.young_bytes as _)) };
                }
                if let Some(started) = events.gc_started.take() {
                    let entry = [millis(started), started.elapsed().as_secs_f64() * 1000.0];
                    events.pending.push(entry);
                    if events.pending.len() == 1
                        && let Some(runtime) = events.runtime.upgrade()
                    {
                        let _ = runtime.sender.send(Message::Task(Box::new(deliver)));
                    }
                }
            }
            OUT_OF_MEMORY => {
                let Some(flag) = &events.out_of_memory else { return false };
                flag.store(true, Ordering::SeqCst);
                if let Some(runtime) = events.runtime.upgrade() {
                    runtime.shutting_down.set(true);
                    runtime.shared.terminating.store(true, Ordering::SeqCst);
                    runtime.shared.interrupt.store(true, Ordering::SeqCst);
                }
                // SAFETY: QuickJS passes its live runtime; lifting the limit lets the error and
                // the unwinding allocate.
                unsafe { qjs::JS_SetMemoryLimit(runtime, 0) };
                return true;
            }
            _ => {}
        }
        false
    });
    c_int::from(fatal.unwrap_or(false))
}

fn deliver(ctx: &Ctx<'_>) {
    // Node dispatches to the observers registered at delivery, not at collection.
    let (id, entries) = EVENTS.with_borrow_mut(|events| (events.gc_callback, std::mem::take(&mut events.pending)));
    let Some(id) = id else { return };
    let callback = state().callbacks.borrow().get(&id).cloned();
    let Some(function) = callback.and_then(|callback| callback.restore(ctx).ok()) else { return };
    let flat: Vec<f64> = entries.into_iter().flatten().collect();
    if let Err(error) = function.call::<_, ()>((flat,)) {
        report_error(ctx, UncaughtKind::Exception, error);
    }
}

/// Change this thread's settings and install or remove the hook to match.
fn update(ctx: &Ctx<'_>, change: impl FnOnce(&mut Events)) {
    let (wanted, limited) = EVENTS.with_borrow_mut(|events| {
        events.runtime = Rc::downgrade(&state());
        change(events);
        (events.wanted(), events.out_of_memory.is_some())
    });
    // SAFETY: `ctx` is live; the hook only touches this thread's `EVENTS`.
    unsafe {
        let runtime = qjs::JS_GetRuntime(ctx.as_raw().as_ptr());
        JS_SetRuntimeEventHook(runtime, wanted.then_some(hook), limited);
    }
}

/// Send GC runs to `callback` as a flat list of start times and durations, or stop when it is
/// undefined.
pub(super) fn observe_gc<'js>(ctx: Ctx<'js>, callback: Option<Function<'js>>) {
    let state = state();
    let previous = EVENTS.with_borrow(|events| events.gc_callback);
    if let Some(id) = previous {
        state.callbacks.borrow_mut().remove(&id);
    }
    let id = callback.map(|callback| {
        let id = state.next_id();
        state.callbacks.borrow_mut().insert(id, Persistent::save(&ctx, callback));
        id
    });
    update(&ctx, |events| {
        events.gc_callback = id;
        events.gc_started = None;
    });
}

/// A worker's heap settings: GC after each `young_bytes` allocated, and stop the worker when
/// its memory limit is reached.
pub(crate) fn limit_worker(ctx: &Ctx<'_>, young_bytes: usize, out_of_memory: Option<Arc<AtomicBool>>) {
    update(ctx, |events| {
        events.young_bytes = young_bytes;
        events.out_of_memory = out_of_memory;
    });
    if young_bytes > 0 {
        // SAFETY: `ctx` is live.
        unsafe {
            let runtime = qjs::JS_GetRuntime(ctx.as_raw().as_ptr());
            let used = {
                let mut usage = std::mem::zeroed::<qjs::JSMemoryUsage>();
                qjs::JS_ComputeMemoryUsage(runtime, &mut usage);
                usage.malloc_size as usize
            };
            qjs::JS_SetGCThreshold(runtime, used.saturating_add(young_bytes) as _);
        }
    }
}

/// Whether this worker stopped because it reached its memory limit.
pub(super) fn out_of_memory() -> bool {
    EVENTS.with_borrow(|events| events.out_of_memory.as_ref().is_some_and(|flag| flag.load(Ordering::SeqCst)))
}

pub(super) fn natives<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<rquickjs::Object<'js>> {
    let object = rquickjs::Object::new(ctx.clone())?;
    super::set_fn(&object, "observeGc", observe_gc)?;
    Ok(object)
}
