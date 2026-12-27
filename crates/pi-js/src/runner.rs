//! A `node`-style command line on pi-js, for children made by `child_process.fork` (or a
//! spawn of `process.execPath`). Host binaries call [`child_main`] first thing in `main`.

mod input;

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::runtime::{JsRuntime, JsRuntimeOptions};
use crate::transpile::TypeScriptMode;
use crate::{JsError, OutputStream, StdOutput};

/// Set in a child's environment when the parent wants it to run JavaScript like `node`.
pub const FORK_ENV: &str = "PI_JS_FORK";

/// Run the Node-style command line when this process is such a child; `None` otherwise. A child
/// whose arguments name no script on disk (such as pi's own `--mode rpc`) runs as the host binary.
/// Also takes over the descriptors the process inherited above stderr, for `fs` calls on them.
pub fn child_main() -> Option<i32> {
    crate::node::inherited::capture();
    std::env::var_os(FORK_ENV)?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cwd = std::env::current_dir().unwrap_or_else(|_| ".".into());
    if runs_host(&parse(args.clone()), &cwd) {
        return Some(run_host(&args));
    }
    Some(run_node_cli(args))
}

/// Whether a command line is for the host binary rather than `node`: options, no code to evaluate,
/// and a script that is neither on disk nor named like a module.
fn runs_host(cli: &NodeCli, cwd: &std::path::Path) -> bool {
    const MODULE_EXTENSIONS: [&str; 8] = ["js", "mjs", "cjs", "ts", "mts", "cts", "json", "node"];
    let Some(script) = cli.script.as_deref().filter(|script| *script != "-") else { return false };
    let path = std::path::Path::new(script);
    let module_like = path.extension().is_some_and(|ext| MODULE_EXTENSIONS.iter().any(|known| ext == *known));
    !cli.exec_argv.is_empty() && cli.eval.is_none() && !module_like && !cwd.join(path).exists()
}

fn run_host(args: &[String]) -> i32 {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => return fail_host(&error),
    };
    let mut command = std::process::Command::new(exe);
    command.args(args).env_remove(FORK_ENV);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        fail_host(&command.exec())
    }
    #[cfg(not(unix))]
    match command.status() {
        Ok(status) => status.code().unwrap_or(1),
        Err(error) => fail_host(&error),
    }
}

fn fail_host(error: &std::io::Error) -> i32 {
    crate::OutputSink::write(&StdOutput, OutputStream::Stderr, format!("{error}\n").as_bytes());
    1
}

#[derive(Debug, Default, PartialEq)]
struct NodeCli {
    exec_argv: Vec<String>,
    dns_order: Option<String>,
    unhandled_rejections: Option<String>,
    eval: Option<String>,
    input_type: Option<input::InputType>,
    no_strip_types: bool,
    transform_types: bool,
    no_warnings: bool,
    /// `-p`: print the result of the code from -e or stdin.
    print: bool,
    preload: Vec<String>,
    imports: Vec<String>,
    script: Option<String>,
    args: Vec<String>,
    /// Node's message for an option it rejects, after which it exits with code 9.
    error: Option<String>,
}

/// The options of Node 22 that take a value (src/node_options.cc), with the aliases of such options.
/// The value follows `=` or is the next argument.
const VALUE_OPTIONS: [&str; 75] = [
    "--allow-fs-read",
    "--allow-fs-write",
    "--build-snapshot-config",
    "--conditions",
    "-C",
    "--cpu-prof-dir",
    "--cpu-prof-interval",
    "--cpu-prof-name",
    "--debug-port",
    "--diagnostic-dir",
    "--disable-proto",
    "--disable-warning",
    "--dns-result-order",
    "--env-file",
    "--env-file-if-exists",
    "--eval",
    "-e",
    "--experimental-config-file",
    "--experimental-default-type",
    "--experimental-loader",
    "--loader",
    "--experimental-sea-config",
    "--experimental-test-isolation",
    "--heap-prof-dir",
    "--heap-prof-interval",
    "--heap-prof-name",
    "--heapsnapshot-near-heap-limit",
    "--heapsnapshot-signal",
    "--icu-data-dir",
    "--import",
    "--input-type",
    "--inspect-port",
    "--inspect-publish-uid",
    "--localstorage-file",
    "--max-http-header-size",
    "--max-old-space-size-percentage",
    "--network-family-autoselection-attempt-timeout",
    "--openssl-config",
    "--redirect-warnings",
    "--report-dir",
    "--report-directory",
    "--report-filename",
    "--report-signal",
    "--require",
    "-r",
    "--run",
    "--secure-heap",
    "--secure-heap-min",
    "--security-revert",
    "--security-reverts",
    "--snapshot-blob",
    "--stack-trace-limit",
    "--test-concurrency",
    "--test-coverage-branches",
    "--test-coverage-exclude",
    "--test-coverage-functions",
    "--test-coverage-include",
    "--test-coverage-lines",
    "--test-name-pattern",
    "--test-reporter",
    "--test-reporter-destination",
    "--test-shard",
    "--test-skip-pattern",
    "--test-timeout",
    "--title",
    "--tls-cipher-list",
    "--tls-keylog",
    "--trace-event-categories",
    "--trace-event-file-pattern",
    "--trace-require-module",
    "--unhandled-rejections",
    "--use-largepages",
    "--v8-pool-size",
    "--watch-kill-signal",
    "--watch-path",
];

