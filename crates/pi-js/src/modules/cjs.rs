//! Native functions behind the CommonJS loader in the bootstrap.

use std::path::Path;

use rquickjs::context::EvalOptions;
use rquickjs::function::Opt;
use rquickjs::{Ctx, Function, IntoJs, Object, Value};

use super::{embeddable, require_sync, resolve_kind};
use crate::error::JsError;
use crate::resolve::ResolveKind;
use crate::runtime::JsScope;
use crate::runtime::convert::{from_json, throw};
use crate::runtime::state::state;
use crate::transpile::{CjsExports, ModuleFormat, register_source_map};
use crate::virtual_modules::VirtualModule;

const WRAPPER: &str = "(function (exports, require, module, __filename, __dirname) { ";

pub(crate) fn natives<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    object.set(
        "resolve",
        Function::new(
            ctx.clone(),
            |ctx: Ctx<'js>, specifier: String, parent: Opt<Option<String>>, kind: Opt<String>| {
                let kind = if kind.0.as_deref() == Some("import") { ResolveKind::Import } else { ResolveKind::Require };
                let (kind, key) = resolve_kind(&specifier, parent.0.flatten().as_deref(), kind)
                    .map_err(|error| super::throw_resolution(&ctx, &error))?;
                let result = Object::new(ctx.clone())?;
                result.set("kind", kind)?;
                result.set("key", key)?;
                Ok::<_, rquickjs::Error>(result)
            },
        )?,
    )?;
    object.set("compile", Function::new(ctx.clone(), compile)?)?;
    object.set("cjsExports", Function::new(ctx.clone(), cjs_exports)?)?;
    crate::node::set_fn(&object, "moduleRequests", module_requests)?;
    crate::node::set_fn(&object, "registeredSource", |key: String| {
        super::registered_source(&state().shared, &key).map(|source| source.to_string())
    })?;
    let require = |ctx: Ctx<'js>, key: String, parent: Opt<Option<String>>| {
        require_sync(&ctx, &key, parent.0.flatten().as_deref())
    };
    object.set("requireSync", Function::new(ctx.clone(), require)?)?;
    object.set("virtualValue", Function::new(ctx.clone(), virtual_value)?)?;
    crate::node::set_fn(&object, "enableHooks", |ctx: Ctx<'js>, stack_types: Function<'js>| {
        let state = state();
        state.stack_types.replace(Some(rquickjs::Persistent::save(&ctx, stack_types)));
        state.module_hooks.set(true);
    })?;
    crate::node::set_fn(&object, "disableHooks", || state().module_hooks.set(false))?;
    crate::node::set_fn(&object, "packageType", |file: String| {
        Path::new(&file)
            .parent()
            .and_then(|dir| state().shared.resolver.nearest_package(dir))
            .and_then(|p| p.kind.clone())
    })?;
    crate::node::set_fn(&object, "sourceMapTokens", |file: String| {
        crate::transpile::registered_tokens(&file).map(|tokens| tokens.into_iter().map(Vec::from).collect::<Vec<_>>())
    })?;
    crate::node::set_fn(&object, "detectFormat", |ctx: Ctx<'js>, file: String, source: String| {
        let transpiled = state()
            .shared
            .transpiler
            .get_or_transpile_in_memory(Path::new(&file), &source)
            .map_err(|error| throw(&ctx, &error))?;
        Ok::<_, rquickjs::Error>(if transpiled.format == ModuleFormat::Esm { "module" } else { "commonjs" })
    })?;
    Ok(object)
}

fn module_requests<'js>(ctx: Ctx<'js>, key: String, format: String, source: String) -> rquickjs::Result<Value<'js>> {
    let path = super::hook_path(&key, &format);
    let module =
        state().shared.transpiler.get_or_transpile_in_memory(&path, &source).map_err(|error| throw(&ctx, &error))?;
    if module.requests.attributes {
        return from_json(&ctx, &crate::transpile::attributed_imports(&module.code));
    }
    module.requests.imports.clone().into_js(&ctx)
}

struct FileSource {
    text: String,
    from_disk: bool,
}

impl FileSource {
    fn transpile(&self, path: &Path) -> Result<std::sync::Arc<crate::transpile::Transpiled>, JsError> {
        let state = state();
        let cache = &state.shared.transpiler;
        if self.from_disk {
            cache.get_or_transpile(path, &self.text)
        } else {
            cache.get_or_transpile_in_memory(path, &self.text)
        }
    }
}

