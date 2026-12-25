//! The JavaScript thread: runtime setup, the event loop, and teardown.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::time::Instant;

use rquickjs::{Context, Ctx, Function, Persistent, Runtime, Value};

use super::spin::{SPIN, spin_for};
use super::state::{LoopState, Message, state};
use super::{UncaughtKind, report_error, report_value};
use crate::error::JsError;

pub(crate) struct LoopSetup {
    pub memory_limit: Option<usize>,
    pub max_stack_size: usize,
}

/// Create the QuickJS runtime and context; the caller runs the bootstrap.
pub(crate) fn create(setup: &LoopSetup, state: &LoopState) -> Result<(Runtime, Context), JsError> {
    let runtime =
        Runtime::new().map_err(|error| JsError::new(format!("Failed to create the QuickJS runtime: {error}")))?;
    if let Some(limit) = setup.memory_limit {
        runtime.set_memory_limit(limit);
    }
    runtime.set_max_stack_size(setup.max_stack_size);
    let flag = state.shared.interrupt.clone();
    let deadline = state.shared.vm_deadline.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || {
        flag.load(Ordering::Relaxed) || crate::node::vm::deadline_passed(&deadline)
    })));
    runtime.set_host_promise_rejection_tracker(Some(Box::new(track_rejection)));
    crate::modules::install_loader(&runtime);
    let context = Context::full(&runtime)
        .map_err(|error| JsError::new(format!("Failed to create the QuickJS context: {error}")))?;
    Ok((runtime, context))
}

fn track_rejection<'js>(ctx: Ctx<'js>, promise: Value<'js>, reason: Value<'js>, handled: bool) {
    let state = state();
    let mut rejections = state.rejections.borrow_mut();
    if handled {
        rejections.retain(|(stored, _)| stored.clone().restore(&ctx).map(|value| value != promise).unwrap_or(false));
    } else {
        rejections.push((Persistent::save(&ctx, promise), Persistent::save(&ctx, reason)));
    }
}

/// Run until shutdown: jobs, due timers, immediates, then messages, sleeping until the next timer.
pub(crate) fn run(runtime: &Runtime, context: &Context, receiver: &Receiver<Message>, state: &LoopState) {
    state.shared.loop_times.start();
    let mut pending = None;
    let mut deferred = Vec::new();
    let mut turn = 0_u64;
    'turn: loop {
        turn = turn.wrapping_add(1);
        state.shared.interrupt.store(false, Ordering::SeqCst);
        // A worker termination, unlike a one-off interrupt, survives a turn boundary.
        if state.shared.terminating.load(Ordering::SeqCst) {
            break;
        }
        drain_jobs(runtime, context, state);
        // The controller's idle request can arrive after a worker has parked.
        // Resume a batch only if something kept the worker alive into this turn.
        let resumed = if !deferred.is_empty() && state.worker_before_exit.get() && is_idle(runtime, state) {
            Vec::new()
        } else {
            std::mem::take(&mut deferred)
        };
        if !state.shutting_down.get() {
            run_timers(runtime, context, state);
        }
        if !state.shutting_down.get() {
            run_immediates(runtime, context, state);
        }
        if !state.shutting_down.get() {
            run_closing(runtime, context, state);
        }
        let mut resumed = resumed.into_iter().map(Message::Port);
        while !state.shutting_down.get() {
            let next = resumed.next().or_else(|| pending.take());
            match next.map_or_else(|| receiver.try_recv(), Ok) {
                Ok(message) => handle(message, runtime, context, state, turn, &mut deferred),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break 'turn,
            }
        }
        if state.shutting_down.get() {
            break;
        }
        let idle = is_idle(runtime, state);
        if idle {
            if state.idle_hooks.replace(false) {
                call_internal(context, state, "runIdle");
                drain_jobs(runtime, context, state);
                continue;
            }
            if state.worker_before_exit.get() && !state.idle_waiters.borrow().is_empty() {
                call_internal(context, state, "workerBeforeExit");
                drain_jobs(runtime, context, state);
                if !is_idle(runtime, state) || state.idle_hooks.get() {
                    continue;
                }
                // The next task from the worker controller runs process.exit().
                deferred.clear();
            }
            for waiter in state.idle_waiters.borrow_mut().drain(..) {
                let _ = waiter.send(());
            }
        }
        // Unreferenced traffic must not keep a worker alive while its controller requests exit.
        if !deferred.is_empty() && (!idle || !state.worker_before_exit.get())
            || runtime.is_job_pending()
            || !state.immediates.borrow().is_empty()
            || !state.closing.borrow().is_empty()
        {
            continue;
        }
        let deadline = state.timers.borrow().next_deadline();
        let waiting = Instant::now();
        state.shared.loop_times.transition(waiting);
        // The next message often follows soon, as when Rust calls a handler for every streamed
        // delta; sleeping at once would add the time this thread takes to wake to each.
        let limit = deadline.map_or(SPIN, |deadline| deadline.saturating_duration_since(waiting).min(SPIN));
        let polled = spin_for(limit, || match receiver.try_recv() {
            Ok(message) => Some(Some(message)),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(None),
        });
        if let Some(polled) = polled {
            let Some(message) = polled else { break };
            state.shared.loop_times.transition(Instant::now());
            pending = Some(message);
            continue;
        }
        let message = match deadline {
            Some(deadline) => match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(message) => message,
                Err(RecvTimeoutError::Timeout) => {
                    state.shared.loop_times.transition(Instant::now());
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => match receiver.recv() {
                Ok(message) => message,
                Err(_) => break,
            },
        };
        state.shared.loop_times.transition(Instant::now());
        pending = Some(message);
    }
}

