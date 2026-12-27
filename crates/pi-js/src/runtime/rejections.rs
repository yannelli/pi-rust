//! Report promise rejections after the turn's ticks and microtasks.

use std::collections::VecDeque;

use rquickjs::{Context, Ctx, Function, Persistent, Value, atom::PredefinedAtom};

use super::state::{LoopState, state};
use super::{UncaughtKind, report_error, report_rejection};

type Saved = Persistent<Value<'static>>;

struct Rejection {
    promise: Saved,
    reason: Saved,
    frame: Option<Saved>,
    id: u64,
}

#[derive(Default)]
pub(super) struct Rejections {
    next_id: u64,
    pending: VecDeque<Rejection>,
    reporting: VecDeque<Rejection>,
    handled: VecDeque<Saved>,
}

pub(super) fn track<'js>(ctx: Ctx<'js>, promise: Value<'js>, reason: Value<'js>, handled: bool) {
    let state = state();
    // A long-lived promise must not keep an unrelated rejection-site store alive.
    let frame = if !handled && state.reset_async_frame.borrow().is_some() && !state.is_stopping() {
        let slot = state.rejection_slot.borrow().clone().expect("async context installed");
        let slot = slot.restore(&ctx).expect("rejection slot belongs to this runtime");
        // This immutable own data property cannot allocate or invoke JavaScript.
        let value: Value = slot.get(PredefinedAtom::Value).expect("private rejection slot");
        (!value.is_undefined()).then(|| Persistent::save(&ctx, value))
    } else {
        None
    };
    let mut queue = state.rejections.borrow_mut();
    let promise = Persistent::save(&ctx, promise);
    if !handled {
        queue.next_id += 1;
        let id = queue.next_id;
        queue.pending.push_back(Rejection { promise, reason: Persistent::save(&ctx, reason), frame, id });
    } else if let Some(index) = queue.pending.iter().rposition(|item| item.promise == promise) {
        queue.pending.remove(index);
    } else if !queue.reporting.iter().any(|item| item.promise == promise) {
        // Node only tracks late handlers once the rejection's own event has started.
        queue.handled.push_back(promise);
    }
}

pub(super) fn flush(context: &Context, state: &LoopState) -> bool {
    {
        let queue = state.rejections.borrow();
        if queue.handled.is_empty() && queue.pending.is_empty() {
            return false;
        }
    }
    context.with(|ctx| {
        // A rejectionHandled listener can still cancel a pending rejection or add another handler.
        while !state.is_stopping() {
            let Some(promise) = state.rejections.borrow_mut().handled.pop_front() else { break };
            let result = state
                .internal(&ctx)
                .and_then(|internal| internal.get::<_, Function>("handleRejectionHandled"))
                .and_then(|notify| notify.call::<_, ()>((promise.restore(&ctx)?,)));
            if let Err(error) = result {
                report_error(&ctx, UncaughtKind::Exception, error);
            }
        }
        {
            let mut queue = state.rejections.borrow_mut();
            let Rejections { pending, reporting, .. } = &mut *queue;
            std::mem::swap(pending, reporting);
        }
        while !state.is_stopping() {
            let Some(item) = state.rejections.borrow_mut().reporting.pop_front() else { break };
            let promise = item.promise.restore(&ctx).expect("promise belongs to this runtime");
            let reason = item.reason.restore(&ctx).expect("reason belongs to this runtime");
            let frame = item.frame.map(|saved| saved.restore(&ctx).expect("frame belongs to this runtime"));
            report_rejection(&ctx, promise, reason, item.id, frame);
        }
    });
    true
}