/// The text of a file: `source` when given, a registered source, or the file's contents.
/// `None` for an inline ES module.
fn file_source(ctx: &Ctx<'_>, filename: &str, source: Option<String>) -> rquickjs::Result<Option<FileSource>> {
    let state = state();
    let registered = source.map(Into::into).or_else(|| super::registered_source(&state.shared, filename));
    if registered.is_none() && super::has_inline_source(&state, filename) {
        return Ok(None);
    }
    match registered {
        Some(source) => Ok(Some(FileSource { text: source.to_string(), from_disk: false })),
        None => std::fs::read_to_string(filename)
            .map(|text| Some(FileSource { text, from_disk: true }))
            .map_err(|error| throw(ctx, &JsError::from_io(&error, "open", Some(filename)))),
    }
}

/// `{ format: "cjs", fn }`, `{ format: "esm" }`, or `{ format: "json", text }` for a file.
/// `source`, when given, replaces the file's text (`module._compile`, `load` hooks).
fn compile<'js>(ctx: Ctx<'js>, filename: String, source: Opt<String>) -> rquickjs::Result<Object<'js>> {
    let result = Object::new(ctx.clone())?;
    let Some(source) = file_source(&ctx, &filename, source.0)? else {
        result.set("format", "esm")?;
        return Ok(result);
    };
    let path = Path::new(&filename);
    if path.extension().is_some_and(|ext| ext == "json") {
        result.set("format", "json")?;
        result.set("text", source.text)?;
        return Ok(result);
    }
    let transpiled = source.transpile(path).map_err(|error| throw(&ctx, &error))?;
    if transpiled.format == ModuleFormat::Esm {
        result.set("format", "esm")?;
        return Ok(result);
    }
    register_source_map(
        &filename,
        transpiled.map.is_some().then(|| transpiled.clone()),
        WRAPPER.chars().count() as u32,
    );
    let mut options = EvalOptions::default();
    options.strict = false;
    options.filename = Some(filename.clone());
    let wrapper: Function =
        ctx.eval_with_options(format!("{WRAPPER}{}\n}})", embeddable(&transpiled.code)), options)?;
    result.set("format", "cjs")?;
    result.set("fn", wrapper)?;
    Ok(result)
}

/// What a CommonJS file exports, `{ exports, reexports }`, or `null` for another format.
fn cjs_exports<'js>(
    ctx: Ctx<'js>,
    filename: String,
    source: Opt<Option<String>>,
) -> rquickjs::Result<Option<Object<'js>>> {
    let Some(source) = file_source(&ctx, &filename, source.0.flatten())? else { return Ok(None) };
    let path = Path::new(&filename);
    if path.extension().is_some_and(|ext| ext == "json") {
        return Ok(None);
    }
    // As Node's lexer: a file the scan cannot parse has no names. Running it reports the error.
    let Ok(transpiled) = source.transpile(path) else {
        return exports_object(&ctx, &CjsExports::default()).map(Some);
    };
    if transpiled.format != ModuleFormat::CommonJs {
        return Ok(None);
    }
    exports_object(&ctx, &transpiled.cjs_exports).map(Some)
}

pub(super) fn exports_object<'js>(ctx: &Ctx<'js>, scanned: &CjsExports) -> rquickjs::Result<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    object.set("exports", scanned.exports.clone())?;
    object.set("reexports", scanned.reexports.clone())?;
    Ok(object)
}

/// `{ source: true }` for source-backed virtual modules, else `{ value }` built once by the caller.
fn virtual_value<'js>(ctx: Ctx<'js>, key: String) -> rquickjs::Result<Object<'js>> {
    let module =
        state().shared.modules.virtual_modules.read().unwrap_or_else(|poison| poison.into_inner()).get(&key).cloned();
    let result = Object::new(ctx.clone())?;
    match module {
        None => return Err(throw(&ctx, &JsError::new(format!("Unknown virtual module {key}")))),
        Some(VirtualModule::Source(_)) => result.set("source", true)?,
        Some(VirtualModule::Json(json)) => result.set("value", from_json(&ctx, &json)?)?,
        Some(VirtualModule::Native(build)) => {
            let object = build(&JsScope::new(ctx.clone())).map_err(|error| throw(&ctx, &error))?;
            result.set::<_, Value>("value", object.into_value())?;
        }
    }
    Ok(result)
}
