use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pi_ai::auth::OAuthLookup;
use pi_ai::env::{process_env_value, set_child_process_env};
use pi_coding_agent::acp::{AcpModeOptions, run_acp_mode};
use pi_coding_agent::agent_session::auth::configure_http_from_settings;
use pi_coding_agent::agent_session::{BUILTIN_EXTENSIONS, DiagnosticLevel, RuntimeDiagnostic};
use pi_coding_agent::app::{
    AppOptions, TrustPassSlot, create_app_runtime, format_no_models_available_message, package_trust_extensions,
};
use pi_coding_agent::auth_cli::run_auth_command;
use pi_coding_agent::cli::help_text_with_extensions;
use pi_coding_agent::cli::{Args, CommandOutput, OutputMode, normalize_session_name, parse_args};
use pi_coding_agent::completion::run_completion_command;
use pi_coding_agent::config::{agent_dir, env_flag, expand_tilde};
use pi_coding_agent::diagnostics::{
    guarded_stdout, print_timings, record_fatal_error, reset_timings, say_stdout, take_over_stdout, time,
};
use pi_coding_agent::doctor::{DoctorInputs, run_doctor_command};
use pi_coding_agent::export::{ExportTheme, export_from_file, export_markdown_from_file, is_markdown_path};
use pi_coding_agent::extension_ui::ExtensionMode;
use pi_coding_agent::extensions::rpc::ExtensionRpcHost;
use pi_coding_agent::files::process_cli_file_args;
use pi_coding_agent::interactive::startup_ui::startup_project_trust;
use pi_coding_agent::interactive::{InteractiveOptions, InteractiveStartup};
use pi_coding_agent::interactive_components::first_time_setup::should_run_first_time_setup;
use pi_coding_agent::mcp_cli::run_mcp_cli;
use pi_coding_agent::output_schema::OutputSchema;
use pi_coding_agent::packages::cli_commands::{extension_commands, run_extension_command, run_extension_flag};
use pi_coding_agent::packages::{PackageCommandOptions, run_config_command, run_package_command};
use pi_coding_agent::print_mode::run_print_mode;
use pi_coding_agent::rpc::{RpcModeOptions, run_rpc_mode};
use pi_coding_agent::session::branching::missing_session_cwd;
use pi_coding_agent::session::ids::assert_valid_session_id;
use pi_coding_agent::session::{
    NewSessionOptions, ResolvedSession, SessionManager, listing::resolve_session_arg, session_dir,
};
use pi_coding_agent::settings::{SettingsManager, SettingsOptions};
use pi_coding_agent::startup::{
    auto_trust_on_reload_cwd, install_update_commands, prepare_process, run_startup_benchmark,
    startup_benchmark_enabled, startup_changelog_once,
};
use pi_coding_agent::startup_dialogs::{self as dialogs, SessionPick};

// musl's malloc maps and unmaps large blocks on every allocation and takes a global lock.
#[cfg(target_env = "musl")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AppMode {
    Interactive,
    Print,
    Json,
    Rpc,
}

/// Upstream `resolveAppMode`: print mode when stdin or stdout is not a terminal.
fn app_mode(args: &Args, stdin_is_tty: bool, stdout_is_tty: bool) -> AppMode {
    match args.mode {
        Some(OutputMode::Rpc) => AppMode::Rpc,
        Some(OutputMode::Json) => AppMode::Json,
        _ if args.print || !stdin_is_tty || !stdout_is_tty => AppMode::Print,
        _ => AppMode::Interactive,
    }
}

/// Upstream `isPlainRuntimeMetadataCommand`: `--help` or `--list-models` without `-p` or `--mode`.
fn is_plain_runtime_metadata_command(args: &Args) -> bool {
    !args.print && args.mode.is_none() && (args.help || args.list_models.is_some())
}

fn extension_load_failure_hint() -> String {
    let app = pi_coding_agent::resources::brand::APP_NAME;
    format!("Hint: Start without extensions using \"{app} -ne\".")
}

/// OAuth providers for token refresh; the OAuth stream supplies the built-in table.
fn oauth_lookup() -> OAuthLookup {
    Arc::new(pi_ai::auth::oauth::builtin_oauth)
}

/// `200000` as `200K`, `1000000` as `1M`, `1500000` as `1.5M`.
fn format_token_count(count: u64) -> String {
    let scaled = |value: f64, unit: &str| {
        if value.fract() == 0.0 { format!("{value}{unit}") } else { format!("{value:.1}{unit}") }
    };
    match count {
        1_000_000.. => scaled(count as f64 / 1_000_000.0, "M"),
        1_000.. => scaled(count as f64 / 1_000.0, "K"),
        _ => count.to_string(),
    }
}

