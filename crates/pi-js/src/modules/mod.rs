//! The QuickJS module resolver and loader. ES modules load natively, and CommonJS files as
//! modules that run the file when they are evaluated; JSON, built-in, and value-backed virtual
//! modules load through facades that re-export an object's keys.

pub(crate) mod cjs;
mod cjs_module;
mod compile;
pub(crate) mod prefetch;

use std::borrow::Cow;
use std::cell::RefCell;
use std::ffi::CString;
use std::path::{Path, PathBuf};

use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{Ctx, Function, Module, Object, Runtime, Value, qjs};

use crate::error::JsError;
use crate::resolve::{ModuleResolver, ResolveKind, Resolved, normalize};
use crate::runtime::convert::{caught, throw};
use crate::runtime::state::{LoopState, Shared, state};
use crate::transpile::{CjsExports, FreeGlobals, ModuleFormat, Transpiled, register_source_map};
use crate::virtual_modules::VirtualModule;

pub(crate) fn install_loader(runtime: &Runtime) {
    runtime.set_loader(PiResolver, PiLoader);
}

/// Resolve to the module key QuickJS caches modules under: an absolute path, `node:x`,
/// `pi:host`, or a virtual module's canonical name.
pub(crate) fn resolve_key(specifier: &str, from: Option<&str>) -> Result<String, JsError> {
    resolve_kind(specifier, from, ResolveKind::Import).map(|(_, key)| key)
}

/// Like [`resolve_key`], also naming the kind: `builtin`, `virtual`, or `file`.
pub(crate) fn resolve_kind(
    specifier: &str,
    from: Option<&str>,
    kind: ResolveKind,
) -> Result<(&'static str, String), JsError> {
    let state = state();
    let base_dir = state.cwd().clone();
    let inline = |key: &str| state.inline_sources.borrow().contains_key(key);
    resolve_in(&state.shared, &state.shared.resolver, &base_dir, &inline, specifier, from, kind)
}

/// [`resolve_kind`] for any backend with the package cache of `resolver`: `inline` tells whether a
/// key names a module evaluated from a string.
pub(crate) fn resolve_in(
    shared: &Shared,
    resolver: &ModuleResolver,
    base_dir: &Path,
    inline: &dyn Fn(&str) -> bool,
    specifier: &str,
    from: Option<&str>,
    kind: ResolveKind,
) -> Result<(&'static str, String), JsError> {
    let from_path = from.map(Path::new).filter(|path| path.is_absolute());
    let has_source = |key: &str| inline(key) || registered_source(shared, key).is_some();
    if has_source(specifier) {
        return Ok(("file", specifier.to_string()));
    }
    // Absolute specifiers too: on Windows `C:/x/y.js` and `C:\x/y.js` name the key `C:\x\y.js`.
    let candidate = if specifier.starts_with('.') {
        let dir = from_path.and_then(Path::parent).unwrap_or(base_dir);
        Some(normalize(&dir.join(specifier)).display().to_string())
    } else if Path::new(specifier).is_absolute() {
        Some(normalize(Path::new(specifier)).display().to_string())
    } else {
        None
    };
    if let Some(candidate) = candidate {
        if has_source(&candidate) {
            return Ok(("file", candidate));
        }
        if let Some(found) = probe_source_file(shared, &candidate) {
            return Ok(("file", found));
        }
    }
    let virtual_modules = shared.modules.virtual_modules.read().unwrap_or_else(|poison| poison.into_inner());
    let lookup = |name: &str| virtual_modules.canonical_name(name);
    let resolved = resolver.resolve(specifier, from_path, base_dir, kind, &lookup)?;
    Ok(match resolved {
        Resolved::Builtin(name) => ("builtin", name),
        Resolved::Virtual(name) => ("virtual", name),
        Resolved::File(path) => ("file", path.display().to_string()),
    })
}

/// Whether `key` names a module evaluated from a string or a registered source file.
pub(crate) fn has_inline_source(state: &LoopState, key: &str) -> bool {
    state.inline_sources.borrow().contains_key(key) || registered_source(&state.shared, key).is_some()
}

