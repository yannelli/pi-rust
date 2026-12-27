//! Node's string entry points: --eval, --print and stdin.

use std::path::Path;

use super::{JsError, JsRuntime, NodeCli, TypeScriptMode, eval_step, json, run_step};
use crate::transpile::CliInput;

#[derive(Debug, PartialEq)]
pub(super) enum InputType {
    CommonJs,
    Module,
    CommonJsTypeScript,
    ModuleTypeScript,
}

impl InputType {
    pub(super) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "module" => Ok(Self::Module),
            "commonjs" => Ok(Self::CommonJs),
            "module-typescript" => Ok(Self::ModuleTypeScript),
            "commonjs-typescript" => Ok(Self::CommonJsTypeScript),
            _ => {
                Err(r#"--input-type must be "module","commonjs", "module-typescript" or "commonjs-typescript""#.into())
            }
        }
    }
}

const NO_PRINT: &str = "__pi_internal.commandLine.errors().rejectPrint();";
const NO_FILE: &str = "__pi_internal.commandLine.errors().rejectFile();";

pub(super) async fn run(runtime: &JsRuntime, cli: &NodeCli, cwd: &Path, script: Option<&str>) -> Result<(), JsError> {
    let (entry, evaluated) = if let Some(file) = script {
        if cli.imports.is_empty() {
            let load = if cli.input_type.is_some() {
                format!("() => {{ {NO_FILE} }}")
            } else {
                "(file) => import(file).then(undefined, (error) => __pi_internal.commandLine.errors().loaderError(error, false))".into()
            };
            run_step(
                runtime,
                &format!("__pi_internal.requireFile(__pi_internal.resolveMain({}), null, {load});", json(file)),
            )
            .await?;
            return Ok(());
        }
        let entry =
            if cli.input_type.is_some() { NO_FILE.to_owned() } else { format!("await import({});", json(file)) };
        (entry, false)
    } else {
        let (source, name) = match &cli.eval {
            Some(code) => (code.clone(), "[eval]"),
            None => (read_stdin(runtime).await?, "[stdin]"),
        };
        let (module, compiled) = match prepare(cli, cwd, &source) {
            Ok(input) => input,
            Err(error) => return report_syntax(runtime, error).await,
        };
        if cli.transform_types
            && !cli.no_strip_types
            && matches!(cli.input_type, Some(InputType::CommonJsTypeScript | InputType::ModuleTypeScript))
        {
            run_step(runtime, "process.emitWarning('Transform Types is an experimental feature and might change at any time', 'ExperimentalWarning');").await?;
        }
        if module && cli.print {
            run_step(runtime, NO_PRINT).await?;
            return Ok(());
        }
        if module {
            (module_step(runtime, cli, cwd, source, compiled).await?, false)
        } else {
            if let Some(input) = compiled {
                with_command(runtime, move |command| {
                    command.set("text", input.module.code.as_str())?;
                    command.set(
                        "display",
                        input.stripped.as_deref().or(input.generated.as_deref()).unwrap_or(&input.module.code),
                    )?;
                    input.register(name);
                    Ok(())
                })
                .await?;
            }
            let step = eval_step(name, cli.print);
            if cli.imports.is_empty() {
                run_step(runtime, &step).await?;
                return Ok(());
            }
            (step, true)
        }
    };
    // --import preloads and the entry share the loader's fatal-error path.
    let imports = serde_json::to_string(&cli.imports)?;
    let globals = if cli.eval.is_some() { "globalThis.module = __pi_internal.builtin('module');" } else { "" };
    runtime
        .eval(format!(
            "(async () => {{ let running = false; try {{ {globals} for (const specifier of {imports}) \
             await import(specifier); running = true; {{ {entry} }} }} catch (error) \
             {{ __pi_internal.commandLine.errors().loaderError(error, {evaluated} && running); }} }})(); void 0"
        ))
        .await?;
    Ok(())
}

async fn with_command<T: Send + 'static>(
    runtime: &JsRuntime,
    install: impl FnOnce(rquickjs::Object<'_>) -> rquickjs::Result<T> + Send + 'static,
) -> Result<T, JsError> {
    runtime
        .with(move |scope| {
            crate::runtime::state::state()
                .internal(scope.ctx())
                .and_then(|internal| internal.get("commandLine"))
                .and_then(install)
                .map_err(|error| scope.caught(error))
        })
        .await
}