/// Parse options as Node's OptionsParser does (src/node_options-inl.h) up to the first argument that is
/// not one, or `--`. Options Node does not have stay in `exec_argv` without a value, for host command
/// lines (see [`runs_host`]).
fn parse(args: Vec<String>) -> NodeCli {
    let mut cli = NodeCli::default();
    let mut input_type = None;
    let mut iter = args.into_iter().peekable();
    while let Some(arg) = iter.next_if(|arg| arg.len() > 1 && arg.starts_with('-')) {
        if arg == "--" {
            break;
        }
        cli.exec_argv.push(arg.clone());
        let (written, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ => (arg.as_str(), None),
        };
        // Node reads `--max_http_header_size` as `--max-http-header-size`.
        let name: String = written.char_indices().map(|(at, c)| if at >= 2 && c == '_' { '-' } else { c }).collect();
        if name.strip_prefix("--no-").is_some_and(|rest| VALUE_OPTIONS.contains(&format!("--{rest}").as_str())) {
            cli.error = Some(format!("{arg} is an invalid negation because it is not a boolean option"));
            return cli;
        }
        match name.as_str() {
            "--experimental-transform-types" => {
                cli.transform_types = true;
                cli.no_strip_types = false;
            }
            "--no-experimental-transform-types" => cli.transform_types = false,
            "--experimental-strip-types" => cli.no_strip_types = false,
            "--no-experimental-strip-types" => cli.no_strip_types = true,
            "--strip-types" | "--no-strip-types" | "--transform-types" | "--no-transform-types" => {
                cli.error = Some(format!("bad option: {arg}"));
                return cli;
            }
            "--no-warnings" => cli.no_warnings = true,
            "--warnings" => cli.no_warnings = false,
            _ => {}
        }
        // `-p` and `--print` take the next argument as code unless it looks like an option; `-pe` always does.
        let print = matches!(name.as_str(), "-p" | "--print" | "-pe");
        let code_follows = iter.peek().is_some_and(|next| !next.is_empty() && !next.starts_with('-'));
        cli.print |= print;
        let (name, original) = match name.as_str() {
            "-pe" => ("--eval".to_string(), "--eval".to_string()),
            "-p" | "--print" if code_follows => ("--eval".to_string(), "--eval".to_string()),
            _ if print || !VALUE_OPTIONS.contains(&name.as_str()) => continue,
            _ if inline.is_some() => (name, format!("{written}=")),
            _ => (name, written.to_string()),
        };
        let value = match inline.filter(|_| !print) {
            Some(value) => Some(value.to_string()).filter(|value| !value.is_empty()),
            None => iter.next_if(|value| !value.starts_with('-')).inspect(|value| cli.exec_argv.push(value.clone())),
        };
        let Some(value) = value else {
            cli.error = Some(format!("{original} requires an argument"));
            return cli;
        };
        // Node reads `\-` at the start of a value as `-`.
        let value = if value.starts_with("\\-") { value[1..].to_string() } else { value };
        match name.as_str() {
            "--eval" | "-e" => cli.eval = Some(value),
            "--require" | "-r" => cli.preload.push(value),
            "--import" => cli.imports.push(value),
            "--input-type" => input_type = Some(value),
            "--dns-result-order" => cli.dns_order = Some(value),
            "--unhandled-rejections" => match value.as_str() {
                "none" | "warn" | "strict" | "throw" | "warn-with-error-code" => cli.unhandled_rejections = Some(value),
                _ => {
                    cli.error = Some("invalid value for --unhandled-rejections".into());
                    return cli;
                }
            },
            _ => {}
        }
    }
    if let Some(value) = input_type {
        match input::InputType::parse(&value) {
            Ok(kind) => cli.input_type = Some(kind),
            Err(error) => cli.error = Some(error),
        }
    }
    if cli.eval.is_none() {
        cli.script = iter.next();
    }
    cli.args = iter.collect();
    cli
}

pub(crate) fn worker_options(args: Vec<String>) -> Vec<Option<String>> {
    let cli = parse(args);
    vec![cli.error, cli.dns_order, cli.unhandled_rejections]
}