/// A registered source file for an extensionless or directory specifier, probed like Node.
fn probe_source_file(shared: &Shared, base: &str) -> Option<String> {
    const SUFFIXES: [&str; 8] = [".js", ".mjs", ".cjs", ".ts", ".json", "/index.js", "/index.mjs", "/index.ts"];
    let files = shared.modules.source_files.read().unwrap_or_else(|poison| poison.into_inner());
    if files.is_empty() {
        return None;
    }
    let base = base.trim_end_matches(['/', '\\']);
    SUFFIXES
        .iter()
        .map(|suffix| normalize(Path::new(&format!("{base}{suffix}"))).display().to_string())
        .find(|key| files.contains_key(key))
}

/// The source of a file registered with `register_source_files`.
pub(crate) fn registered_source(shared: &Shared, key: &str) -> Option<std::sync::Arc<str>> {
    shared.modules.source_files.read().unwrap_or_else(|poison| poison.into_inner()).get(key).cloned()
}

fn inline_source(state: &LoopState, key: &str) -> Option<String> {
    if let Some(source) = state.inline_sources.borrow().get(key) {
        return Some(source.clone());
    }
    let files = state.shared.modules.source_files.read().unwrap_or_else(|poison| poison.into_inner());
    files.get(key).map(|source| source.to_string())
}

/// Make `name` (relative names resolve against the cwd) load from `source`; returns its key.
pub(crate) fn register_inline(name: &str, source: String) -> String {
    let state = state();
    let path = Path::new(name);
    let key = if path.is_absolute() { normalize(path) } else { normalize(&state.cwd().join(path)) };
    let key = key.display().to_string();
    if state.module_hooks.get() {
        let mut files = state.shared.modules.source_files.write().unwrap_or_else(|poison| poison.into_inner());
        files.insert(key.clone(), source.into());
    } else {
        state.inline_sources.borrow_mut().insert(key.clone(), source);
    }
    key
}

thread_local! {
    /// The last import resolved, as (key, specifier, base). QuickJS loads a module right after
    /// it resolves the import that first names it, so the loader can tell which import that was.
    static LAST_IMPORT: RefCell<Option<(String, String, String)>> = const { RefCell::new(None) };
}

// Only resolver-created errors get Node's coded heading, not a user throw with the same code.
fn throw_resolution(ctx: &Ctx<'_>, error: &JsError) -> rquickjs::Error {
    if error.code.as_deref() != Some("ERR_MODULE_NOT_FOUND") {
        return throw(ctx, error);
    }
    let url = error.data.as_ref().and_then(|data| data.get("url")).and_then(|value| value.as_str());
    let make_error = state().internal(ctx).and_then(|internal| internal.get::<_, Function>("moduleNotFound"));
    match make_error.and_then(|make| make.call((error.message.as_str(), url))) {
        Ok(value) => ctx.throw(value),
        Err(failure) => failure,
    }
}

struct PiResolver;

impl Resolver for PiResolver {
    fn resolve<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        let key: String = if state().module_hooks.get() {
            let internal = state().internal(ctx)?;
            let hook: Function = internal.get("hookResolve")?;
            let kind = attributes.map(|attrs| attrs.get_type()).transpose()?.flatten();
            hook.call((name, base, kind))?
        } else {
            resolve_key(name, Some(base)).map_err(|error| throw_resolution(ctx, &error))?
        };
        LAST_IMPORT.set(Some((key.clone(), name.to_string(), base.to_string())));
        Ok(key)
    }
}

struct PiLoader;

impl Loader for PiLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, Declared>> {
        if state().module_hooks.get() {
            let kind = attributes.map(|attrs| attrs.get_type()).transpose()?.flatten();
            if let Some(module) = hooked_load(ctx, name, kind).map_err(|error| throw(ctx, &error))? {
                return Ok(module);
            }
        }
        load(ctx, name).map_err(|error| throw(ctx, &error))
    }
}

fn load<'js>(ctx: &Ctx<'js>, key: &str) -> Result<Module<'js, Declared>, JsError> {
    let state = state();
    if let Some(source) = inline_source(&state, key) {
        let transpiled = state.shared.transpiler.get_or_transpile_in_memory(Path::new(key), &source)?;
        return load_source(ctx, key, transpiled, None);
    }
    if key.starts_with("node:") || key == "pi:host" {
        let name = key.strip_prefix("node:").unwrap_or(key);
        return facade(ctx, key, "builtinFacade", (name.to_string(),));
    }
    let module =
        state.shared.modules.virtual_modules.read().unwrap_or_else(|poison| poison.into_inner()).get(key).cloned();
    if let Some(module) = module {
        return load_virtual(ctx, key, module);
    }
    let path = PathBuf::from(key);
    if path.extension().is_some_and(|ext| ext == "json") {
        let text = std::fs::read_to_string(&path).map_err(|error| JsError::from_io(&error, "open", Some(key)))?;
        let value = ctx.json_parse(text).map_err(|error| caught(ctx, error))?;
        return facade(ctx, key, "valueFacade", (key.to_string(), value));
    }
    let source = std::fs::read_to_string(&path).map_err(|error| JsError::from_io(&error, "open", Some(key)))?;
    let transpiled = state.shared.transpiler.get_or_transpile(&path, &source)?;
    load_source(ctx, key, transpiled, None)
}