/// Whether every word of `query` appears in `text` as an ordered run of characters.
fn fuzzy_matches(text: &str, query: &str) -> bool {
    let text = text.to_lowercase();
    query.to_lowercase().split_whitespace().all(|word| {
        let mut chars = text.chars();
        word.chars().all(|wanted| chars.any(|c| c == wanted))
    })
}

/// `--list-models [search]`: models with configured auth, as an aligned table. The runtime is
/// created first, so `--api-key`, `-a`/`-na`, and providers extensions register count too.
async fn list_models(search: &str, args: &Args, cwd: &Path, agent_dir: &Path) -> anyhow::Result<()> {
    let options = AppOptions { oauth: Some(oauth_lookup()), ..AppOptions::from_args(args, cwd, agent_dir) };
    let runtime = create_app_runtime(options, SessionManager::in_memory(cwd)).await?;
    let model_runtime = runtime.session().model_runtime().clone();
    if let Some(error) = model_runtime.load_error() {
        eprintln!("Warning: errors loading models.json:\n{error}");
    }
    let mut models = model_runtime.available_models();
    if models.is_empty() {
        say_stdout(&format_no_models_available_message());
        return Ok(());
    }
    if !search.is_empty() {
        models.retain(|model| fuzzy_matches(&format!("{} {}", model.provider, model.id), search));
        if models.is_empty() {
            say_stdout(&format!("No models matching \"{search}\""));
            return Ok(());
        }
    }
    models.sort_by(|a, b| (&a.provider, &a.id).cmp(&(&b.provider, &b.id)));
    let yes_no = |flag: bool| if flag { "yes" } else { "no" }.to_string();
    let mut rows = vec![["provider", "model", "context", "max-out", "thinking", "images"].map(String::from)];
    rows.extend(models.iter().map(|model| {
        [
            model.provider.clone(),
            model.id.clone(),
            format_token_count(model.context_window),
            format_token_count(model.max_tokens),
            yes_no(model.reasoning),
            yes_no(model.input.iter().any(|input| input == "image")),
        ]
    }));
    let widths: Vec<usize> =
        (0..6).map(|column| rows.iter().map(|row| row[column].chars().count()).max().unwrap_or(0)).collect();
    for row in rows {
        let cells: Vec<String> = row.iter().zip(&widths).map(|(cell, width)| format!("{cell:<width$}")).collect();
        say_stdout(&cells.join("  "));
    }
    runtime.dispose().await;
    Ok(())
}

/// Print the output of a subcommand and return its exit code.
fn print_output(output: CommandOutput) -> i32 {
    print!("{}", output.stdout);
    eprint!("{}", output.stderr);
    output.code
}

/// A startup message for stdout, or stderr when RPC or JSON mode owns stdout.
fn say(line: &str) {
    let _ = writeln!(guarded_stdout(), "{line}");
}

/// Print `question` and read one trimmed line from the terminal.
fn ask(question: &str) -> anyhow::Result<String> {
    print!("{question}");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(answer.trim().to_string())
}

/// A startup failure already reported to the user, with the exit code.
#[derive(Debug)]
struct Exit(i32);

impl std::fmt::Display for Exit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "exit {}", self.0)
    }
}

impl std::error::Error for Exit {}

fn fail(message: impl std::fmt::Display) -> Exit {
    eprintln!("Error: {message}");
    Exit(1)
}

