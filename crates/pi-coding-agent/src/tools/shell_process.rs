//! Local process execution for the shell tools: shell resolution, streaming, and killing the
//! process tree. Port of upstream `utils/shell.ts` and `createLocalShellOperations`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail};
use async_trait::async_trait;
use pi_durable::env::local::{SessionChild, SessionCommand};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

pub use crate::platform::shell::SHELL_COMMAND_ENV_VAR;

const MAX_TIMEOUT_MS: f64 = 2_147_483_647.0;
/// How long to keep reading after the shell exits while descendants still hold the pipes.
const POST_EXIT_IDLE: Duration = Duration::from_millis(250);
/// Arguments the PowerShell tool runs commands with.
pub const POWERSHELL_ARGS: [&str; 5] = crate::platform::shell::POWERSHELL_ARGS;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Receives raw output chunks, stdout and stderr interleaved.
pub type ShellDataCallback = Arc<dyn Fn(&[u8]) + Send + Sync>;

/// How the command reaches the shell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommandTransport {
    /// As the last argument.
    #[default]
    Argv,
    /// On standard input, for shells such as the legacy WSL `bash.exe`.
    Stdin,
    /// In the environment variable [`SHELL_COMMAND_ENV_VAR`], for bash on Windows.
    Env,
}

/// A shell program and the arguments that come before the command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellConfig {
    pub shell: PathBuf,
    pub args: Vec<String>,
    pub transport: CommandTransport,
}

/// Options of one [`ShellOperations::exec`] call.
pub struct ShellExecOptions {
    pub on_data: ShellDataCallback,
    pub cancel: CancellationToken,
    /// Timeout in seconds, as the model gave it.
    pub timeout: Option<f64>,
    /// The full environment of the command; `None` inherits this process's.
    pub env: Option<BTreeMap<String, String>>,
}

/// Why a command did not run to completion.
#[derive(Debug)]
pub enum ShellExecError {
    Aborted,
    /// Timed out after the given seconds.
    TimedOut(f64),
    /// Timed out after `timeout` seconds, but the shell itself had exited before the deadline: background
    /// processes it started kept writing to the inherited stdout/stderr pipes (upstream `ShellTimeoutError`).
    TimedOutAfterShellExit {
        timeout: f64,
        exit_code: i32,
        after_seconds: f64,
    },
    Failed(anyhow::Error),
}

impl From<anyhow::Error> for ShellExecError {
    fn from(error: anyhow::Error) -> Self {
        Self::Failed(error)
    }
}

impl ShellConfig {
    /// Hand `command` to `process`, whose other environment is already set.
    pub(crate) fn pass_command(&self, process: &mut SessionCommand, command: &str) {
        process.args(&self.args);
        match self.transport {
            CommandTransport::Argv => process.arg(command),
            CommandTransport::Stdin => process.piped_stdin(true),
            CommandTransport::Env => process.env(SHELL_COMMAND_ENV_VAR, command),
        };
    }
}

/// Runs shell commands for the shell tools. Implement it to run commands elsewhere, for
/// example over SSH (upstream `BashOperations`).
#[async_trait]
pub trait ShellOperations: Send + Sync {
    /// Run `command` in `cwd` and return its exit code. Report signal terminations as
    /// 128 + signal; `None` counts as a failed command.
    async fn exec(&self, command: &str, cwd: &Path, options: ShellExecOptions) -> Result<Option<i32>, ShellExecError>;
}

type ShellResolver = Arc<dyn Fn() -> anyhow::Result<ShellConfig> + Send + Sync>;

/// Runs commands as local processes, each in its own session and process group.
#[derive(Clone)]
pub struct LocalShellOperations {
    shell_name: String,
    resolve: ShellResolver,
}

impl LocalShellOperations {
    /// `shell_name` appears in errors; `resolve` picks the shell before each command.
    pub fn new(
        shell_name: impl Into<String>,
        resolve: impl Fn() -> anyhow::Result<ShellConfig> + Send + Sync + 'static,
    ) -> Self {
        Self { shell_name: shell_name.into(), resolve: Arc::new(resolve) }
    }

