//! The `terminal/*` client methods: commands that the agent runs through pi, with their output
//! kept up to `outputByteLimit` bytes (the oldest bytes go first).

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::env::ChildProcessEnv as _;

const DEFAULT_LIMIT: usize = 1024 * 1024;
/// How long the exit status waits for output still in the pipes. A background process started by
/// the command can hold them open long after the command exits.
const OUTPUT_DRAIN: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Output {
    bytes: Vec<u8>,
    truncated: bool,
}

struct Terminal {
    output: Arc<Mutex<Output>>,
    released: bool,
    exit: watch::Receiver<Option<Value>>,
    kill: CancellationToken,
}

#[derive(Clone, Default)]
pub(crate) struct Terminals {
    open: Arc<Mutex<HashMap<String, Terminal>>>,
    pub(super) cancel: CancellationToken,
    shell: Option<String>,
}

fn append(output: &Mutex<Output>, chunk: &[u8], limit: usize) {
    let mut output = output.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    output.bytes.extend_from_slice(chunk);
    if output.bytes.len() > limit {
        let mut cut = output.bytes.len() - limit;
        while cut < output.bytes.len() && (output.bytes[cut] & 0xC0) == 0x80 {
            cut += 1;
        }
        output.bytes.drain(..cut);
        output.truncated = true;
    }
}

fn pump(reader: impl AsyncRead + Unpin + Send + 'static, output: Arc<Mutex<Output>>, limit: usize) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut reader = reader;
        let mut buffer = [0u8; 8192];
        while let Ok(read) = reader.read(&mut buffer).await {
            if read == 0 {
                break;
            }
            append(&output, &buffer[..read], limit);
        }
    })
}

fn exit_status(status: std::io::Result<std::process::ExitStatus>) -> Value {
    let status = status.ok();
    #[cfg(unix)]
    let signal = status.and_then(|status| std::os::unix::process::ExitStatusExt::signal(&status));
    #[cfg(not(unix))]
    let signal: Option<i32> = None;
    json!({"exitCode": status.and_then(|status| status.code()), "signal": signal.map(|signal| signal.to_string())})
}

/// Publishes the exit status once the command exits and its output is read, so `terminal/output`
/// after `terminal/wait_for_exit` has all of it.
async fn supervise(
    mut child: Child,
    pumps: Vec<JoinHandle<()>>,
    exit: watch::Sender<Option<Value>>,
    kill: CancellationToken,
) {
    let status = tokio::select! {
        status = child.wait() => status,
        () = kill.cancelled() => {
            super::process::kill_group(&child);
            let _ = child.start_kill();
            child.wait().await
        }
    };
    let deadline = tokio::time::Instant::now() + OUTPUT_DRAIN;
    for pump in pumps {
        let _ = tokio::time::timeout_at(deadline, pump).await;
    }
    let _ = exit.send(Some(exit_status(status)));
}

impl Terminals {
    pub(super) fn for_agent(provider: &str, capabilities: &Value) -> Self {
        let kiro = provider == "kiro-acp" || capabilities["_meta"]["kiro"].is_object();
        Self { shell: kiro.then(super::client::kiro_shell), ..Self::default() }
    }

