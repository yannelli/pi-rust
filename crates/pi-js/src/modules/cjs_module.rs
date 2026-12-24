//! A CommonJS file imported as an ES module: a QuickJS module that runs the file when it is
//! evaluated, as Node's does, and exports the names a scan of the file found. rquickjs cannot
//! make such a module, so this needs FFI.
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::c_char;
use std::ptr::null_mut;

use rquickjs::module::Declared;
use rquickjs::{Array, Ctx, Function, Module, qjs};

/// What [`declare`] passes to [`new_module`], which QuickJS calls with the name only.
struct Pending {
    names: qjs::JSValue,
    evaluate: qjs::JSValue,
}

thread_local! {
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
}

/// Declare module `key` with the exports `names`, an array of strings. Evaluating it calls
/// `evaluate`, which runs the file and returns an object of the exports' values; its other own
/// names become exports too.
pub(crate) fn declare<'js>(
    ctx: &Ctx<'js>,
    key: &str,
    names: &Array<'js>,
    evaluate: &Function<'js>,
) -> rquickjs::Result<Module<'js, Declared>> {
    PENDING.with_borrow_mut(|slot| *slot = Some(Pending { names: names.as_raw(), evaluate: evaluate.as_raw() }));
    // SAFETY: `new_module` returns a module it made in this context, or null; rquickjs takes
    // null as an error and reads the exception, if any, from the context.
    let module = unsafe { Module::from_load_fn(ctx.clone(), key, new_module) };
    PENDING.with_borrow_mut(|slot| *slot = None);
    module
}

unsafe extern "C" fn new_module(ctx: *mut qjs::JSContext, name: *const c_char) -> *mut qjs::JSModuleDef {
    let Some(Pending { names, evaluate }) = PENDING.with_borrow_mut(Option::take) else { return null_mut() };
    // SAFETY: `declare` passes its live context and values it holds for this call; QuickJS
    // copies the names and takes its own reference to `evaluate`.
    unsafe { qjs::JS_NewCommonJSModule(ctx, name, evaluate, names) }
}