    /// Bash, or the `shellPath` setting when given (upstream `createLocalBashOperations`).
    pub fn bash(shell_path: Option<PathBuf>) -> Self {
        Self::new("bash", cache_shell_config(move || bash_shell_config(shell_path.as_deref())))
    }
}

/// On Windows, keep the shell `resolve` found while its file exists and look it up again only once
/// it is gone; elsewhere call `resolve` every time (upstream `cacheShellConfig`). A Windows bash lookup
/// may run `git var GIT_SHELL_PATH` (~150 ms). A failed lookup is not kept.
pub(crate) fn cache_shell_config(
    resolve: impl Fn() -> anyhow::Result<ShellConfig> + Send + Sync + 'static,
) -> Box<dyn Fn() -> anyhow::Result<ShellConfig> + Send + Sync> {
    use crate::platform::shell::{ShellLookup, ShellPlatform, SystemShellLookup};
    let exists = |path: &Path| SystemShellLookup.exists(&path.to_string_lossy());
    cache_shell_config_on(ShellPlatform::current(), exists, resolve)
}

fn cache_shell_config_on(
    platform: crate::platform::shell::ShellPlatform,
    exists: impl Fn(&Path) -> bool + Send + Sync + 'static,
    resolve: impl Fn() -> anyhow::Result<ShellConfig> + Send + Sync + 'static,
) -> Box<dyn Fn() -> anyhow::Result<ShellConfig> + Send + Sync> {
    if platform != crate::platform::shell::ShellPlatform::Windows {
        return Box::new(resolve);
    }
    let cached: std::sync::Mutex<Option<ShellConfig>> = std::sync::Mutex::default();
    Box::new(move || {
        let mut cached = cached.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(config) = cached.as_ref().filter(|config| exists(&config.shell)) {
            return Ok(config.clone());
        }
        let config = resolve()?;
        *cached = Some(config.clone());
        Ok(config)
    })
}

pub(crate) fn resolve_timeout(timeout: Option<f64>) -> anyhow::Result<Option<Duration>> {
    let Some(secs) = timeout else { return Ok(None) };
    if !secs.is_finite() || secs <= 0.0 {
        bail!("Invalid timeout: must be a finite number of seconds");
    }
    if secs * 1000.0 > MAX_TIMEOUT_MS {
        bail!("Invalid timeout: maximum is {} seconds", MAX_TIMEOUT_MS / 1000.0);
    }
    Ok(Some(Duration::from_secs_f64(secs)))
}

impl From<crate::platform::shell::ShellConfig> for ShellConfig {
    fn from(config: crate::platform::shell::ShellConfig) -> Self {
        let transport = match config.command_transport {
            crate::platform::shell::CommandTransport::Argv => CommandTransport::Argv,
            crate::platform::shell::CommandTransport::Stdin => CommandTransport::Stdin,
            crate::platform::shell::CommandTransport::Env => CommandTransport::Env,
        };
        Self { shell: PathBuf::from(config.shell), args: config.args, transport }
    }
}

#[cfg(all(test, unix))]
pub(crate) fn find_executable_on_path(executable: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).map(|dir| dir.join(executable)).find(|candidate| candidate.is_file())
}

/// Bash for the bash tool and `!` commands ([`crate::platform::shell::resolve_shell_config`]):
/// `custom` when given, then Git Bash and `bash.exe` on PATH on Windows, or `/bin/bash`, `bash`
/// on PATH, and `sh` elsewhere.
pub fn bash_shell_config(custom: Option<&Path>) -> anyhow::Result<ShellConfig> {
    crate::platform::shell::shell_config(custom).map(ShellConfig::from).map_err(anyhow::Error::msg)
}

/// PowerShell on Windows, preferring PowerShell 7 (`pwsh.exe`).
pub fn powershell_shell_config() -> anyhow::Result<ShellConfig> {
    crate::platform::shell::powershell_config().map(ShellConfig::from).map_err(anyhow::Error::msg)
}

