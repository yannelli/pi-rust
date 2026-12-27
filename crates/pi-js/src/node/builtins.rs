//! The built-in modules, loaded on first `require` from bytecode compiled at build time. This
//! module needs FFI: rquickjs has no call that reads bytecode against a separate source.
#![allow(unsafe_code)]

#[path = "../../build/wrapper.rs"]
mod wrapper;

use std::ops::Range;

use rquickjs::{Ctx, FromJs, Function, Object, Value, qjs};

use super::set_fn;
use crate::error::JsError;
use crate::resolve::{NODE_BUILTINS, PREFIX_ONLY};
use crate::runtime::convert::throw;

/// A built-in module in [`BLOB`]: the wrapped source and the bytecode `build/main.rs` compiled
/// from it. The list of modules is `build/sources.rs`.
struct Builtin {
    name: &'static str,
    source: Range<usize>,
    bytecode: Range<usize>,
}

const BUILTINS: &[Builtin] = include!(concat!(env!("OUT_DIR"), "/builtins_index.rs"));

static BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/builtins.bin"));
static BOOTSTRAP: &[u8] = include_bytes!("../js/bootstrap.js");
static BOOTSTRAP_BYTECODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/bootstrap.bin"));

pub(super) fn bootstrap<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Function<'js>> {
    read_function(ctx, BOOTSTRAP, BOOTSTRAP_BYTECODE)
}

/// Every module name `require` accepts, for `module.builtinModules`.
pub(crate) fn supported() -> impl Iterator<Item = &'static str> {
    BUILTINS.iter().map(|builtin| builtin.name).filter(|name| !name.starts_with("internal/") && *name != "pi:host")
}

pub(crate) fn natives<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    set_fn(&object, "compile", compile)?;
    set_fn(&object, "source", source)?;
    set_fn(&object, "list", || supported().map(str::to_string).collect::<Vec<_>>())?;
    set_fn(&object, "prefixOnly", || PREFIX_ONLY.iter().map(|name| name.to_string()).collect::<Vec<_>>())?;
    Ok(object)
}

fn source(name: String, wrapped: bool) -> Option<&'static str> {
    if name == "internal/bootstrap" {
        return Some(std::str::from_utf8(BOOTSTRAP).expect("bootstrap is UTF-8"));
    }
    let builtin = BUILTINS.iter().find(|entry| entry.name == name)?;
    let script = std::str::from_utf8(&BLOB[builtin.source.clone()]).expect("built-in source is UTF-8");
    if wrapped {
        return Some(script);
    }
    script.strip_prefix(wrapper::PREFIX)?.strip_suffix(wrapper::SUFFIX)
}

fn compile<'js>(ctx: Ctx<'js>, name: String) -> rquickjs::Result<Function<'js>> {
    let Some(builtin) = BUILTINS.iter().find(|builtin| builtin.name == name) else {
        let error = if NODE_BUILTINS.contains(&name.as_str()) {
            JsError::unsupported(&format!("Node module 'node:{name}'"))
        } else {
            JsError::new(format!("No such built-in module: {name}")).with_code("ERR_UNKNOWN_BUILTIN_MODULE")
        };
        return Err(throw(&ctx, &error));
    };
    // The script is `(function (module, exports, require, native, internal) { "use strict"; <file>
    // })` with awaits instrumented for async context, compiled as sloppy script `node:<name>`.
    read_function(&ctx, &BLOB[builtin.source.clone()], &BLOB[builtin.bytecode.clone()])
}

fn read_function<'js>(
    ctx: &Ctx<'js>,
    source: &'static [u8],
    bytecode: &'static [u8],
) -> rquickjs::Result<Function<'js>> {
    let raw = ctx.as_raw().as_ptr();
    // SAFETY: build/main.rs wrote `bytecode` from `source` with the QuickJS linked here, and both
    // are static, so the function sources that point into `source` outlive the functions.
    let function = unsafe {
        let flags = qjs::JS_READ_OBJ_BYTECODE as i32;
        let script = qjs::JS_ReadObjectWithSource(
            raw,
            bytecode.as_ptr(),
            bytecode.len() as _,
            flags,
            source.as_ptr().cast(),
            source.len() as _,
        );
        if qjs::JS_IsException(script) {
            return Err(rquickjs::Error::Exception);
        }
        let function = qjs::JS_EvalFunction(raw, script);
        if qjs::JS_IsException(function) {
            return Err(rquickjs::Error::Exception);
        }
        Value::from_raw(ctx.clone(), function)
    };
    Function::from_js(ctx, function)
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::*;

    /// `value` written with its sources inline.
    fn written(ctx: *mut qjs::JSContext, value: qjs::JSValue) -> Vec<u8> {
        let mut len: qjs::size_t = 0;
        // SAFETY: `value` is a live bytecode value of `ctx`; the buffer is copied before `js_free`.
        unsafe {
            let buf = qjs::JS_WriteObject(ctx, &mut len, value, qjs::JS_WRITE_OBJ_BYTECODE as i32);
            assert!(!buf.is_null(), "JS_WriteObject failed");
            let bytes = std::slice::from_raw_parts(buf, len as usize).to_vec();
            qjs::js_free(ctx, buf.cast());
            bytes
        }
    }

    /// The build script's QuickJS and this one agree on every module, and each function source
    /// range points at the right text.
    #[test]
    fn bytecode_matches_a_compile_of_its_source() {
        let runtime = rquickjs::Runtime::new().expect("runtime");
        let context = rquickjs::Context::full(&runtime).expect("context");
        context.with(|ctx| {
            let raw = ctx.as_raw().as_ptr();
            let modules =
                BUILTINS.iter().map(|entry| (entry.name, &BLOB[entry.source.clone()], &BLOB[entry.bytecode.clone()]));
            let bootstrap = ("internal/bootstrap", BOOTSTRAP, BOOTSTRAP_BYTECODE);
            for (name, source, bytecode) in modules.chain([bootstrap]) {
                let path = if name.contains(':') { name.to_string() } else { format!("node:{name}") };
                let filename = CString::new(path).expect("file name");
                let text = CString::new(source).expect("source without NUL");
                let flags = (qjs::JS_EVAL_TYPE_GLOBAL | qjs::JS_EVAL_FLAG_COMPILE_ONLY) as i32;
                // SAFETY: `text` is NUL-terminated, `source` and `bytecode` are static, and both
                // values are freed once.
                unsafe {
                    let compiled = qjs::JS_Eval(raw, text.as_ptr(), source.len() as _, filename.as_ptr(), flags);
                    assert!(!qjs::JS_IsException(compiled), "{name} does not compile");
                    let read = qjs::JS_ReadObjectWithSource(
                        raw,
                        bytecode.as_ptr(),
                        bytecode.len() as _,
                        qjs::JS_READ_OBJ_BYTECODE as i32,
                        source.as_ptr().cast(),
                        source.len() as _,
                    );
                    assert!(!qjs::JS_IsException(read), "{name} bytecode does not read");
                    assert!(written(raw, compiled) == written(raw, read), "{name} bytecode differs");
                    qjs::JS_FreeValue(raw, compiled);
                    qjs::JS_FreeValue(raw, read);
                }
            }
        });
    }
}