/// Run `module.register` load hooks; `None` when no hook supplied the module.
fn hooked_load<'js>(ctx: &Ctx<'js>, key: &str, kind: Option<String>) -> Result<Option<Module<'js, Declared>>, JsError> {
    let internal = state().internal(ctx).map_err(|error| caught(ctx, error))?;
    let hook: Function = internal.get("hookLoad").map_err(|error| caught(ctx, error))?;
    let result: Option<rquickjs::Object> = hook.call((key, kind.as_deref())).map_err(|error| caught(ctx, error))?;
    let Some(result) = result else { return Ok(None) };
    let format: String = result.get("format").map_err(|error| caught(ctx, error))?;
    let source: Option<String> = result.get("source").map_err(|error| caught(ctx, error))?;
    let module = match (format.as_str(), source) {
        ("builtin", _) => facade(ctx, key, "builtinFacade", (key.strip_prefix("node:").unwrap_or(key).to_string(),))?,
        ("commonjs", source) => {
            let file = result.get::<_, Option<String>>("filename").map_err(|error| caught(ctx, error))?;
            cjs_module(ctx, key, source, None, file.as_deref())?
        }
        ("json", Some(source)) => {
            let value = ctx.json_parse(source).map_err(|error| caught(ctx, error))?;
            facade(ctx, key, "valueFacade", (key.to_string(), value, kind))?
        }
        (_, source) => {
            let path = hook_path(key, &format);
            let transpiled =
                state().shared.transpiler.get_or_transpile_in_memory(&path, &source.unwrap_or_default())?;
            load_source(ctx, key, transpiled, kind.as_deref())?
        }
    };
    Ok(Some(module))
}

fn hook_path(key: &str, format: &str) -> PathBuf {
    let path = Path::new(key);
    if format == "module" && !crate::transpile::needs_transform(path) {
        path.with_extension("mjs")
    } else {
        path.to_owned()
    }
}

fn load_source<'js>(
    ctx: &Ctx<'js>,
    key: &str,
    transpiled: std::sync::Arc<Transpiled>,
    kind: Option<&str>,
) -> Result<Module<'js, Declared>, JsError> {
    let shared = state().shared.clone();
    match transpiled.format {
        ModuleFormat::Esm => {
            let compiled = shared.prefetch.compiled.take(key, &transpiled);
            let (text, offset) = match &compiled {
                Some(_) => (String::new(), esm_prefix(key, &transpiled.free_globals).chars().count()),
                None => esm_text(key, &transpiled),
            };
            crate::transpile::sourcemap::register_module_map(
                key,
                kind,
                transpiled.map.is_some().then_some(transpiled),
                offset as u32,
            );
            match compiled {
                Some(code) => code.load(ctx),
                None => Module::declare(ctx.clone(), key, text),
            }
            .map_err(|error| caught(ctx, error))
        }
        ModuleFormat::CommonJs => cjs_module(ctx, key, None, Some(&transpiled.cjs_exports), None),
    }
}

/// A CommonJS file as a module that runs the file when it is evaluated. `source`, from a load
/// hook, replaces the file's text; `scanned` is what the file exports, when the loader has it.
fn cjs_module<'js>(
    ctx: &Ctx<'js>,
    key: &str,
    source: Option<String>,
    scanned: Option<&CjsExports>,
    filename: Option<&str>,
) -> Result<Module<'js, Declared>, JsError> {
    let module = (|| {
        let internal = state().internal(ctx)?;
        let prepare: Function = internal.get("cjsModule")?;
        let scanned = scanned.map(|scanned| cjs::exports_object(ctx, scanned)).transpose()?;
        let (specifier, base) = LAST_IMPORT.with_borrow(|last| match last {
            Some((last_key, specifier, base)) if last_key == key => (Some(specifier.clone()), Some(base.clone())),
            _ => (None, None),
        });
        let prepared: Object = prepare.call((filename.unwrap_or(key), source, scanned, specifier, base))?;
        cjs_module::declare(ctx, key, &prepared.get("names")?, &prepared.get("evaluate")?)
    })();
    module.map_err(|error| caught(ctx, error))
}

