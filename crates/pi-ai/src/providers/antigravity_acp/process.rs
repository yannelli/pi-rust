//! Finding and starting the Antigravity ACP server that the user installed.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;

use crate::env::ChildProcessEnv as _;
use crate::providers::acp::connection::Connection;

const BINARY_NAMES: [&str; 2] = ["agy_acp_server.par", "agy_acp_server.exe"];
const LOOPBACK: &str = "localhost,127.0.0.1,::1";
/// The server prints this line, then the Google sign-in URL, to stderr.
const SIGN_IN_PREFIX: &str = "Open the following link to authenticate the ACP server: ";
/// The server logs a failed model request with this warning and retries it without telling the client.
const STEP_ERROR_PREFIX: &str = "System step error (HTTP ";

pub(crate) const NOT_INSTALLED: &str = "The Antigravity ACP server is not installed. Run /login google-antigravity to install it, or set PI_ANTIGRAVITY_ACP_SERVER to the path of agy_acp_server.";

fn executable(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

fn expand_home(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(path),
    }
}

/// `PI_ANTIGRAVITY_ACP_SERVER`, `AGY_ACP_BIN`, the install locations of Google's setup, then `PATH`.
pub(crate) fn locate(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = ["PI_ANTIGRAVITY_ACP_SERVER", "AGY_ACP_BIN"]
        .iter()
        .filter_map(|name| env(name).filter(|value| !value.trim().is_empty()))
        .map(|value| expand_home(value.trim()))
        .collect();
    if let Some(home) = env("HOME") {
        let home = PathBuf::from(home);
        candidates.extend(BINARY_NAMES.iter().map(|name| home.join(".local/opt/agy-acp/current").join(name)));
        candidates.push(home.join(".local/bin").join(BINARY_NAMES[0]));
    }
    for directory in env("PATH").iter().flat_map(|path| std::env::split_paths(path).collect::<Vec<_>>()) {
        candidates.extend(BINARY_NAMES.iter().map(|name| directory.join(name)));
    }
    candidates.into_iter().find(|candidate| executable(candidate))
}

/// Google's Linux build without a `#!` line takes `--uid=`. It also logs warnings to stderr with
/// `--stderrthreshold=warning`, where pi reads the model errors that the server retries.
fn arguments(binary: &Path) -> Vec<String> {
    let script = std::fs::read(binary).map(|bytes| bytes.starts_with(b"#!")).unwrap_or(false);
    if cfg!(target_os = "linux") && !script {
        vec!["--uid=".into(), "--stderrthreshold=warning".into()]
    } else {
        Vec::new()
    }
}

/// A model request that failed inside the server, which retries it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StepError {
    /// 0 when the error had no HTTP status.
    pub http: u16,
    /// The API status, for example `RESOURCE_EXHAUSTED`.
    pub status: Option<String>,
}

impl std::fmt::Display for StepError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.http, &self.status) {
            (0, Some(status)) => write!(f, "{status}"),
            (0, None) => write!(f, "an unknown error"),
            (http, Some(status)) => write!(f, "HTTP {http} {status}"),
            (http, None) => write!(f, "HTTP {http}"),
        }
    }
}

/// The model error of a `System step error (HTTP <code>): <error>` warning line.
pub(crate) fn step_error(line: &str) -> Option<StepError> {
    let (code, detail) = line.split_once(STEP_ERROR_PREFIX)?.1.split_once(')')?;
    let status = detail.split_once("Status: ").and_then(|(_, rest)| {
        let status: String = rest.chars().take_while(|c| c.is_ascii_uppercase() || *c == '_').collect();
        (!status.is_empty()).then_some(status)
    });
    Some(StepError { http: code.trim().parse().ok()?, status })
}

/// A running server; dropping it stops the process.
pub(crate) struct Server {
    pub connection: Arc<Connection>,
    /// The Google sign-in URLs that the server prints to stderr.
    pub sign_in: mpsc::UnboundedReceiver<String>,
    /// The model errors that the server logs to stderr and retries.
    pub step_errors: mpsc::UnboundedReceiver<StepError>,
    child: Child,
}

