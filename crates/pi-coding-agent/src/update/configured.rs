//! A self-update command the user configures (upstream `getConfiguredSelfUpdateArgv` and
//! `runConfiguredSelfUpdate`): `PI_SELF_UPDATE_COMMAND` or the global `selfUpdateCommand`
//! setting replaces install-method detection, for pi provided by a wrapper or another package
//! manager.

use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;

use pi_ai::env::ChildProcessEnv as _;
use tokio_util::sync::CancellationToken;

use super::release::UpdateError;
use crate::resources::brand::APP_NAME;

pub const SELF_UPDATE_COMMAND_ENV: &str = "PI_SELF_UPDATE_COMMAND";

/// What `{packageName}` stands for: the Cargo package that provides pi-rust, the name
/// [`super::CARGO_UPDATE_COMMAND`] installs. Upstream fills in its npm package name.
pub const SELF_UPDATE_PACKAGE_NAME: &str = env!("CARGO_PKG_NAME");

/// A command `pi update` runs, with the text it shows for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelfUpdateCommand {
    pub command: String,
    pub args: Vec<String>,
    pub display: String,
}

impl SelfUpdateCommand {
    fn new(command: String, args: Vec<String>) -> Self {
        let quote = |arg: &String| if arg.contains(char::is_whitespace) { format!("\"{arg}\"") } else { arg.clone() };
        let display = std::iter::once(&command).chain(&args).map(quote).collect::<Vec<_>>().join(" ");
        Self { command, args, display }
    }
}

/// The self-update command configured by the user: `PI_SELF_UPDATE_COMMAND` (`env_value`,
/// whitespace-separated argv, no quoting), else the global `selfUpdateCommand` setting.
pub fn configured_self_update_argv(env_value: Option<&str>, setting: Option<&[String]>) -> Option<Vec<String>> {
    let from_env: Vec<String> = env_value.unwrap_or_default().split_whitespace().map(String::from).collect();
    if !from_env.is_empty() {
        return Some(from_env);
    }
    setting.filter(|setting| !setting.is_empty()).map(<[String]>::to_vec)
}

/// [`configured_self_update_argv`] with `PI_SELF_UPDATE_COMMAND` from the environment.
pub fn get_configured_self_update_argv(setting: Option<&[String]>) -> Option<Vec<String>> {
    configured_self_update_argv(pi_ai::env::process_env_value(SELF_UPDATE_COMMAND_ENV).as_deref(), setting)
}

/// Replace `{packageName}`, `{version}`, and `{installSpec}` in `arg`; other braces stay.
fn fill_placeholders(arg: &str, values: &[(&str, &str)]) -> String {
    let mut filled = String::with_capacity(arg.len());
    let mut rest = arg;
    while let Some(start) = rest.find('{') {
        filled.push_str(&rest[..start]);
        let open = &rest[start + 1..];
        let placeholder =
            values.iter().find(|(name, _)| open.strip_prefix(name).is_some_and(|end| end.starts_with('}')));
        match placeholder {
            Some((name, value)) => {
                filled.push_str(value);
                rest = &open[name.len() + 1..];
            }
            None => {
                filled.push('{');
                rest = open;
            }
        }
    }
    filled.push_str(rest);
    filled
}

/// Fill the `{packageName}`, `{version}`, and `{installSpec}` placeholders of a configured
/// self-update command.
pub fn make_configured_self_update_command(argv: &[String], package_name: &str, version: &str) -> SelfUpdateCommand {
    let install_spec = format!("{package_name}@{version}");
    let values = [("packageName", package_name), ("version", version), ("installSpec", install_spec.as_str())];
    let mut filled = argv.iter().map(|arg| fill_placeholders(arg, &values));
    let command = filled.next().unwrap_or_default();
    SelfUpdateCommand::new(command, filled.collect())
}

#[cfg(unix)]
fn signal_name(status: std::process::ExitStatus) -> Option<String> {
    use std::os::unix::process::ExitStatusExt;
    let name = match status.signal()? {
        1 => "SIGHUP".to_string(),
        2 => "SIGINT".to_string(),
        9 => "SIGKILL".to_string(),
        15 => "SIGTERM".to_string(),
        other => format!("SIG{other}"),
    };
    Some(name)
}

#[cfg(not(unix))]
fn signal_name(_: std::process::ExitStatus) -> Option<String> {
    None
}

/// Print `Updating pi with <command>...` and run the command with the terminal attached.
pub async fn run_self_update_command(
    command: &SelfUpdateCommand,
    out: &mut (dyn Write + Send),
    cancel: &CancellationToken,
) -> Result<(), UpdateError> {
    let _ = writeln!(out, "Updating {APP_NAME} with {}...", command.display);
    let _ = out.flush();
    let mut child = tokio::process::Command::new(crate::packages::runner::resolve_program(&command.command));
    child.args(&command.args).child_process_env().kill_on_drop(true);
    child.stdin(Stdio::inherit()).stdout(Stdio::inherit()).stderr(Stdio::inherit());
    let status = tokio::select! {
        status = child.status() => status.map_err(|error| UpdateError::Io(error.to_string()))?,
        () = cancel.cancelled() => return Err(UpdateError::Cancelled),
    };
    if status.success() {
        return Ok(());
    }
    let display = &command.display;
    Err(UpdateError::Io(match (signal_name(status), status.code()) {
        (Some(signal), _) => format!("{display} terminated by signal {signal}"),
        (None, Some(code)) => format!("{display} exited with code {code}"),
        (None, None) => format!("{display} exited with code unknown"),
    }))
}

/// The version `program --version` prints, without the environment that would make a new pi
/// report something other than its own version.
async fn reported_version(program: &Path, path: Option<&OsString>) -> Option<String> {
    let mut command = tokio::process::Command::new(program);
    command.arg("--version").child_process_env().kill_on_drop(true);
    command.env_remove("PI_PACKAGE_DIR").env_remove("PI_REPORT_UPSTREAM_VERSION");
    if let Some(path) = path {
        command.env("PATH", path);
    }
    let output = command.stdin(Stdio::null()).stderr(Stdio::null()).output().await.ok()?;
    let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (output.status.success() && !version.is_empty()).then_some(version)
}

/// The version installed after a configured command: `executable` when the command replaced it
/// in place, else the `pi` that `path` (or the process `PATH`) resolves, the pi the user runs
/// next. Wrappers such as mise or Nix install each version into a new directory.
pub async fn installed_version(executable: &Path, path: Option<&OsString>, expected: &str) -> Option<String> {
    match reported_version(executable, path).await {
        Some(version) if version == expected => Some(version),
        _ => reported_version(Path::new(APP_NAME), path).await,
    }
}