/// Upstream `validateForkFlags` and `validateSessionIdFlags`.
fn validate_session_flags(args: &Args) -> Result<(), Exit> {
    fn conflicts(flags: &[(bool, &'static str)]) -> Vec<&'static str> {
        flags.iter().filter(|(set, _)| *set).map(|(_, flag)| *flag).collect()
    }
    if args.fork.is_some() {
        let found = conflicts(&[
            (args.session.is_some(), "--session"),
            (args.continue_session, "--continue"),
            (args.resume, "--resume"),
            (args.no_session, "--no-session"),
        ]);
        if !found.is_empty() {
            return Err(fail(format!("--fork cannot be combined with {}", found.join(", "))));
        }
    }
    if let Some(id) = &args.session_id {
        let found = conflicts(&[
            (args.session.is_some(), "--session"),
            (args.continue_session, "--continue"),
            (args.resume, "--resume"),
        ]);
        if !found.is_empty() {
            return Err(fail(format!("--session-id cannot be combined with {}", found.join(", "))));
        }
        assert_valid_session_id(id).map_err(fail)?;
    }
    Ok(())
}

struct SessionPlace<'a> {
    cwd: &'a Path,
    agent_dir: &'a Path,
    /// `--session-dir`, `PI_CODING_AGENT_SESSION_DIR`, or the `sessionDir` setting.
    dir_override: Option<&'a Path>,
    interactive: bool,
    settings: &'a SettingsManager,
}

impl SessionPlace<'_> {
    fn dir(&self) -> PathBuf {
        self.dir_override.map(Path::to_path_buf).unwrap_or_else(|| session_dir(self.agent_dir, self.cwd))
    }

    fn fork(&self, source: &Path, id: Option<String>) -> Result<SessionManager, Exit> {
        let options = NewSessionOptions { id, parent_session: None };
        SessionManager::fork_from(source, self.cwd, self.dir_override, self.agent_dir, options).map_err(fail)
    }
}

/// Upstream `createSessionManager`: the session the run starts with.
async fn create_session_manager(args: &Args, place: &SessionPlace<'_>) -> Result<SessionManager, Exit> {
    let id = args.session_id.clone();
    if args.no_session {
        return SessionManager::create_with(place.cwd, None, NewSessionOptions { id, parent_session: None })
            .map_err(fail);
    }
    if let Some(fork) = &args.fork {
        if let Some(id) = &id
            && SessionManager::find_by_id(place.cwd, id, place.dir_override, place.agent_dir).is_some()
        {
            return Err(fail(format!("Session already exists with id '{id}'")));
        }
        return match resolve_session_arg(fork, place.cwd, place.dir_override, place.agent_dir) {
            ResolvedSession::Path(path) | ResolvedSession::Local(path) | ResolvedSession::Global { path, .. } => {
                place.fork(&path, id)
            }
            ResolvedSession::NotFound(arg) => Err(fail(format!("No session found matching '{arg}'"))),
        };
    }
    if let Some(session) = &args.session {
        return match resolve_session_arg(session, place.cwd, place.dir_override, place.agent_dir) {
            ResolvedSession::Path(path) | ResolvedSession::Local(path) => {
                SessionManager::open_with(&path, place.dir_override, None).map_err(fail)
            }
            ResolvedSession::Global { path, cwd } => {
                say(&format!("Session found in different project: {cwd}"));
                let answer = if place.interactive {
                    ask("Fork this session into current directory? [y/N] ")
                } else {
                    Ok(String::new())
                };
                if !answer.is_ok_and(|answer| answer.eq_ignore_ascii_case("y") || answer.eq_ignore_ascii_case("yes")) {
                    say("Aborted.");
                    return Err(Exit(0));
                }
                place.fork(&path, None)
            }
            ResolvedSession::NotFound(arg) => Err(fail(format!("No session found matching '{arg}'"))),
        };
    }
    let dir = place.dir();
    if args.resume {
        let terminal = dialogs::process_terminal();
        let pick = dialogs::select_session_on(terminal, place.settings, place.cwd, place.dir_override, place.agent_dir);
        return match tokio::task::LocalSet::new().run_until(pick).await {
            SessionPick::Selected(path) => SessionManager::open_with(&path, place.dir_override, None).map_err(fail),
            SessionPick::Exit => Err(Exit(0)),
            SessionPick::Cancelled => {
                say("\x1b[2mNo session selected\x1b[22m");
                Err(Exit(0))
            }
        };
    }
    if args.continue_session {
        return SessionManager::continue_recent(place.cwd, &dir, place.agent_dir).map_err(fail);
    }
    if let Some(id) = &id {
        if let Some(path) = SessionManager::find_by_id(place.cwd, id, place.dir_override, place.agent_dir) {
            return SessionManager::open_with(&path, place.dir_override, None).map_err(fail);
        }
        eprintln!("Warning: No project session found with id '{id}'; creating a new session with that id.");
    }
    SessionManager::create_with(place.cwd, Some(&dir), NewSessionOptions { id, parent_session: None }).map_err(fail)
}

/// A stored session whose cwd is gone continues in the current directory after confirmation.
async fn check_session_cwd(session: SessionManager, place: &SessionPlace<'_>) -> Result<SessionManager, Exit> {
    let Some(missing) = missing_session_cwd(&session, place.cwd) else { return Ok(session) };
    if !place.interactive {
        return Err(fail(missing.error_message()));
    }
    let prompt = missing.prompt();
    let confirm = dialogs::confirm_missing_session_cwd_on(dialogs::process_terminal(), place.settings, &prompt);
    if !tokio::task::LocalSet::new().run_until(confirm).await {
        return Err(Exit(0));
    }
    let file = missing.session_file.unwrap_or_default();
    SessionManager::open_with(&file, place.dir_override, Some(&missing.fallback_cwd)).map_err(fail)
}

fn report(diagnostics: &[RuntimeDiagnostic]) {
    for diagnostic in diagnostics {
        match diagnostic.level {
            DiagnosticLevel::Error => eprintln!("Error: {}", diagnostic.message),
            DiagnosticLevel::Warning => eprintln!("Warning: {}", diagnostic.message),
            DiagnosticLevel::Info => eprintln!("{}", diagnostic.message),
        }
    }
}

async fn run(raw: Vec<String>) -> anyhow::Result<i32> {
    // Every mode, before anything starts a child process (upstream `takeProgramResumeToken`).
    let program_resume_token = pi_coding_agent::interactive::take_program_resume_token();
    if pi_coding_agent::experimental::process::run_internal_process_from_env(&raw).await? {
        return Ok(0);
    }
    // Before anything reads the agent directory, and before subcommands, so `pi --agent-dir D install` works.
    let raw = match pi_coding_agent::config::apply_agent_dir_arg(&raw) {
        Ok(raw) => raw,
        Err(message) => {
            eprintln!("Error: {message}");
            return Ok(1);
        }
    };
    if let Some(code) = pi_coding_agent::experimental::entry::run_experimental_entry(&raw).await {
        return Ok(code);
    }
    start(raw, program_resume_token).await.or_else(|error| error.downcast::<Exit>().map(|exit| exit.0))
}

fn resolve_startup_cwd(result: std::io::Result<PathBuf>) -> anyhow::Result<PathBuf> {
    result.map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            anyhow::anyhow!(
                "The current working directory no longer exists. Change to an existing directory and try again."
            )
        } else {
            error.into()
        }
    })
}