/// The state of the command line: whether an error stopped it, the code of -e, -p or stdin for an
/// error's source line, and the module for Node's handling of uncaught errors (js/process_fatal.js).
const COMMAND_LINE: &str = "__pi_internal.commandLine = { stopped: false, source: process._eval, evalSources: new Map(), fatal: null, \
    errors() { return (this.fatal ??= __pi_internal.processFatal(this)); }, \
    fail(error) { this.errors().uncaught('uncaughtException', error); this.stopped = true; } }; void 0";

/// Runs a step of the command line from top-level code, so that the script runs as few frames deep
/// as it can: each new Error records a backtrace entry per frame. Its error goes through Node's
/// uncaught exception path (js/process_events.js); returns whether that stopped the command line,
/// as Node runs nothing more of it after an error that a listener took.
async fn run_step(runtime: &JsRuntime, code: &str) -> Result<bool, JsError> {
    let source = format!(
        "try {{ {code} }} catch (error) {{ __pi_internal.commandLine.fail(error); }} __pi_internal.commandLine.stopped"
    );
    Ok(runtime.eval(source).await?.as_json().and_then(serde_json::Value::as_bool).unwrap_or(false))
}

/// The step that runs -e code, -p code or stdin. Node prints the result of -p at the 'exit' event.
fn eval_step(name: &str, print: bool) -> String {
    let print = if print { " process.on('exit', () => console.log(result));" } else { "" };
    format!(
        "const cli = __pi_internal.commandLine; __pi_internal.setupScript({name}); \
         cli.evalSources.set({name}, cli.display ?? cli.source); \
         const result = __pi_internal.runScript(0, cli.text ?? cli.source, {name}, undefined, false);{print}",
        name = json(name),
    )
}