async fn read_stdin(runtime: &JsRuntime) -> Result<String, JsError> {
    let source = std::io::read_to_string(std::io::stdin())?;
    with_command(runtime, move |command| {
        let text = rquickjs::String::from_str(command.ctx().clone(), &source)?;
        let process: rquickjs::Object = command.ctx().globals().get("process")?;
        process.set("_eval", text.clone())?;
        command.set("source", text)?;
        Ok(source)
    })
    .await
}

fn prepare(cli: &NodeCli, cwd: &Path, source: &str) -> Result<(bool, Option<CliInput>), JsError> {
    let typed = !cli.no_strip_types;
    let (module, extension) = match cli.input_type {
        Some(InputType::ModuleTypeScript) if typed => (true, "mts"),
        Some(InputType::CommonJsTypeScript) if typed => (false, "cts"),
        Some(InputType::Module) => {
            if !source.contains("await") {
                return Ok((true, None));
            }
            // QuickJS reports JS syntax errors at their original locations.
            return match crate::transpile::cli_input(&cwd.join("[eval1].mjs"), source, TypeScriptMode::Disabled) {
                Ok(text) => Ok((true, Some(text))),
                Err(error) if error.name == "SyntaxError" => Ok((true, None)),
                Err(error) => Err(error),
            };
        }
        _ => return Ok((false, None)),
    };
    let path = cwd.join("[eval]").with_extension(extension);
    let mode = if cli.transform_types { TypeScriptMode::Transform } else { TypeScriptMode::Strip };
    Ok((module, Some(crate::transpile::cli_input(&path, source, mode)?)))
}

async fn report_syntax(runtime: &JsRuntime, error: JsError) -> Result<(), JsError> {
    let header = error.data.as_ref().and_then(|data| data.get("header"));
    let (Some(code), Some(header)) = (error.code.as_deref(), header) else { return Err(error) };
    let step = format!(
        "__pi_internal.commandLine.errors().rejectTypeScript({}, {}, {header});",
        json(code),
        json(&error.message)
    );
    run_step(runtime, &step).await?;
    Ok(())
}

async fn module_step(
    runtime: &JsRuntime,
    cli: &NodeCli,
    cwd: &Path,
    code: String,
    compiled: Option<CliInput>,
) -> Result<String, JsError> {
    let file = cwd.join("[eval1]").display().to_string();
    let transformed = cli.transform_types && cli.input_type == Some(InputType::ModuleTypeScript);
    with_command(runtime, move |command| {
        let text = compiled.as_ref().map_or(code.as_str(), |input| &input.module.code);
        command.set("text", crate::modules::embeddable(text).as_ref())?;
        if let Some(input) = compiled {
            command.set("stripped", input.stripped.as_deref())?;
            if transformed {
                command.set("source", input.generated.as_deref().unwrap_or(&input.module.code))?;
            }
            input.register(&file);
        }
        command.set("filename", file)?;
        command.set("evaluate", rquickjs::Function::new(command.ctx().clone(), evaluate)?)
    })
    .await?;
    Ok("const cli = __pi_internal.commandLine; \
         cli.evalSources.set(cli.filename, cli.stripped ?? cli.source); \
         cli.wait = (offset, value) => { cli.awaitOffset = offset; return __pi_aw(value); }; \
         const text = cli.text; \
         const run = () => cli.evaluate(cli.filename, text, s => __pi_internal.resolveUrl(s, cli.filename)); \
         cli.pending = cli.filename; try { \
           if (__pi_internal.evaluateWithHooks) await __pi_internal.evaluateWithHooks(cli.filename, text, run); \
           else await run(); \
         } finally { cli.pending = undefined; }"
        .to_owned())
}

// A dynamic import would resolve a promise with the namespace and call an exported then().
fn evaluate<'js>(
    ctx: rquickjs::Ctx<'js>,
    file: String,
    source: String,
    resolve: rquickjs::Function<'js>,
) -> rquickjs::Result<rquickjs::Promise<'js>> {
    let module = rquickjs::Module::declare(ctx, file.as_str(), source)?;
    let meta = module.meta()?;
    let path = Path::new(&file);
    let url = url::Url::from_file_path(path)
        .map_err(|()| rquickjs::Exception::throw_message(module.ctx(), "Invalid module entry path"))?;
    meta.set("dirname", path.parent().unwrap_or(Path::new(".")).display().to_string())?;
    meta.set("filename", file.as_str())?;
    meta.set("main", true)?;
    meta.set("resolve", resolve)?;
    meta.set("url", url.as_str())?;
    module.eval().map(|(_, promise)| promise)
}
