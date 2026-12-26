//! The JavaScript thread: runtime setup, the event loop, and teardown.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::time::Instant;

use rquickjs::{Context, Function, Persistent, Runtime};

use super::spin::{SPIN, spin_for};
use super::state::{LoopState, Message};
use super::{UncaughtKind, rejections, report_error, report_value};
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
    runtime.set_host_promise_rejection_tracker(Some(Box::new(rejections::track)));
    crate::modules::install_loader(&runtime);
    let context = Context::full(&runtime)
        .map_err(|error| JsError::new(format!("Failed to create the QuickJS context: {error}")))?;
    Ok((runtime, context))
}

/// Poll messages before the check, close and timer phases, as libuv does.
pub(crate) fn run(runtime: &Runtime, context: &Context, receiver: &Receiver<Message>, state: &LoopState) {
    state.shared.loop_times.start();
    let mut pending = None;
    let mut deferred = Vec::new();
    let mut turn = 0_u64;
    'turn: loop {
        turn = turn.wrapping_add(1);
        state.shared.interrupt.store(false, Ordering::SeqCst);
        // A worker termination, unlike a one-off interrupt, survives a turn boundary.
        if state.is_stopping() {
            break;
        }
        drain_jobs(runtime, context, state);
        // The controller may request idle or exit on a later turn. Don't restart
        // unreferenced callbacks unless something has kept the runtime alive.
        let parked = || state.emit_before_exit.get() && is_idle(runtime, state);
        let resumed = if parked() { Vec::new() } else { std::mem::take(&mut deferred) };
        let mut resumed = resumed.into_iter().map(Message::Port);
        let mut polled = false;
        while !state.is_stopping() {
            let next = resumed.next().or_else(|| pending.take());
            match next.map_or_else(|| receiver.try_recv(), Ok) {
                Ok(Message::Port(id)) if !polled && parked() => deferred.push(id),
                Ok(message) => {
                    polled |= matches!(message, Message::Port(_) | Message::Completion(_));
                    handle(message, runtime, context, state, turn, &mut deferred);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break 'turn,
            }
        }
        // Dropping the last reference during poll doesn't cancel ready
        // ports or the check phase. Controller tasks don't start a poll.
        if !state.is_stopping() && (polled || !parked()) {
            run_immediates(runtime, context, state);
            if !state.is_stopping() {
                run_closing(runtime, context, state);
            }
            if !state.is_stopping() {
                run_timers(runtime, context, state);
            }
        }
        if state.is_stopping() {
            break;
        }
        let idle = is_idle(runtime, state);
        if idle {
            if state.idle_hooks.replace(false) {
                call_internal(context, state, "runIdle");
                drain_jobs(runtime, context, state);
                continue;
            }
            if state.emit_before_exit.get() && !state.idle_waiters.borrow().is_empty() {
                call_internal(context, state, "beforeExit");
                drain_jobs(runtime, context, state);
                if !is_idle(runtime, state) || state.idle_hooks.get() {
                    continue;
                }
                // The next controller task runs process.exit().
                deferred.clear();
            }
            for waiter in state.idle_waiters.borrow_mut().drain(..) {
                let _ = waiter.send(());
            }
        }
        let parked = idle && state.emit_before_exit.get();
        if !parked && (!deferred.is_empty() || state.immediates.borrow().last_id().is_some())
            || runtime.is_job_pending()
            || !state.closing.borrow().is_empty()
        {
            continue;
        }
        let deadline = if parked { None } else { state.timers.borrow().next_deadline() };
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
        && !state.immediates.borrow().has_referenced()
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
        Message::Task(task) | Message::Completion(task) => {
            context.with(|ctx| task(&ctx));
            reset_frame(context, state);
            drain_jobs(runtime, context, state);
        }
        Message::Port(id) => {
            let more = crate::node::ports::dispatch(context, id, turn, || {
                reset_frame(context, state);
                drain_jobs(runtime, context, state);
                !state.is_stopping()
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
        if state.is_stopping() {
            return;
        }
        if state.ticks_pending.replace(false) {
            call_internal(context, state, "runTicks");
        }
        loop {
            if state.is_stopping() {
                return;
            }
            let more = match runtime.execute_pending_job() {
                Ok(more) => more,
                Err(exception) => {
                    exception.0.with(|ctx| {
                        let value = ctx.catch();
                        report_value(&ctx, UncaughtKind::Exception, value);
                    });
                    reset_frame(context, state);
                    true
                }
            };
            if !more {
                break;
            }
        }
        if !state.ticks_pending.get() {
            if !rejections::flush(context, state) {
                break;
            }
            reset_frame(context, state);
        }
    }
}

fn reset_frame(context: &Context, state: &LoopState) {
    if state.is_stopping() {
        return;
    }
    let Some(reset) = state.reset_async_frame.borrow().clone() else { return };
    context.with(|ctx| {
        if let Err(error) = reset.restore(&ctx).and_then(|reset| reset.call::<_, ()>(())) {
            report_error(&ctx, UncaughtKind::Exception, error);
        }
    });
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
    reset_frame(context, state);
}

fn run_timers(runtime: &Runtime, context: &Context, state: &LoopState) {
    let now = Instant::now();
    loop {
        let Some(callback) = state.timers.borrow_mut().pop_due(now) else { break };
        call_callback(context, callback);
        reset_frame(context, state);
        drain_jobs(runtime, context, state);
        if state.is_stopping() {
            return;
        }
    }
}

fn run_immediates(runtime: &Runtime, context: &Context, state: &LoopState) {
    // Earlier callbacks can cancel later ones, but new immediates belong to the next turn.
    let Some(last) = state.immediates.borrow().last_id() else { return };
    loop {
        let Some(callback) = state.immediates.borrow_mut().pop_through(last) else { break };
        call_callback(context, callback);
        reset_frame(context, state);
        drain_jobs(runtime, context, state);
        if state.is_stopping() {
            return;
        }
    }
}

// libuv runs close callbacks after the current batch of immediates.
fn run_closing(runtime: &Runtime, context: &Context, state: &LoopState) {
    let callbacks = state.closing.take();
    for callback in callbacks.into_iter().rev() {
        call_callback(context, callback);
        reset_frame(context, state);
        drain_jobs(runtime, context, state);
        if state.is_stopping() {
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