fn is_idle(runtime: &Runtime, state: &LoopState) -> bool {
    !runtime.is_job_pending()
        && state.busy.get() == 0
        && state.immediates.borrow().is_empty()
        && state.closing.borrow().is_empty()
        && !state.timers.borrow().has_referenced()
}

fn handle(
    message: Message,
    runtime: &Runtime,
    context: &Context,
    state: &LoopState,
    turn: u64,
    deferred: &mut Vec<u64>,
) {
    match message {
        Message::Task(task) => {
            context.with(|ctx| task(&ctx));
            state.async_frame.borrow_mut().take();
            drain_jobs(runtime, context, state);
        }
        Message::Port(id) => {
            let more = crate::node::ports::dispatch(context, id, turn, || {
                state.async_frame.borrow_mut().take();
                drain_jobs(runtime, context, state);
                !state.shutting_down.get() && !state.shared.terminating.load(Ordering::SeqCst)
            });
            if more {
                deferred.push(id);
            }
        }
        Message::Release(id) => {
            state.refs.borrow_mut().remove(&id);
        }
        Message::Idle(waiter) => state.idle_waiters.borrow_mut().push(waiter),
        Message::Shutdown => state.shutting_down.set(true),
    }
}

/// Run queued `nextTick` callbacks, then every queued job, repeating while ticks were added,
/// as Node's `processTicksAndRejections` does; then report rejections nobody handled.
pub(crate) fn drain_jobs(runtime: &Runtime, context: &Context, state: &LoopState) {
    loop {
        if state.shutting_down.get() {
            return;
        }
        if state.ticks_pending.replace(false) {
            run_ticks(context, state);
        }
        loop {
            if state.shutting_down.get() {
                return;
            }
            let more = match runtime.execute_pending_job() {
                Ok(more) => more,
                Err(exception) => {
                    exception.0.with(|ctx| {
                        let value = ctx.catch();
                        report_value(&ctx, UncaughtKind::Exception, value);
                    });
                    true
                }
            };
            state.async_frame.borrow_mut().take();
            if !more {
                break;
            }
        }
        if !state.ticks_pending.get() {
            break;
        }
    }
    let rejections = std::mem::take(&mut *state.rejections.borrow_mut());
    if rejections.is_empty() {
        return;
    }
    context.with(|ctx| {
        for (_, reason) in rejections {
            if let Ok(reason) = reason.restore(&ctx) {
                report_value(&ctx, UncaughtKind::Rejection, reason);
            }
        }
    });
    if runtime.is_job_pending() {
        drain_jobs(runtime, context, state);
    }
}

fn run_ticks(context: &Context, state: &LoopState) {
    call_internal(context, state, "runTicks");
}

fn call_internal(context: &Context, state: &LoopState, name: &str) {
    context.with(|ctx| {
        let result = state
            .internal(&ctx)
            .and_then(|internal| internal.get::<_, Function>(name))
            .and_then(|run| run.call::<_, ()>(()));
        if let Err(error) = result {
            report_error(&ctx, UncaughtKind::Exception, error);
        }
    });
}

fn run_timers(runtime: &Runtime, context: &Context, state: &LoopState) {
    let now = Instant::now();
    loop {
        let Some(callback) = state.timers.borrow_mut().pop_due(now) else { break };
        call_callback(context, callback);
        state.async_frame.borrow_mut().take();
        drain_jobs(runtime, context, state);
        if state.shutting_down.get() {
            return;
        }
    }
}

fn run_immediates(runtime: &Runtime, context: &Context, state: &LoopState) {
    let batch: Vec<_> = state.immediates.borrow_mut().drain(..).collect();
    for (_, callback) in batch {
        call_callback(context, callback);
        state.async_frame.borrow_mut().take();
        drain_jobs(runtime, context, state);
        if state.shutting_down.get() {
            return;
        }
    }
}

// libuv runs close callbacks after the current batch of immediates.
fn run_closing(runtime: &Runtime, context: &Context, state: &LoopState) {
    let callbacks = state.closing.take();
    for callback in callbacks.into_iter().rev() {
        call_callback(context, callback);
        state.async_frame.borrow_mut().take();
        drain_jobs(runtime, context, state);
        if state.shutting_down.get() {
            return;
        }
    }
}

fn call_callback(context: &Context, callback: Persistent<Function<'static>>) {
    context.with(|ctx| {
        let result = callback.restore(&ctx).and_then(|callback| callback.call::<_, ()>(()));
        if let Err(error) = result {
            report_error(&ctx, UncaughtKind::Exception, error);
        }
    });
}