fn json(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

/// Run `node [options] [script | -e code | -p code] [args]` and return the exit code.
pub fn run_node_cli(args: Vec<String>) -> i32 {
    let mut cli = parse(args);
    if let Some(error) = &cli.error {
        let program = std::env::args().next().unwrap_or_else(|| "node".into());
        crate::OutputSink::write(&StdOutput, OutputStream::Stderr, format!("{program}: {error}\n").as_bytes());
        return 9;
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| ".".into());
    let exe = std::env::current_exe().map(|path| path.display().to_string()).unwrap_or_else(|_| "pi".into());
    let script = cli.script.as_ref().filter(|script| script.as_str() != "-").map(|script| {
        let path = cwd.join(script);
        crate::resolve::canonical(&path).display().to_string()
    });
    let mut options = JsRuntimeOptions::new(&cwd);
    let argv1 = script.clone().or_else(|| cli.script.clone());
    options.argv = std::iter::once(exe).chain(argv1).chain(cli.args.iter().cloned()).collect();
    options.env = Some(std::env::vars().filter(|(key, _)| key != FORK_ENV).collect::<BTreeMap<_, _>>());
    options.on_uncaught = Some(Arc::new(|_kind, error: &JsError| {
        crate::OutputSink::write(
            &StdOutput,
            OutputStream::Stderr,
            format!("{}\n", error.display_with_stack()).as_bytes(),
        );
        std::process::exit(1);
    }));
    let runtime = match JsRuntime::new(options) {
        Ok(runtime) => runtime,
        Err(error) => return fail(&error),
    };
    // Keep the runner's require private for string inputs. Preloads can install their own globals.
    let load = if script.is_some() { "globalThis.require" } else { "__pi_internal.commandLine.require" };
    let require = if script.is_some() || !cli.preload.is_empty() {
        let base = json(&cwd.join("[eval]").display().to_string());
        format!("{load} ??= __pi_internal.createRequire({base});")
    } else {
        String::new()
    };
    let result = futures::executor::block_on(async {
        // Send strings directly instead of parsing the source again as a JS string literal.
        let exec_argv = std::mem::take(&mut cli.exec_argv);
        let eval = cli.eval.clone();
        runtime
            .with(move |scope| {
                crate::runtime::state::state().emit_before_exit.set(true);
                let install = || -> rquickjs::Result<()> {
                    let process: rquickjs::Object = scope.ctx().globals().get("process")?;
                    process.set("execArgv", exec_argv)?;
                    if let Some(code) = eval {
                        process.prop("_eval", rquickjs::object::Property::from(code).enumerable().configurable())?;
                    }
                    Ok(())
                };
                install().map_err(|error| scope.caught(error))
            })
            .await?;
        let typescript = if cli.transform_types {
            "'transform'"
        } else if cli.no_strip_types {
            "false"
        } else {
            "'strip'"
        };
        runtime
            .eval(format!(
                "{COMMAND_LINE}; {require} process.features.typescript = {typescript}; \
                 __pi_internal.commandLine.noWarnings = {}; void 0",
                cli.no_warnings
            ))
            .await?;
        if let Some(mode) = &cli.unhandled_rejections {
            runtime.eval(format!("__pi_internal.commandLine.rejections = {}; void 0", json(mode))).await?;
        }
        if let Some(order) = &cli.dns_order {
            run_step(&runtime, &format!("__pi_internal.builtin('internal/dns_lookup').initialize({});", json(order)))
                .await?;
        }
        let mut stopped = false;
        for module in &cli.preload {
            stopped = run_step(&runtime, &format!("{load}({});", json(module))).await?;
            if stopped {
                break;
            }
        }
        if !stopped {
            input::run(&runtime, &cli, &cwd, script.as_deref()).await?;
        }
        runtime.idle().await?;
        run_step(
            &runtime,
            "if (__pi_internal.commandLine.pending && !process.exitCode) __pi_internal.commandLine.errors().unsettled(); process.exit();",
        )
        .await
        .map(|_| ())
    });
    match result {
        Ok(()) => 0,
        Err(error) => fail(&error),
    }
}

fn fail(error: &JsError) -> i32 {
    crate::OutputSink::write(&StdOutput, OutputStream::Stderr, format!("{}\n", error.display_with_stack()).as_bytes());
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn parses_node_command_lines() {
        let cli = parse(args(&["--no-warnings", "-r", "./pre.js", "main.js", "--flag", "x"]));
        assert_eq!(cli.exec_argv, args(&["--no-warnings", "-r", "./pre.js"]));
        assert_eq!(
            (cli.preload, cli.script, cli.args),
            (args(&["./pre.js"]), Some("main.js".into()), args(&["--flag", "x"]))
        );
        let eval = parse(args(&["-p", "1 + 1", "a"]));
        assert_eq!((eval.eval, eval.print, eval.args), (Some("1 + 1".into()), true, args(&["a"])));
        let inline = parse(args(&["--eval=x()", "--", "b"]));
        assert_eq!((inline.eval, inline.print, inline.args), (Some("x()".into()), false, args(&["b"])));
        assert_eq!(inline.exec_argv, args(&["--eval=x()"]));
    }

    /// Node 22 takes the value of an option from the next argument as from `=`, and parses options after
    /// -e up to the first argument that is not one.
    #[test]
    fn takes_option_values_from_the_next_argument() {
        let cli = parse(args(&["--max-http-header-size", "16384", "--title", "\\-t", "-C", "dev", "main.js", "x"]));
        assert_eq!(cli.exec_argv, args(&["--max-http-header-size", "16384", "--title", "\\-t", "-C", "dev"]));
        assert_eq!((cli.script, cli.args), (Some("main.js".into()), args(&["x"])));
        let after_eval = parse(args(&["-e", "1", "--title", "t", "--require", "./r.js", "a", "--title", "b"]));
        assert_eq!(after_eval.exec_argv, args(&["-e", "1", "--title", "t", "--require", "./r.js"]));
        assert_eq!((after_eval.preload, after_eval.script), (args(&["./r.js"]), None));
        assert_eq!(after_eval.args, args(&["a", "--title", "b"]));
        let print = parse(args(&["-p", "-e", "2", "--max_http_header_size", "1", "--import", "\\-i.mjs"]));
        assert_eq!((print.eval, print.print, print.imports), (Some("2".into()), true, args(&["-i.mjs"])));
        assert_eq!((parse(args(&["-pe", "3"])).eval, parse(args(&["--print"])).print), (Some("3".into()), true));
        let error = |list: &[&str]| parse(args(list)).error;
        assert_eq!(error(&["--title"]).as_deref(), Some("--title requires an argument"));
        assert_eq!(parse(args(&["-r", "-e", "1"])).script, None);
        assert_eq!(error(&["-r", "-e", "1"]).as_deref(), Some("-r requires an argument"));
        assert_eq!(error(&["--import="]).as_deref(), Some("--import= requires an argument"));
        assert_eq!(error(&["-pe"]).as_deref(), Some("--eval requires an argument"));
        assert_eq!(
            error(&["--no-loader", "x"]).as_deref(),
            Some("--no-loader is an invalid negation because it is not a boolean option")
        );
        let unknown = parse(args(&["--max-old-space-size", "100", "-e", "1"]));
        assert_eq!((unknown.script, unknown.eval, unknown.error), (Some("100".into()), None, None));
    }

    #[test]
    fn pi_command_lines_run_the_host() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("worker"), "").unwrap();
        let host = |list: &[&str]| runs_host(&parse(args(list)), dir.path());
        assert!(host(&["--no-session", "--mode", "rpc", "--extension", "boot.js"]));
        assert!(host(&["--mode", "json", "-p", "task"]));
        assert!(!host(&["worker", "x"]));
        assert!(!host(&["missing.js"]));
        assert!(!host(&["missing", "--mode", "rpc"]));
        assert!(!host(&["-e", "1"]));
        assert!(!host(&["-"]));
        assert!(!host(&["--no-warnings"]));
    }
}