/// This process's environment with the child-process overlay (upstream `getShellEnv`).
pub fn shell_env() -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect();
    env.extend(pi_ai::env::child_process_env());
    env
}

fn spawn_reader(mut stream: impl AsyncRead + Unpin + Send + 'static, tx: mpsc::UnboundedSender<Vec<u8>>) {
    tokio::spawn(async move {
        let mut buf = vec![0u8; 8192];
        while let Ok(n) = stream.read(&mut buf).await {
            if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
}

/// Kill the child and its descendants: its process group on Unix, `taskkill /T` on Windows.
pub(crate) async fn kill_tree(child: &mut SessionChild) {
    if let Some(pid) = child.id() {
        kill_tree_pid(pid).await;
    }
    let _ = child.start_kill();
}

#[cfg(windows)]
async fn kill_tree_pid(pid: u32) {
    let mut command = kill_tree_command(pid);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let _ = command.status().await;
}

/// Signals the group directly, so a busy machine does not delay the kill behind a new process.
#[cfg(not(windows))]
async fn kill_tree_pid(pid: u32) {
    crate::signals::kill_process_tree(pid);
}

#[cfg(windows)]
fn kill_tree_command(pid: u32) -> tokio::process::Command {
    let taskkill = crate::platform::shell::taskkill_exe(std::env::var_os("SystemRoot"));
    let mut command = tokio::process::Command::new(taskkill);
    command.args(["/F", "/T", "/PID", &pid.to_string()]).creation_flags(CREATE_NO_WINDOW);
    command
}

fn exit_code(status: std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return 128 + signal;
    }
    status.code().unwrap_or(1)
}

enum Outcome {
    Exited(i32),
    Aborted,
    TimedOut,
}

#[async_trait]
impl ShellOperations for LocalShellOperations {
    async fn exec(&self, command: &str, cwd: &Path, options: ShellExecOptions) -> Result<Option<i32>, ShellExecError> {
        let timeout = resolve_timeout(options.timeout)?;
        if options.cancel.is_cancelled() {
            return Err(ShellExecError::Aborted);
        }
        let config = (self.resolve)()?;
        if !cwd.exists() {
            let message = format!(
                "Working directory does not exist: {}\nCannot execute {} commands.",
                cwd.display(),
                self.shell_name
            );
            return Err(anyhow!(message).into());
        }

        let mut process = SessionCommand::new(&config.shell);
        match options.env {
            Some(env) => process.env_clear().envs(env),
            None => process.envs(shell_env()),
        };
        config.pass_command(&mut process, command);
        process.current_dir(cwd).kill_on_drop(true).no_window();
        let mut child = process.spawn().map_err(|e| anyhow!("Failed to start {}: {e}", self.shell_name))?;
        let _tracked = crate::signals::DetachedChildGuard::new(child.id());
        if let Some(mut stdin) = child.stdin.take() {
            let script = command.as_bytes().to_vec();
            tokio::spawn(async move {
                let _ = stdin.write_all(&script).await;
                let _ = stdin.shutdown().await;
            });
        }

        let (tx, mut rx) = mpsc::unbounded_channel();
        if let Some(stdout) = child.stdout.take() {
            spawn_reader(stdout, tx.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_reader(stderr, tx);
        }

        let started = Instant::now();
        let mut shell_exited_after = None;
        let deadline = timeout.map(|t| started + t);
        let far_future = Instant::now() + Duration::from_secs(86_400 * 365);
        let (mut status, mut streams_done, mut idle_deadline) = (None, false, far_future);
        let outcome = loop {
            if let (Some(code), true) = (status, streams_done) {
                break Outcome::Exited(code);
            }
            tokio::select! {
                _ = options.cancel.cancelled() => break Outcome::Aborted,
                _ = tokio::time::sleep_until(deadline.unwrap_or(far_future)) => break Outcome::TimedOut,
                chunk = rx.recv(), if !streams_done => match chunk {
                    Some(data) => {
                        (options.on_data)(&data);
                        if status.is_some() {
                            idle_deadline = Instant::now() + POST_EXIT_IDLE;
                        }
                    }
                    None => streams_done = true,
                },
                result = child.wait(), if status.is_none() => {
                    status = Some(exit_code(result.map_err(anyhow::Error::from)?));
                    shell_exited_after = Some(started.elapsed());
                    idle_deadline = Instant::now() + POST_EXIT_IDLE;
                }
                _ = tokio::time::sleep_until(idle_deadline), if status.is_some() => streams_done = true,
            }
        };

        if let Outcome::Exited(code) = outcome {
            return Ok(Some(code));
        }
        kill_tree(&mut child).await;
        let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
        // A descendant the kill missed may never stop printing.
        let drained = Instant::now() + POST_EXIT_IDLE;
        while let Ok(Some(data)) =
            tokio::time::timeout_at(drained.min(Instant::now() + Duration::from_millis(50)), rx.recv()).await
        {
            (options.on_data)(&data);
        }
        let timeout = options.timeout.unwrap_or_default();
        Err(match (outcome, status, shell_exited_after) {
            (Outcome::Aborted, ..) => ShellExecError::Aborted,
            // Still waiting at the deadline only because background processes kept writing (upstream #11613).
            (_, Some(exit_code), Some(after)) => ShellExecError::TimedOutAfterShellExit {
                timeout,
                exit_code,
                after_seconds: (after.as_secs_f64() * 10.0).round() / 10.0,
            },
            _ => ShellExecError::TimedOut(timeout),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_platform_shell_configs() {
        use crate::platform::shell::{CommandTransport as Transport, ShellConfig as Platform};
        let wsl = Platform { shell: "bash.exe".into(), args: vec!["-s".into()], command_transport: Transport::Stdin };
        let config = ShellConfig::from(wsl);
        assert_eq!((config.shell, config.transport), (PathBuf::from("bash.exe"), CommandTransport::Stdin));
    }

    #[test]
    fn windows_keeps_the_shell_found_while_its_file_exists() {
        use crate::platform::shell::ShellPlatform;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let lookups = Arc::new(AtomicUsize::new(0));
        let (present, fail) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicBool::new(false)));
        let cached = |platform| {
            let (lookups, present, fail) = (lookups.clone(), present.clone(), fail.clone());
            cache_shell_config_on(
                platform,
                move |_: &Path| present.load(Ordering::SeqCst),
                move || {
                    lookups.fetch_add(1, Ordering::SeqCst);
                    if fail.load(Ordering::SeqCst) {
                        bail!("No bash shell found");
                    }
                    let shell = PathBuf::from(r"D:\Git\bin\bash.exe");
                    Ok(ShellConfig { shell, args: vec!["-c".into()], transport: CommandTransport::Argv })
                },
            )
        };
        let windows = cached(ShellPlatform::Windows);
        for _ in 0..3 {
            windows().unwrap();
        }
        assert_eq!(lookups.load(Ordering::SeqCst), 1);
        present.store(false, Ordering::SeqCst);
        windows().unwrap();
        assert_eq!(lookups.load(Ordering::SeqCst), 2);
        fail.store(true, Ordering::SeqCst);
        assert!(windows().is_err());
        assert!(windows().is_err());
        assert_eq!(lookups.load(Ordering::SeqCst), 4, "a failed lookup is not kept");

        lookups.store(0, Ordering::SeqCst);
        fail.store(false, Ordering::SeqCst);
        present.store(true, Ordering::SeqCst);
        let unix = cached(ShellPlatform::Unix);
        for _ in 0..3 {
            unix().unwrap();
        }
        assert_eq!(lookups.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn resolves_custom_and_default_shells() {
        assert!(bash_shell_config(Some(Path::new("/no/such/shell"))).unwrap_err().to_string().contains("not found"));
        #[cfg(unix)]
        assert_eq!(bash_shell_config(None).unwrap().args, ["-c"]);
        #[cfg(not(windows))]
        assert_eq!(
            powershell_shell_config().unwrap_err().to_string(),
            "The powershell tool is only available on Windows."
        );
    }

    async fn output_of(
        operations: LocalShellOperations,
        command: &str,
        timeout: Option<f64>,
    ) -> (Result<Option<i32>, ShellExecError>, String) {
        let dir = tempfile::tempdir().unwrap();
        let output: Arc<std::sync::Mutex<Vec<u8>>> = Arc::default();
        let sink = output.clone();
        let on_data: ShellDataCallback = Arc::new(move |data| sink.lock().unwrap().extend_from_slice(data));
        let options = ShellExecOptions { on_data, cancel: CancellationToken::new(), timeout, env: None };
        let result = operations.exec(command, dir.path(), options).await;
        let output = String::from_utf8(output.lock().unwrap().clone()).unwrap();
        (result, output)
    }

    /// Upstream #12340: Git Bash cut long commands and ran only the first line of others. Runs bash as this
    /// system starts it and as Windows does.
    #[tokio::test]
    async fn bash_runs_the_whole_command() {
        use crate::platform::shell::{ShellPlatform, SystemShellLookup, resolve_shell_config};
        let bash = bash_shell_config(None).unwrap().shell.to_string_lossy().into_owned();
        let windows = move || {
            let config = resolve_shell_config(Some(&bash), ShellPlatform::Windows, &SystemShellLookup);
            Ok(ShellConfig::from(config.map_err(anyhow::Error::msg)?))
        };
        assert_eq!(windows().unwrap().transport, CommandTransport::Env);
        for operations in [LocalShellOperations::bash(None), LocalShellOperations::new("bash", windows.clone())] {
            let command = format!(
                "echo START # {}\ntrue\necho \"${{PI_BASH_COMMAND-unset}}\"; env | grep -c PI_BASH_COMMAND; exit 3",
                "a ".repeat(10_000)
            );
            let (result, output) = output_of(operations.clone(), &command, None).await;
            assert_eq!((result.unwrap(), output.as_str()), (Some(3), "START\nunset\n0\n"));
            assert_eq!(output_of(operations, "true\nfalse", None).await.0.unwrap(), Some(1));
        }
        let dashed = output_of(LocalShellOperations::new("bash", windows), "-no-such-command", None).await;
        assert_eq!(dashed.0.unwrap(), Some(127), "eval must not read it as an option");
    }

    /// The kill does not reach a process in a session of its own, as with Git Bash children on Windows.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_timeout_ends_while_an_escaped_process_keeps_printing() {
        let command = "setsid sh -c 'while :; do echo x; sleep 0.01; done' & sleep 30";
        let run = output_of(LocalShellOperations::bash(None), command, Some(0.3));
        let (result, output) =
            tokio::time::timeout(Duration::from_secs(10), run).await.expect("timed out command ends");
        assert!(matches!(result, Err(ShellExecError::TimedOut(_))), "{result:?}");
        assert!(output.starts_with("x\n"), "{output}");
    }

    /// A command outside pi's session cannot open pi's terminal and take its foreground group.
    #[cfg(unix)]
    #[tokio::test]
    async fn runs_commands_in_their_own_session() {
        use rustix::process::{Pid, getsid};
        let dir = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();
        let session: Arc<std::sync::Mutex<Option<(Pid, Pid)>>> = Arc::default();
        let (stop, seen) = (cancel.clone(), session.clone());
        let on_data: ShellDataCallback = Arc::new(move |data| {
            let pid = String::from_utf8_lossy(data).trim().parse().ok().and_then(Pid::from_raw).unwrap();
            *seen.lock().unwrap() = Some((pid, getsid(Some(pid)).unwrap()));
            stop.cancel();
        });
        let options = ShellExecOptions { on_data, cancel, timeout: None, env: None };
        let result = LocalShellOperations::bash(None).exec("echo $$; sleep 30", dir.path(), options).await;
        assert!(matches!(result, Err(ShellExecError::Aborted)), "{result:?}");
        let (pid, sid) = session.lock().unwrap().unwrap();
        assert_eq!(sid, pid);
    }
}