impl Server {
    /// Stops the server and the processes it started, and waits for it to exit.
    pub(crate) async fn shutdown(&mut self) {
        crate::providers::acp::process::kill_group(&self.child);
        let _ = self.child.kill().await;
    }
}

/// A server dropped without `shutdown`, for example by a cancelled start, still takes its processes along.
impl Drop for Server {
    fn drop(&mut self) {
        crate::providers::acp::process::kill_group(&self.child);
    }
}

pub(crate) fn sign_in_url(line: &str) -> Option<String> {
    let url = line.split_once(SIGN_IN_PREFIX)?.1.split_whitespace().next()?;
    url.starts_with("https://").then(|| url.to_string())
}

pub(crate) fn spawn(binary: &Path, cwd: &Path) -> std::io::Result<Server> {
    let no_proxy = |name: &str| match std::env::var(name) {
        Ok(existing) if !existing.is_empty() => format!("{existing},{LOOPBACK}"),
        _ => LOOPBACK.to_string(),
    };
    let mut command = Command::new(binary);
    command
        .args(arguments(binary))
        .child_process_env()
        .current_dir(cwd)
        .env("NO_PROXY", no_proxy("NO_PROXY"))
        .env("no_proxy", no_proxy("no_proxy"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command.spawn()?;
    let stdin = child.stdin.take().ok_or_else(|| std::io::Error::other("no stdin"))?;
    let stdout = child.stdout.take().ok_or_else(|| std::io::Error::other("no stdout"))?;
    let stderr = child.stderr.take().ok_or_else(|| std::io::Error::other("no stderr"))?;
    let (urls, sign_in) = mpsc::unbounded_channel();
    let (errors, step_errors) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut reader = BufReader::new(stderr);
        let mut bytes = Vec::new();
        while reader.read_until(b'\n', &mut bytes).await.is_ok_and(|read| read > 0) {
            let line = String::from_utf8_lossy(&bytes).into_owned();
            bytes.clear();
            if let Some(url) = sign_in_url(&line) {
                let _ = urls.send(url);
            } else if let Some(error) = step_error(&line) {
                let _ = errors.send(error);
            }
        }
    });
    Ok(Server { connection: Connection::new(super::LABEL, stdout, stdin), sign_in, step_errors, child })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_override_wins_and_missing_files_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("agy_acp_server.par");
        std::fs::write(&binary, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = dir.path().to_string_lossy().to_string();
        let from_path = |name: &str| (name == "PATH").then(|| path.clone());
        assert_eq!(locate(&from_path), Some(binary.clone()));
        let override_missing = |name: &str| match name {
            "PI_ANTIGRAVITY_ACP_SERVER" => Some("/nonexistent/agy".to_string()),
            "PATH" => Some(path.clone()),
            _ => None,
        };
        assert_eq!(locate(&override_missing), Some(binary.clone()));
        assert!(arguments(&binary).is_empty());
        assert_eq!(locate(&|_: &str| None), None);
        let built = dir.path().join("agy_acp_server.exe");
        std::fs::write(&built, "\x7fELF").unwrap();
        let expected: Vec<String> = if cfg!(target_os = "linux") {
            vec!["--uid=".into(), "--stderrthreshold=warning".into()]
        } else {
            Vec::new()
        };
        assert_eq!(arguments(&built), expected);
    }

    #[test]
    fn reads_the_sign_in_url_from_the_stderr_line() {
        let line = format!("{SIGN_IN_PREFIX}https://accounts.google.com/o/oauth2/auth?client_id=x");
        assert_eq!(sign_in_url(&line).as_deref(), Some("https://accounts.google.com/o/oauth2/auth?client_id=x"));
        assert_eq!(sign_in_url("INFO Could not open a browser automatically"), None);
    }

    #[test]
    fn reads_the_model_error_from_a_step_error_warning() {
        let line = r#"W1231 04:46:12.943772 1068435 local_connection.py:526] System step error (HTTP 429): Encountered retryable error from model provider: Agent execution terminated due to error. ("Error 429, Message: Resource has been exhausted (e.g. check quota)., Status: RESOURCE_EXHAUSTED, Details: []")"#;
        let error = step_error(line).unwrap();
        assert_eq!(error, StepError { http: 429, status: Some("RESOURCE_EXHAUSTED".into()) });
        assert_eq!(error.to_string(), "HTTP 429 RESOURCE_EXHAUSTED");
        let bare = step_error("W local_connection.py:526] System step error (HTTP 503): overloaded").unwrap();
        assert_eq!(bare.to_string(), "HTTP 503");
        assert_eq!(step_error("System step error (HTTP 0): Agent stopped").unwrap().to_string(), "an unknown error");
        assert_eq!(step_error("I1231 harness stderr: received model response error: Error 429"), None);
    }

    /// A server script that starts a child and writes its pid. A separate process writes it, so no
    /// descriptor of this process can keep it open for writing while another test thread forks
    /// (which fails `exec` with ETXTBSY).
    #[cfg(unix)]
    fn fake_server(dir: &Path) -> std::path::PathBuf {
        let path = dir.join("agy_acp_server");
        let write =
            "printf '#!/bin/sh\\nsleep 300 &\\necho $! > grandchild.pid\\nwait\\n' > \"$1\" && chmod 755 \"$1\"";
        let status = std::process::Command::new("/bin/sh").args(["-c", write, "sh"]).arg(&path).status().unwrap();
        assert!(status.success());
        path
    }

    /// The server and a process it started have both ended, and the server is reaped, after `shutdown`.
    #[cfg(unix)]
    #[tokio::test]
    async fn shutdown_stops_the_server_and_its_process_group() {
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let binary = fake_server(dir.path());
        let mut server = spawn(&binary, dir.path()).unwrap();
        let leader = i32::try_from(server.child.id().unwrap()).unwrap();
        let pid_file = dir.path().join("grandchild.pid");
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let grandchild = loop {
            let pid = std::fs::read_to_string(&pid_file).ok().and_then(|text| text.trim().parse::<i32>().ok());
            if let Some(pid) = pid.filter(|pid| *pid > 0) {
                break pid;
            }
            assert!(tokio::time::Instant::now() < deadline, "the fake server did not start its child");
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        server.shutdown().await;
        let alive = |pid: i32| {
            rustix::process::Pid::from_raw(pid).is_some_and(|pid| rustix::process::test_kill_process(pid).is_ok())
        };
        assert!(!alive(leader), "the server is reaped when shutdown returns");
        while alive(grandchild) {
            assert!(tokio::time::Instant::now() < deadline, "the server's child outlived shutdown");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// A server dropped mid-start, as a timed-out open drops it, still stops the processes it started.
    #[cfg(unix)]
    #[tokio::test]
    async fn dropping_a_server_stops_its_process_group() {
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let binary = fake_server(dir.path());
        let server = spawn(&binary, dir.path()).unwrap();
        let pid_file = dir.path().join("grandchild.pid");
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let grandchild = loop {
            let pid = std::fs::read_to_string(&pid_file).ok().and_then(|text| text.trim().parse::<i32>().ok());
            if let Some(pid) = pid.filter(|pid| *pid > 0) {
                break pid;
            }
            assert!(tokio::time::Instant::now() < deadline, "the fake server did not start its child");
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        drop(server);
        let alive = |pid: i32| {
            rustix::process::Pid::from_raw(pid).is_some_and(|pid| rustix::process::test_kill_process(pid).is_ok())
        };
        while alive(grandchild) {
            assert!(tokio::time::Instant::now() < deadline, "the server's child outlived the dropped server");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}