fn load_virtual<'js>(ctx: &Ctx<'js>, key: &str, module: VirtualModule) -> Result<Module<'js, Declared>, JsError> {
    match module {
        VirtualModule::Source(source) => {
            register_source_map(key, None, 0);
            Module::declare(ctx.clone(), key, source).map_err(|error| caught(ctx, error))
        }
        VirtualModule::Json(_) | VirtualModule::Native(_) => facade(ctx, key, "virtualFacade", (key.to_string(),)),
    }
}

/// Declare a module whose source the bootstrap's `method` generates.
fn facade<'js, A>(ctx: &Ctx<'js>, key: &str, method: &str, args: A) -> Result<Module<'js, Declared>, JsError>
where
    A: rquickjs::function::IntoArgs<'js>,
{
    let internal = state().internal(ctx).map_err(|error| caught(ctx, error))?;
    let generate: Function = internal.get(method).map_err(|error| caught(ctx, error))?;
    let source: String = generate.call(args).map_err(|error| caught(ctx, error))?;
    Module::declare(ctx.clone(), key, source).map_err(|error| caught(ctx, error))
}

/// File text that still parses after a prefix and passes as a C string: a leading hashbang
/// becomes a line comment, and each raw NUL becomes a `\x00` escape. The escape changes only
/// the raw text of a template literal (`String.raw`).
pub(crate) fn embeddable(code: &str) -> Cow<'_, str> {
    if !code.starts_with("#!") && !code.contains('\0') {
        return Cow::Borrowed(code);
    }
    let mut text = String::with_capacity(code.len() + 8);
    let body = match code.strip_prefix("#!") {
        Some(rest) => {
            text.push_str("//");
            rest
        }
        None => code,
    };
    let mut backslashes = 0usize;
    for c in body.chars() {
        if c == '\0' {
            // After an odd run of backslashes the NUL is already escaped.
            text.push_str(if backslashes % 2 == 1 { "x00" } else { "\\x00" });
            backslashes = 0;
            continue;
        }
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
        text.push(c);
    }
    Cow::Owned(text)
}

fn js_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into())
}

/// The text QuickJS compiles for an ES module, and the characters put before its code.
fn esm_text(key: &str, transpiled: &Transpiled) -> (String, usize) {
    let prefix = esm_prefix(key, &transpiled.free_globals);
    let offset = prefix.chars().count();
    (prefix + &embeddable(&transpiled.code), offset)
}

/// One line put before an ES module: `import.meta` fields and any CommonJS globals it reads.
fn esm_prefix(key: &str, globals: &FreeGlobals) -> String {
    // A query or fragment distinguishes module instances but is not part of the filename.
    let file_url = key.strip_prefix("file:").and_then(|_| url::Url::parse(key).ok());
    let filename = file_url.as_ref().and_then(|url| url.to_file_path().ok());
    let path = filename.as_deref().unwrap_or_else(|| Path::new(key));
    let file = js_string(&path.to_string_lossy());
    let dir = js_string(&path.parent().map(|dir| dir.display().to_string()).unwrap_or_default());
    let url = file_url.or_else(|| url::Url::from_file_path(path).ok());
    let url = url.as_ref().map_or(key, url::Url::as_str);
    let mut prefix = format!(
        "import.meta.url = {}; import.meta.filename = {file}; import.meta.dirname = {dir}; \
         import.meta.resolve = (s) => globalThis.__pi_internal.resolveUrl(s, {file}); ",
        js_string(url)
    );
    if globals.require {
        prefix.push_str(&format!("const require = globalThis.__pi_internal.createRequire({file}); "));
    }
    if globals.filename {
        prefix.push_str(&format!("const __filename = {file}; "));
    }
    if globals.dirname {
        prefix.push_str(&format!("const __dirname = {dir}; "));
    }
    prefix
}