async fn start(raw: Vec<String>, program_resume_token: Option<String>) -> anyhow::Result<i32> {
    reset_timings(pi_coding_agent::diagnostics::timings::MAIN);
    set_child_process_env("PI_CODING_AGENT", "true");
    set_child_process_env("AI_AGENT", "pi");
    if raw.iter().any(|arg| arg == "--offline") || env_flag("PI_OFFLINE") {
        set_child_process_env("PI_OFFLINE", "1");
        set_child_process_env("PI_SKIP_VERSION_CHECK", "1");
    }
    let agent_dir = agent_dir();
    if let Some(code) = run_extension_command(&raw, &agent_dir) {
        return Ok(code);
    }
    if let Some(output) = run_completion_command(&raw, &agent_dir) {
        return Ok(print_output(output));
    }
    let crash_context = prepare_process(&agent_dir);
    if let Some(output) = run_auth_command(&raw, &agent_dir, oauth_lookup()).await {
        print!("{}", output.stdout);
        eprint!("{}", output.stderr);
        return Ok(output.code);
    }
    if let Some(output) = pi_coding_agent::usage_cli::run_usage_command(&raw, &agent_dir, oauth_lookup()).await {
        return Ok(print_output(output));
    }
    let cwd = resolve_startup_cwd(std::env::current_dir())?;
    let doctor = || DoctorInputs::from_env(cwd.clone(), agent_dir.clone(), oauth_lookup());
    if let Some(output) = run_doctor_command(&raw, doctor).await {
        return Ok(print_output(output));
    }
    if let Some(output) = pi_coding_agent::sessions_cli::run_command(&raw, &cwd, &agent_dir) {
        return Ok(print_output(output));
    }
    let bootstrap_settings = SettingsManager::create(&cwd, &agent_dir, SettingsOptions { project_trusted: false });
    configure_http_from_settings(&bootstrap_settings);
    let mut package_options = PackageCommandOptions::from_env(cwd.clone(), agent_dir.clone());
    package_options.builtin_extensions = BUILTIN_EXTENSIONS.iter().map(|name| name.to_string()).collect();
    package_options.trust_extensions = Some(package_trust_extensions(agent_dir.clone()));
    install_update_commands(&mut package_options);
    if let Some(code) = run_package_command(&raw, &package_options).await {
        return Ok(code);
    }
    let config_selector = (std::io::stdin().is_terminal() && std::io::stdout().is_terminal())
        .then(pi_coding_agent::interactive_components::config_selector::config_selector_fn);
    if let Some(code) = run_config_command(&raw, &package_options, config_selector.as_ref()).await {
        return Ok(code);
    }
    if let Some(code) = run_mcp_cli(&raw, &cwd, &agent_dir).await {
        return Ok(code);
    }
    let mut args = parse_args(&raw);
    for warning in &args.warnings {
        eprintln!("Warning: {warning}");
    }
    if !args.errors.is_empty() {
        for error in &args.errors {
            eprintln!("Error: {error}");
        }
        return Ok(1);
    }
    // `--version` and `--help` stay pi's: a host such as Paseo adds `--version` to its start command.
    if !args.version
        && !args.help
        && let Some(code) = run_extension_flag(&raw, &args.unknown_flags, &agent_dir)
    {
        return Ok(code);
    }
    time("parseArgs");
    if args.version {
        println!("{}", pi_coding_agent::platform::reported_version());
        return Ok(0);
    }
    let startup_settings = SettingsManager::create(
        &cwd,
        &agent_dir,
        SettingsOptions { project_trusted: args.project_trust_override.unwrap_or(true) },
    );
    configure_http_from_settings(&startup_settings);
    if let Some(input) = &args.export {
        let theme =
            startup_settings.theme().and_then(|name| ExportTheme::builtin(&name)).unwrap_or_else(ExportTheme::dark);
        let result = match args.messages.first().map(String::as_str) {
            Some(output) if is_markdown_path(output) => export_markdown_from_file(input, output),
            output => export_from_file(input, output, &theme),
        };
        return match result {
            Ok(path) => {
                println!("Exported to: {}", path.display());
                Ok(0)
            }
            Err(error) => Err(fail(format!("{error:#}")).into()),
        };
    }
    if args.terminal_login {
        args.mode = None;
    }
    let acp = args.mode == Some(OutputMode::Acp);
    // Fills the stdin tty cache in pi-js before any stdin reader starts; see `pi_js::runtime::stdin_is_tty`.
    let mut mode = app_mode(&args, pi_js::runtime::stdin_is_tty(), std::io::stdout().is_terminal());
    if mode != AppMode::Interactive && !acp && !is_plain_runtime_metadata_command(&args) {
        take_over_stdout()?;
    }
    if mode == AppMode::Rpc && !args.file_args.is_empty() {
        eprintln!("Error: @file arguments are not supported in RPC mode");
        return Ok(1);
    }
    validate_session_flags(&args)?;
    let migrations = pi_coding_agent::migrations::run_migrations(&cwd, &agent_dir);
    time("runMigrations");
    if args.help {
        let options = AppOptions { oauth: Some(oauth_lookup()), ..AppOptions::from_args(&args, &cwd, &agent_dir) };
        let flags = pi_coding_agent::app::extension_help_flags(&options, &cwd).await;
        say_stdout(&help_text_with_extensions(&flags, &extension_commands(&agent_dir)));
        return Ok(0);
    }
    if let Some(search) = &args.list_models {
        list_models(search, &args, &cwd, &agent_dir).await?;
        return Ok(0);
    }
    let print_mode = !acp && matches!(mode, AppMode::Print | AppMode::Json);
    let output_schema = OutputSchema::from_args(&args, &cwd, print_mode).map_err(fail)?;
    if acp {
        let options = AcpModeOptions {
            extension_host: Some(ExtensionRpcHost::shared()),
            ..AcpModeOptions::from_args(&args, &cwd, &agent_dir, oauth_lookup())
        };
        return Ok(run_acp_mode(options).await);
    }
    let appearance = if mode == AppMode::Interactive { pi_coding_agent::appearance::init(&agent_dir) } else { Ok(()) };
    if mode == AppMode::Interactive && should_run_first_time_setup(&pi_coding_agent::config::settings_path(&agent_dir))
    {
        tokio::task::LocalSet::new().run_until(dialogs::show_first_time_setup(&startup_settings)).await;
        time("firstTimeSetup");
    }
    if let (AppMode::Interactive, Some(theme)) = (mode, &args.use_theme) {
        startup_settings.apply_overrides(serde_json::json!({ "theme": theme }));
    }
    if startup_benchmark_enabled() && mode != AppMode::Interactive {
        return Err(fail("PI_STARTUP_BENCHMARK only supports interactive mode").into());
    }
    let startup_diagnostics: Vec<RuntimeDiagnostic> = startup_settings
        .drain_diagnostics()
        .iter()
        .map(|error| error.diagnostic())
        .chain(appearance.err())
        .map(RuntimeDiagnostic::warning)
        .collect();

    let env_session_dir =
        process_env_value(&pi_coding_agent::resources::brand::session_dir_env_var()).filter(|dir| !dir.is_empty());
    let dir_override = args
        .session_dir
        .as_deref()
        .or(env_session_dir.as_deref())
        .map(expand_tilde)
        .or_else(|| startup_settings.session_dir());
    let interactive = mode == AppMode::Interactive && std::io::stdin().is_terminal();
    let settings = &startup_settings;
    let place =
        SessionPlace { cwd: &cwd, agent_dir: &agent_dir, dir_override: dir_override.as_deref(), interactive, settings };
    let mut session_manager = check_session_cwd(create_session_manager(&args, &place).await?, &place).await?;
    if let Some(name) = &args.name {
        let Some(name) = normalize_session_name(name) else {
            return Err(fail("--name requires a non-empty value").into());
        };
        session_manager.append_session_info(&name)?;
    }

    let mut options = AppOptions {
        oauth: Some(oauth_lookup()),
        output_schema: output_schema.clone(),
        bind_mode: Some(match mode {
            _ if interactive => ExtensionMode::Tui,
            AppMode::Rpc => ExtensionMode::Rpc,
            AppMode::Json => ExtensionMode::Json,
            _ => ExtensionMode::Print,
        }),
        ..AppOptions::from_args(&args, &cwd, &agent_dir)
    };
    time("createSessionManager");
    let mut trust_diagnostics = Vec::new();
    let home = pi_coding_agent::config::home_dir();
    let auto_trust_cwd = auto_trust_on_reload_cwd(session_manager.cwd(), args.project_trust_override, &home);
    let early_editor = interactive
        && std::io::stdout().is_terminal()
        && migrations.deprecation_warnings.is_empty()
        && !startup_benchmark_enabled();
    let mut startup = InteractiveStartup::default();
    if mode == AppMode::Interactive {
        // The trust pass can load extensions that cache the app keybindings.
        pi_coding_agent::keybindings::KeybindingsManager::create(&agent_dir).install();
    }
    if interactive {
        let session_cwd = session_manager.cwd().to_path_buf();
        let local = tokio::task::LocalSet::new();
        let trust = local.run_until(startup_project_trust(&options, &session_cwd, settings));
        let (trusted, diagnostics, pass) = if early_editor { startup.capture_output(trust).await } else { trust.await };
        trust_diagnostics = diagnostics;
        options.startup_trust_pass = TrustPassSlot::new(pass);
        if let Some(trusted) = trusted {
            options.project_trust_decisions.push((session_cwd, trusted));
        }
    }
    time("createRuntime");
    let (runtime, files, stdin_content) = if early_editor {
        let Some((runtime, files)) =
            startup.create_runtime(options, session_manager, args.tui_mode, args.file_args, &cwd).await?
        else {
            return Ok(0);
        };
        (runtime, files, None)
    } else {
        let runtime = create_app_runtime(options, session_manager).await?;
        time("createAgentSessionRuntime");
        let mut stdin_content = None;
        if mode != AppMode::Rpc && !std::io::stdin().is_terminal() {
            let mut piped = String::new();
            std::io::stdin().read_to_string(&mut piped)?;
            stdin_content = Some(piped.trim().to_string()).filter(|text| !text.is_empty());
            if stdin_content.is_some() && mode == AppMode::Interactive {
                mode = AppMode::Print;
            }
        }
        time("readPipedStdin");
        (runtime, process_cli_file_args(&args.file_args, &cwd)?, stdin_content)
    };
    {
        let session = runtime.session();
        crash_context.set_session_file(session.session_file().as_deref());
        configure_http_from_settings(session.settings());
    }
    time("prepareInitialMessage");
    let mut parts: Vec<String> = stdin_content.into_iter().collect();
    if !files.text.is_empty() {
        parts.push(files.text.clone());
    }
    if !args.messages.is_empty() {
        parts.push(args.messages.remove(0));
    }
    let initial_message = (!parts.is_empty()).then(|| parts.concat());
    time("initTheme");
    if mode == AppMode::Interactive && !migrations.deprecation_warnings.is_empty() {
        print!("{}", pi_coding_agent::migrations::deprecation_warning_text(&migrations.deprecation_warnings));
        tokio::task::LocalSet::new().run_until(dialogs::wait_for_any_key_on(dialogs::process_terminal())).await;
        println!();
    }
    time("resolveModelScope");
    let runtime_diagnostics: Vec<RuntimeDiagnostic> =
        runtime.diagnostics().into_iter().filter(|diagnostic| !startup_diagnostics.contains(diagnostic)).collect();
    let has_errors = runtime_diagnostics.iter().any(|diagnostic| diagnostic.level == DiagnosticLevel::Error);
    if has_errors {
        drop(std::mem::take(&mut startup));
    }
    if mode != AppMode::Interactive || has_errors {
        report(&startup_diagnostics);
        report(&runtime_diagnostics);
    }
    if has_errors {
        if runtime_diagnostics.iter().any(|diagnostic| diagnostic.message.contains("Failed to load extension")) {
            eprintln!("\x1b[33m{}\x1b[39m", extension_load_failure_hint());
        }
        runtime.dispose().await;
        return Ok(1);
    }
    time("createAgentSession");
    if mode != AppMode::Interactive && runtime.session().model().is_none() {
        eprintln!("Error: {}", format_no_models_available_message());
        runtime.dispose().await;
        return Ok(1);
    }

    match mode {
        AppMode::Rpc => {
            print_timings();
            // Upstream refreshes catalogs in the background for RPC; interactive mode starts its own refresh.
            runtime.session().model_runtime().refresh_in_background();
            let options =
                RpcModeOptions { extension_host: Some(ExtensionRpcHost::shared()), ..RpcModeOptions::default() };
            Ok(run_rpc_mode(Arc::new(runtime), options).await)
        }
        AppMode::Print | AppMode::Json => {
            print_timings();
            let output = if mode == AppMode::Json { OutputMode::Json } else { OutputMode::Text };
            let runtime = Arc::new(runtime);
            Ok(run_print_mode(&runtime, output, initial_message, files.images, args.messages, output_schema).await)
        }
        _ => {
            let session = runtime.session();
            session.model_runtime().refresh_in_background();
            let has_messages = session.with_state(|state| !state.messages.is_empty());
            let changelog = startup_changelog_once(session.settings(), has_messages);
            let mut diagnostics = startup_diagnostics;
            diagnostics.extend(trust_diagnostics);
            diagnostics.extend(runtime_diagnostics);
            if !migrations.migrated_auth_providers.is_empty() {
                let providers = migrations.migrated_auth_providers.join(", ");
                diagnostics.push(RuntimeDiagnostic::warning(format!("Migrated credentials to auth.json: {providers}")));
            }
            let options = InteractiveOptions {
                initial_message,
                initial_images: files.images,
                initial_messages: args.messages,
                verbose: args.verbose,
                tui_mode: args.tui_mode,
                initial_theme_setting: args.use_theme.clone(),
                startup_diagnostics: diagnostics,
                model_fallback_message: runtime.model_fallback_message(),
                changelog_markdown: changelog.markdown,
                agent_dir: Some(agent_dir.clone()),
                auto_trust_on_reload_cwd: auto_trust_cwd,
                program_resume_token,
                ..InteractiveOptions::default()
            };
            if startup_benchmark_enabled() {
                run_startup_benchmark(Arc::new(runtime), options).await?;
                return Ok(0);
            }
            if let Err(error) = startup.run(Arc::new(runtime), options).await {
                if error.is::<pi_coding_agent::interactive::FatalErrorReported>() {
                    return Ok(1);
                }
                eprintln!("Error: {error:#}");
                let crashes = pi_coding_agent::diagnostics::crash_log_path(&agent_dir);
                if let Some(instructions) = record_fatal_error(&crashes, &crash_context, &error) {
                    eprintln!("\n{instructions}");
                }
                return Ok(1);
            }
            Ok(0)
        }
    }
}

