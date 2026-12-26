//! Where an uncaught error was thrown, for the source line the `node` command line prints above
//! the error as Node does.

#![allow(unsafe_code)]

use std::ffi::c_int;

use rquickjs::{Array, Ctx, Object, Value, qjs};

use super::set_fn;
use crate::transpile::{original_position, remap_stack};

/// `js_std_cmd` command of the vendored QuickJS that reads the recorded throw site.
const GET_THROW_SITE: c_int = 7;

pub(crate) fn install(process: &Object<'_>) -> rquickjs::Result<()> {
    set_fn(process, "throwSite", throw_site)?;
    set_fn(process, "sourcePosition", source_position)?;
    set_fn(process, "remapStack", |stack: String| remap_stack(&stack))?;
    Ok(())
}

/// `[file, line, column]` in the file as written for a position in a stack frame.
fn source_position<'js>(ctx: Ctx<'js>, file: String, line: u32, column: u32) -> rquickjs::Result<Option<Array<'js>>> {
    original_position(&file, line, column)
        .map(|position| location(&ctx, file, position.line, position.column))
        .transpose()
}

/// `[file, line, column]` of the instruction that threw `value`, in the file as written, when
/// `value` is the exception QuickJS recorded last. Columns count UTF-8 bytes from 1.
fn throw_site<'js>(ctx: Ctx<'js>, value: Value<'js>) -> rquickjs::Result<Option<Array<'js>>> {
    let exception: qjs::JSValue = value.as_raw();
    let mut filename: qjs::JSValue = qjs::JS_UNDEFINED;
    let mut line: c_int = 0;
    let mut column: c_int = 0;
    // SAFETY: `ctx` is the live context on this thread. QuickJS only reads `exception`, which
    // `value` keeps alive for the call, and on success stores a new string reference in
    // `filename` and two numbers in `line` and `column`.
    let found = unsafe {
        qjs::js_std_cmd(
            GET_THROW_SITE,
            ctx.as_raw().as_ptr(),
            &exception as *const qjs::JSValue,
            &mut filename as *mut qjs::JSValue,
            &mut line as *mut c_int,
            &mut column as *mut c_int,
        )
    };
    if found != 1 {
        return Ok(None);
    }
    // SAFETY: QuickJS handed over `filename` as an owned reference, which this `Value` frees.
    let filename = unsafe { Value::from_raw(ctx.clone(), filename) };
    let file: String = filename.get()?;
    let (Ok(line), Ok(column)) = (u32::try_from(line), u32::try_from(column)) else { return Ok(None) };
    original_position(&file, line, column)
        .map(|position| location(&ctx, file, position.line, position.column))
        .transpose()
}

fn location<'js>(ctx: &Ctx<'js>, file: String, line: u32, column: u32) -> rquickjs::Result<Array<'js>> {
    let array = Array::new(ctx.clone())?;
    array.set(0, file)?;
    array.set(1, line)?;
    array.set(2, column)?;
    Ok(array)
}
