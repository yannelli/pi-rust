//! Compiles the built-in modules to QuickJS bytecode, so `require` of one reads bytecode instead
//! of parsing its source in every process. The bytecode keeps the source for
//! `Function.prototype.toString` and points into it rather than copying it per function.
#![allow(unsafe_code)]

#[path = "../src/transpile/await_context.rs"]
mod await_context;
mod sources;

use std::ffi::{CStr, CString};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs, slice};

use oxc_allocator::Allocator;
use oxc_parser::{ParseOptions, Parser};
use oxc_span::SourceType;
use rquickjs_sys as qjs;
use sources::{SOURCES, Source};

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    println!("cargo:rerun-if-changed=build");
    println!("cargo:rerun-if-changed=src/js");
    println!("cargo:rerun-if-changed=src/transpile/await_context.rs");

    let engine = Engine::new();
    // The bootstrap is already a function expression, not a CommonJS module.
    let bootstrap = read(&manifest.join("src/js/bootstrap.js"));
    let bytecode = engine.compile(&bootstrap, "node:internal/bootstrap").expect("compile node:internal/bootstrap");
    write(&out.join("bootstrap.bin"), &bytecode);

    let mut blob = Vec::new();
    let mut index = String::from("&[\n");
    for (name, source) in SOURCES {
        let text = match source {
            Source::File(file) => read(&manifest.join("src/js").join(file)),
            Source::Inline(text) => (*text).to_string(),
        };
        // Must stay the wrapper `node/builtins.rs` documents: stack traces count columns in it.
        let wrapped = format!("(function (module, exports, require, native, internal) {{ \"use strict\"; {text}\n}})");
        let wrapped = instrument_awaits(&wrapped).unwrap_or(wrapped);
        let filename = if name.contains(':') { (*name).to_string() } else { format!("node:{name}") };
        let bytecode = engine.compile(&wrapped, &filename).unwrap_or_else(|error| panic!("{filename}: {error}"));
        let source_start = blob.len();
        blob.extend_from_slice(wrapped.as_bytes());
        let bytecode_start = blob.len();
        blob.extend_from_slice(&bytecode);
        writeln!(
            index,
            "    Builtin {{ name: {name:?}, source: {source_start}..{bytecode_start}, bytecode: {bytecode_start}..{} }},",
            blob.len()
        )
        .expect("writing to a String");
    }
    index.push_str("]\n");
    write(&out.join("builtins.bin"), &blob);
    write(&out.join("builtins_index.rs"), index.as_bytes());
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn write(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
}

/// Same as `transpile::instrument_script`, which built-in modules went through before this.
fn instrument_awaits(source: &str) -> Option<String> {
    if !source.contains("await") {
        return None;
    }
    let allocator = Allocator::default();
    let options = ParseOptions { allow_return_outside_function: true, ..ParseOptions::default() };
    let parsed = Parser::new(&allocator, source, SourceType::cjs()).with_options(options).parse();
    await_context::instrument(source, &parsed.program)
}

/// A QuickJS runtime of the engine `rquickjs-sys` builds for the host, used only to compile.
struct Engine {
    runtime: *mut qjs::JSRuntime,
    context: *mut qjs::JSContext,
}

impl Engine {
    fn new() -> Self {
        // SAFETY: plain QuickJS setup; both pointers are checked before use and freed in `drop`.
        unsafe {
            let runtime = qjs::JS_NewRuntime();
            assert!(!runtime.is_null(), "JS_NewRuntime failed");
            let context = qjs::JS_NewContext(runtime);
            assert!(!context.is_null(), "JS_NewContext failed");
            Self { runtime, context }
        }
    }

    /// The bytecode of script `source`, whose function sources are ranges of `source`.
    fn compile(&self, source: &str, filename: &str) -> Result<Vec<u8>, String> {
        let text = CString::new(source).map_err(|error| error.to_string())?;
        let filename = CString::new(filename).map_err(|error| error.to_string())?;
        let flags = (qjs::JS_EVAL_TYPE_GLOBAL | qjs::JS_EVAL_FLAG_COMPILE_ONLY) as i32;
        // SAFETY: `text` is NUL-terminated as JS_Eval requires, the function value is freed once,
        // and the buffer JS_WriteObjectWithSource returns is copied before `js_free`.
        unsafe {
            let function = qjs::JS_Eval(self.context, text.as_ptr(), source.len() as _, filename.as_ptr(), flags);
            if qjs::JS_IsException(function) {
                return Err(self.exception());
            }
            let mut len: qjs::size_t = 0;
            let flags = qjs::JS_WRITE_OBJ_BYTECODE as i32;
            let buf = qjs::JS_WriteObjectWithSource(
                self.context,
                &mut len,
                function,
                flags,
                source.as_ptr().cast(),
                source.len() as _,
            );
            qjs::JS_FreeValue(self.context, function);
            if buf.is_null() {
                return Err(self.exception());
            }
            let bytes = slice::from_raw_parts(buf, len as usize).to_vec();
            qjs::js_free(self.context, buf.cast());
            Ok(bytes)
        }
    }

    /// The pending exception as `message` and `stack`.
    fn exception(&self) -> String {
        // SAFETY: every value and C string taken here is freed before returning.
        unsafe {
            let error = qjs::JS_GetException(self.context);
            let mut text = self.string(error);
            let stack = qjs::JS_GetPropertyStr(self.context, error, c"stack".as_ptr());
            if !qjs::JS_IsUndefined(stack) {
                text.push('\n');
                text.push_str(&self.string(stack));
            }
            qjs::JS_FreeValue(self.context, stack);
            qjs::JS_FreeValue(self.context, error);
            text
        }
    }

    unsafe fn string(&self, value: qjs::JSValue) -> String {
        // SAFETY: the caller passes a live value of this context; the C string is freed here.
        unsafe {
            let text = qjs::JS_ToCString(self.context, value);
            if text.is_null() {
                return "(exception not convertible to a string)".into();
            }
            let owned = CStr::from_ptr(text).to_string_lossy().into_owned();
            qjs::JS_FreeCString(self.context, text);
            owned
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: created in `new` and freed once, context before runtime.
        unsafe {
            qjs::JS_FreeContext(self.context);
            qjs::JS_FreeRuntime(self.runtime);
        }
    }
}