    pub fn create(&self, params: &Value, context: &super::client::ClientContext) -> Result<Value, String> {
        let command = params["command"].as_str().ok_or("terminal/create needs a command")?;
        let directory = match params["cwd"].as_str() {
            Some(dir) => super::client::session_path(context, dir)?,
            None => context.cwd.clone(),
        };
        // Kiro sends a shell line in command. Explicit ACP argv must never be reinterpreted as shell text.
        let mut process = if let Some(shell) = &self.shell
            && (params["args"].is_null() || params["args"].as_array().is_some_and(Vec::is_empty))
        {
            let mut process = Command::new(shell);
            process.args(["-c", command]);
            process
        } else {
            let mut process = Command::new(command);
            process.args(params["args"].as_array().into_iter().flatten().filter_map(Value::as_str));
            process
        };
        process
            .child_process_env()
            .current_dir(directory)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for variable in params["env"].as_array().into_iter().flatten() {
            if let (Some(name), Some(value)) = (variable["name"].as_str(), variable["value"].as_str()) {
                process.env(name, value);
            }
        }
        if self.cancel.is_cancelled() {
            return Err(super::ABORTED.into());
        }
        #[cfg(unix)]
        process.process_group(0);
        process.kill_on_drop(true);
        let mut child = process.spawn().map_err(|error| format!("Cannot run {command}: {error}"))?;
        let limit = params["outputByteLimit"].as_u64().map_or(DEFAULT_LIMIT, |limit| limit as usize);
        let output: Arc<Mutex<Output>> = Arc::default();
        let mut pumps = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            pumps.push(pump(stdout, output.clone(), limit));
        }
        if let Some(stderr) = child.stderr.take() {
            pumps.push(pump(stderr, output.clone(), limit));
        }
        let (sender, exit) = watch::channel(None);
        let kill = self.cancel.child_token();
        tokio::spawn(supervise(child, pumps, sender, kill.clone()));
        let id = format!("term-{}", crate::auth::oauth::random_uuid());
        let terminal = Terminal { output, released: false, exit, kill };
        self.open.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(id.clone(), terminal);
        Ok(json!({"terminalId": id}))
    }

    fn with<T>(&self, id: &str, read: impl FnOnce(&Terminal) -> T) -> Result<T, String> {
        let open = self.open.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        open.get(id).filter(|terminal| !terminal.released).map(read).ok_or_else(|| format!("Unknown terminal {id}"))
    }

    /// The output so far as `(text, truncated)`, for a finished tool call too.
    pub fn text(&self, id: &str) -> Option<(String, bool)> {
        let open = self.open.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let output = open.get(id)?.output.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        Some((String::from_utf8_lossy(&output.bytes).into_owned(), output.truncated))
    }

    pub fn output(&self, params: &Value) -> Result<Value, String> {
        let id = params["terminalId"].as_str().unwrap_or_default();
        let exit = self.with(id, |terminal| terminal.exit.borrow().clone())?;
        let (text, truncated) = self.text(id).unwrap_or_default();
        let mut reply = json!({"output": text, "truncated": truncated});
        if let Some(exit) = exit {
            reply["exitStatus"] = exit;
        }
        Ok(reply)
    }

    pub async fn wait_for_exit(&self, params: &Value) -> Result<Value, String> {
        let id = params["terminalId"].as_str().unwrap_or_default();
        let mut exit = self.with(id, |terminal| terminal.exit.clone())?;
        let status = exit.wait_for(Option::is_some).await.map_err(|_| "The terminal closed".to_string())?;
        Ok(status.clone().unwrap_or(Value::Null))
    }

    pub fn kill(&self, params: &Value) -> Result<Value, String> {
        let id = params["terminalId"].as_str().unwrap_or_default();
        self.with(id, |terminal| terminal.kill.cancel())?;
        Ok(json!({}))
    }

    /// Stops the command; its output stays readable for the transcript.
    pub fn release(&self, params: &Value) -> Result<Value, String> {
        let id = params["terminalId"].as_str().unwrap_or_default();
        let mut open = self.open.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let terminal =
            open.get_mut(id).filter(|terminal| !terminal.released).ok_or_else(|| format!("Unknown terminal {id}"))?;
        terminal.released = true;
        terminal.kill.cancel();
        Ok(json!({}))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::providers::acp::client::ClientContext;

    async fn run(context: &ClientContext, params: Value) -> String {
        let terminals = &context.terminals;
        let id = terminals.create(&params, context).unwrap();
        let status = terminals.wait_for_exit(&id).await.unwrap();
        let output = terminals.output(&id).unwrap();
        terminals.release(&id).unwrap();
        assert_eq!(status["exitCode"], 0, "{output}");
        output["output"].as_str().unwrap().to_string()
    }

    fn context(provider: &str, cwd: PathBuf) -> ClientContext {
        ClientContext {
            provider: provider.into(),
            agent_name: "Test".into(),
            pi_session: "test".into(),
            cwd,
            roots: Vec::new(),
            terminals: Terminals::for_agent(provider, &Value::Null),
            read_only: false,
            checkpoints: Default::default(),
        }
    }

    #[tokio::test]
    async fn output_after_exit_includes_what_a_background_process_wrote() {
        let dir = tempfile::tempdir().unwrap();
        let context = context("other-acp", dir.path().to_path_buf());
        let late = json!({"command":"sh", "args":["-c", "(sleep 0.3; printf late) & printf early"]});
        assert_eq!(run(&context, late).await, "earlylate");
    }

    #[tokio::test]
    async fn exit_waits_a_bounded_time_for_a_background_process() {
        let dir = tempfile::tempdir().unwrap();
        let context = context("other-acp", dir.path().to_path_buf());
        let started = std::time::Instant::now();
        let held = json!({"command":"sh", "args":["-c", "sleep 6 & printf done"]});
        assert_eq!(run(&context, held).await, "done");
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    }

    #[tokio::test]
    async fn kiro_shell_lines_use_the_workspace_and_explicit_arguments_stay_literal() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().canonicalize().unwrap();
        std::fs::write(cwd.join("sample.txt"), "hello").unwrap();
        let mut context = context("kiro-acp", cwd.clone());
        for request in [json!({"command":"pwd && ls -la"}), json!({"command":"pwd; ls -la", "args":[], "cwd":cwd})] {
            let text = run(&context, request).await;
            assert!(text.contains(cwd.to_str().unwrap()) && text.contains("sample.txt"), "{text}");
        }
        let explicit = json!({"command":"printf", "args":["%s", "$(pwd) && ls"]});
        assert_eq!(run(&context, explicit).await, "$(pwd) && ls");
        let outside = json!({"command":"pwd && ls -la", "cwd":cwd.parent().unwrap()});
        assert!(context.terminals.create(&outside, &context).unwrap_err().contains("outside"));
        context.terminals = Terminals::for_agent("other-acp", &Value::Null);
        assert!(context.terminals.create(&json!({"command":"pwd && ls -la"}), &context).is_err());
    }
}
