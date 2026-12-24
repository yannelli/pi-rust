//! A CommonJS file imported as an ES module: a QuickJS module that runs the file when it is
//! evaluated, as Node's does, and exports the names a scan of the file found. rquickjs cannot
//! make such a module, so this needs FFI.
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::{CString, c_char, c_int};
use std::ptr::null_mut;

use rquickjs::module::Declared;
use rquickjs::{Ctx, Function, Module, qjs};

/// What [`declare`] passes to [`new_module`], which QuickJS calls with the name only.
struct Pending {
    names: Vec<CString>,
    evaluate: qjs::JSValue,
}

thread_local! {
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
}

/// Declare module `key` with exports `names`. Evaluating it calls `evaluate`, which runs the file
/// and returns an object of the exports' values; its other own names become exports too.
pub(crate) fn declare<'js>(
    ctx: &Ctx<'js>,
    key: &str,
    names: Vec<String>,
    evaluate: &Function<'js>,
) -> rquickjs::Result<Module<'js, Declared>> {
    let names = names.into_iter().map(CString::new).collect::<Result<Vec<_>, _>>()?;
    PENDING.with_borrow_mut(|slot| *slot = Some(Pending { names, evaluate: evaluate.as_raw() }));
    // SAFETY: `new_module` returns a module it made in this context, or null with an exception
    // thrown.
    let module = unsafe { Module::from_load_fn(ctx.clone(), key, new_module) };
    PENDING.with_borrow_mut(|slot| *slot = None);
    module
}

unsafe extern "C" fn new_module(ctx: *mut qjs::JSContext, name: *const c_char) -> *mut qjs::JSModuleDef {
    let Some(Pending { names, evaluate }) = PENDING.with_borrow_mut(Option::take) else { return null_mut() };
    let pointers: Vec<*const c_char> = names.iter().map(|name| name.as_ptr()).collect();
    let Ok(count) = c_int::try_from(pointers.len()) else { return null_mut() };
    // SAFETY: `declare` passes its live context and a function it holds; the C strings live to
    // the end of this call, and QuickJS copies them.
    unsafe { qjs::JS_NewCommonJSModule(ctx, name, evaluate, pointers.as_ptr(), count) }
}