/// The error code of quickjs.c for a module that imports, directly or not, one that a caller is
/// still loading or evaluating.
const STILL_LOADING: &str = "ERR_MODULE_STILL_LOADING";
const REQUIRE_ASYNC: &str = "ERR_REQUIRE_ASYNC_MODULE";
/// The messages quickjs.c gives these errors. Errors from a nested `require` already have
/// Node's message and pass through.
const STILL_LOADING_MESSAGE: &str = "cannot import a module that is still loading";
const REQUIRE_ASYNC_MESSAGE: &str = "require() cannot load a module with top-level await";

/// `require` of an ES module, as in Node: it runs the module now and returns its namespace. It
/// fails for a module graph with top-level await and runs no other jobs.
/// `parent` is the file of the module that calls `require`.
pub(crate) fn require_sync<'js>(ctx: &Ctx<'js>, key: &str, parent: Option<&str>) -> rquickjs::Result<Value<'js>> {
    if state().module_hooks.get() {
        let pending: Function = state().internal(ctx)?.get("hookPending")?;
        if pending.call::<_, bool>((key,))? {
            return Err(throw(ctx, &require_race(key, parent, false)));
        }
    }
    require_module(ctx, key).map_err(|error| require_error(ctx, key, parent, error))
}

#[allow(unsafe_code)]
fn require_module<'js>(ctx: &Ctx<'js>, key: &str) -> rquickjs::Result<Value<'js>> {
    let key = CString::new(key)?;
    // The base `Module::import` passes; the key is resolved already.
    let base = match ctx.script_or_module_name(1) {
        Some(atom) => atom.to_string()?,
        None => String::new(),
    };
    let base = CString::new(base)?;
    // SAFETY: the context lives as long as `ctx`, and both strings outlive the call.
    let value = unsafe { qjs::JS_RequireModule(ctx.as_raw().as_ptr(), base.as_ptr(), key.as_ptr()) };
    // SAFETY: `JS_RequireModule` returns a value the caller owns, or `JS_EXCEPTION`.
    let value = unsafe { Value::from_raw(ctx.clone(), value) };
    if value.is_exception() { Err(rquickjs::Error::Exception) } else { Ok(value) }
}

fn require_race(key: &str, parent: Option<&str>, linking: bool) -> JsError {
    let status = if linking { "Unexpected module status 0. " } else { "" };
    // Node 22 raises an internal assertion. Node 24 gives the race its own code.
    let from = parent.map(|parent| format!(" (from {parent})")).unwrap_or_default();
    let message = format!(
        "{status}Cannot require() ES Module {key} because it is not yet fully loaded. \
         This may be caused by a race condition if the module is simultaneously dynamically \
         import()-ed via Promise.all(). Try await-ing the import() sequentially in a loop instead.{from}\n\
         This is caused by either a bug in Node.js or incorrect usage of Node.js internals.\n\
         Please open an issue with this stack trace at https://github.com/nodejs/node/issues\n"
    );
    JsError::new(message).with_code("ERR_INTERNAL_ASSERTION")
}

/// The Node error for a failed `require` of the ES module `key`.
fn require_error(ctx: &Ctx<'_>, key: &str, parent: Option<&str>, error: rquickjs::Error) -> rquickjs::Error {
    if !matches!(error, rquickjs::Error::Exception) {
        return error;
    }
    let error = ctx.catch();
    let field = |name: &str| error.as_exception().and_then(|error| error.get::<_, Option<String>>(name).ok().flatten());
    let (message, code) = match (field("code").as_deref(), field("message").as_deref()) {
        (Some("ERR_REQUIRE_ESM_RACE_CONDITION"), Some("dynamic import is linking")) => {
            return throw(ctx, &require_race(key, parent, true));
        }
        (Some(STILL_LOADING), Some(STILL_LOADING_MESSAGE)) => {
            let from = parent.map(|parent| format!(" (from {parent})")).unwrap_or_default();
            let message = format!(
                "Cannot require() ES Module {key} in a cycle.{from} A cycle involving require(esm) is not allowed to \
                 maintain invariants mandated by the ECMAScript specification. Try making at least part of the \
                 dependency in the graph lazily loaded."
            );
            (message, "ERR_REQUIRE_CYCLE_MODULE")
        }
        (Some(REQUIRE_ASYNC), Some(REQUIRE_ASYNC_MESSAGE)) => (
            format!(
                "require() cannot be used on an ESM graph with top-level await. Use import() instead.\n  Requiring {key}"
            ),
            REQUIRE_ASYNC,
        ),
        _ => return ctx.throw(error),
    };
    throw(ctx, &JsError::new(message).with_code(code))
}
