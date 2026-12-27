//! `process.reallyExit`: the end of `process.exit`, which never returns to JavaScript.

#![allow(unsafe_code)]

use std::sync::atomic::Ordering;

use rquickjs::{Ctx, qjs};

use crate::runtime::state::state;

/// Hand the code to the embedder, or exit the process when there is none, as Node does.
///
/// An embedder's `on_exit` can return (a worker, a test harness). Node ends a worker with
/// `TerminateExecution`, so nothing after `process.exit` runs; here the runtime stops taking work
/// and the interpreter unwinds every realm without invoking catch, finally or stack hooks.
pub(crate) fn really_exit(ctx: &Ctx<'_>, code: i32) -> rquickjs::Error {
    let state = state();
    match &state.shared.config.on_exit {
        Some(callback) => callback(code),
        None => std::process::exit(code),
    }
    state.shutting_down.set(true);
    state.shared.terminating.store(true, Ordering::SeqCst);
    state.shared.interrupt.store(true, Ordering::SeqCst);
    const TERMINATE_EXECUTION: std::ffi::c_int = 8;
    // SAFETY: command 8 takes the live context on this thread and leaves a pending exception.
    unsafe { qjs::js_std_cmd(TERMINATE_EXECUTION, ctx.as_raw().as_ptr()) };
    rquickjs::Error::Exception
}