/// Stack for the thread that drives `run` and for runtime workers. Windows gives the main thread
/// only 1 MiB, which deep debug-build futures overflow.
const STACK_SIZE: usize = 8 * 1024 * 1024;

/// Grow the file descriptor table while this process still has one thread. Linux grows the full
/// table of a process with several threads only after an RCU grace period, so the thread that
/// opens the 65th, 129th, ... descriptor (the pipes of parallel tool processes, sockets) stalls
/// for tens of milliseconds. Grown now, to 1024 slots or the soft limit, it costs microseconds and
/// a few KiB. Closing the probe keeps the table's size.
#[cfg(target_os = "linux")]
fn reserve_descriptor_table() {
    const SLOTS: u64 = 1024;
    let limit = rustix::process::getrlimit(rustix::process::Resource::Nofile).current.unwrap_or(SLOTS);
    let Ok(highest) = i32::try_from(limit.min(SLOTS).saturating_sub(1)) else { return };
    if highest < 64 {
        return;
    }
    if let Ok(null) = std::fs::File::open("/dev/null") {
        // The lowest free descriptor at or above `highest`, which grows the table to hold it.
        drop(rustix::io::fcntl_dupfd_cloexec(&null, highest));
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    reserve_descriptor_table();
    // child_process.fork in an extension starts this binary to run a script like node.
    if let Some(code) = pi_js::runner::child_main() {
        std::process::exit(code);
    }
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let driver = std::thread::Builder::new().name("main".into()).stack_size(STACK_SIZE).spawn(move || {
        pi_agent::loop_runtime::set_thread_stack_size(STACK_SIZE);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_stack_size(STACK_SIZE)
            .build()
            .expect("tokio runtime");
        let run = async {
            let code = run(raw).await;
            // An aborted background response sends its cancel request before the process exits.
            pi_ai::settle_background_responses(std::time::Duration::from_secs(15)).await;
            code
        };
        let code = match runtime.block_on(run) {
            Ok(code) => code,
            Err(error) => {
                eprintln!("Error: {error:#}");
                1
            }
        };
        // `exit` runs no destructors, so a TUI that was never stopped needs its terminal modes reset here.
        pi_tui::restore_terminals_on_exit();
        if code == 0
            && let Some(next) = pi_coding_agent::platform::process::take_next()
        {
            pi_coding_agent::signals::exit_into(&next);
        }
        pi_coding_agent::signals::exit_process(code);
    });
    // The driver exits the process itself; reaching here means it panicked.
    let _ = driver.expect("spawn the main thread").join();
    pi_coding_agent::signals::exit_process(101);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn reserving_grows_the_descriptor_table_and_leaves_no_descriptor_open() {
        let open = || std::fs::read_dir("/proc/self/fd").unwrap().count();
        let slots = || {
            let status = std::fs::read_to_string("/proc/self/status").unwrap();
            let line = status.lines().find_map(|line| line.strip_prefix("FDSize:")).unwrap();
            line.trim().parse::<u64>().unwrap()
        };
        let before = open();
        reserve_descriptor_table();
        let limit = rustix::process::getrlimit(rustix::process::Resource::Nofile).current.unwrap_or(1024);
        assert!(slots() >= limit.min(1024), "{} slots", slots());
        // Other tests' threads may open descriptors meanwhile; a leak would show as two more.
        assert!(open() < before + 2);
    }

    #[test]
    fn reports_a_deleted_startup_directory() {
        let error = resolve_startup_cwd(Err(std::io::Error::from(std::io::ErrorKind::NotFound))).unwrap_err();
        assert_eq!(
            error.to_string(),
            "The current working directory no longer exists. Change to an existing directory and try again."
        );
    }

    #[test]
    fn preserves_other_startup_directory_errors() {
        let source = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "cwd access denied");
        let error = resolve_startup_cwd(Err(source)).unwrap_err();
        let source = error.downcast_ref::<std::io::Error>().unwrap();
        assert_eq!(source.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(source.to_string(), "cwd access denied");
    }

    #[test]
    fn chooses_print_mode_when_a_stream_is_redirected() {
        let args = Args::default();
        assert_eq!(app_mode(&args, true, true), AppMode::Interactive);
        assert_eq!(app_mode(&args, false, true), AppMode::Print);
        assert_eq!(app_mode(&args, true, false), AppMode::Print);
        let json = Args { mode: Some(OutputMode::Json), ..Args::default() };
        assert_eq!(app_mode(&json, true, true), AppMode::Json);
    }

    #[test]
    fn formats_token_counts_and_fuzzy_search() {
        assert_eq!(
            [200_000, 1_000_000, 1_500_000, 999, 32_768].map(format_token_count),
            ["200K", "1M", "1.5M", "999", "32.8K"]
        );
        assert!(fuzzy_matches("anthropic claude-sonnet-4-5", "sonnet anth"));
        assert!(fuzzy_matches("openai gpt-5", "gpt5"));
        assert!(!fuzzy_matches("openai gpt-5", "claude"));
    }
}
