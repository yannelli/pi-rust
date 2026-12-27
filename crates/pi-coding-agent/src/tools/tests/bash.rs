use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pi_agent::AgentToolResult;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::{run, text};
use crate::tools::create_tool;

#[tokio::test]
async fn runs_in_cwd_and_combines_streams() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("marker.txt"), "").unwrap();
    let result = run("bash", dir.path(), json!({ "command": "ls; echo err >&2; sleep 0.05; echo out" })).await.unwrap();
    assert!(!result.is_error);
    assert_eq!(text(&result), "marker.txt\nerr\nout\n");
    assert!(result.details.is_none());
}

#[tokio::test]
async fn empty_output_placeholder() {
    let dir = tempfile::tempdir().unwrap();
    let result = run("bash", dir.path(), json!({ "command": "true" })).await.unwrap();
    assert_eq!(text(&result), "(no output)");
}

#[tokio::test]
async fn nonzero_exit_is_error_result_with_output() {
    let dir = tempfile::tempdir().unwrap();
    let result = run("bash", dir.path(), json!({ "command": "echo failing; exit 3" })).await.unwrap();
    assert!(result.is_error);
    assert_eq!(text(&result), "failing\n\n\nCommand exited with code 3");
}

#[tokio::test]
async fn timeout_kills_and_reports() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("started");
    // Git Bash on a loaded Windows runner can take seconds to start. `started` proves the echo
    // ran, so its output must be in the error; without it the shell was too slow, so try longer.
    for timeout in [0.5, 5.0, 30.0] {
        let _ = std::fs::remove_file(&marker);
        let args = json!({ "command": "echo before; : > started; sleep 60", "timeout": timeout });
        let started = Instant::now();
        let err = run("bash", dir.path(), args).await.unwrap_err().to_string();
        assert!(started.elapsed() < Duration::from_secs_f64(timeout + 5.0), "{:?}", started.elapsed());
        let status = format!("Command timed out after {timeout} seconds");
        if marker.exists() {
            assert_eq!(err, format!("before\n\n\n{status}"));
            break;
        }
        assert!(err.ends_with(&status), "{err}");
        assert!(timeout < 30.0, "bash did not run its first command within 30 seconds");
    }
    let err = run("bash", dir.path(), json!({ "command": "true", "timeout": -1 })).await.unwrap_err();
    assert!(err.to_string().starts_with("Invalid timeout"));
}

// Upstream #11613: background processes that keep writing after the shell exited keep the tool waiting
// until the timeout, which then also reports the shell's own exit. Unix only: on Windows the deadline
// cannot kill them once the shell pid is gone.
#[cfg(unix)]
#[tokio::test]
async fn timeout_after_the_shell_exited_reports_its_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    let command = "(while true; do echo tick; sleep 0.02; done) & sleep 0.2; echo boom >&2; exit 3";
    let err = run("bash", dir.path(), json!({ "command": command, "timeout": 1 })).await.unwrap_err().to_string();
    assert!(err.contains("boom"), "{err}");
    let status = regex::Regex::new(
        r"Command timed out after 1 seconds\. The shell exited with code 3 after 0\.\d seconds, but background processes it started kept writing output until the timeout\.$",
    )
    .unwrap();
    assert!(status.is_match(&err), "{err}");

    let args = json!({ "command": "echo started; sleep 30", "timeout": 0.3 });
    let err = run("bash", dir.path(), args).await.unwrap_err().to_string();
    assert!(regex::Regex::new(r"started\s+Command timed out after 0\.3 seconds$").unwrap().is_match(&err), "{err}");
}

fn process_observation(pid: &str) -> (bool, String) {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(error) => (error.kind() == std::io::ErrorKind::NotFound, error.to_string()),
        Ok(stat) => (process_has_exited(&stat) || sigkill_pending(pid), stat),
    }
}

fn process_has_exited(stat: &str) -> bool {
    matches!(stat.rsplit_once(") ").and_then(|(_, rest)| rest.split_whitespace().next()), Some("Z" | "X"))
}

#[test]
fn process_exit_observation_accepts_terminal_states_only() {
    for state in ["Z", "X"] {
        assert!(process_has_exited(&format!("16275 (sleep) {state} 1 16274")));
    }
    for state in ["R", "S", "D", "T", "t", "I", "P", "", "Zombie"] {
        assert!(!process_has_exited(&format!("16275 (sleep) {state} 1 16274")));
    }
    assert!(process_has_exited("16275 (name) with parens) X 1 16274"));
    assert!(!process_has_exited("malformed"));
}

/// Whether the kernel has queued SIGKILL for `pid`: the process never runs user code again.
fn sigkill_pending(pid: &str) -> bool {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let masks = status.lines().filter_map(|line| line.strip_prefix("SigPnd:").or_else(|| line.strip_prefix("ShdPnd:")));
    masks.filter_map(|mask| u64::from_str_radix(mask.trim(), 16).ok()).any(|mask| mask & (1 << 8) != 0)
}

#[tokio::test]
async fn cancellation_kills_process_group() {
    let dir = tempfile::tempdir().unwrap();
    let tool = create_tool("bash", dir.path()).unwrap();
    let cancel = CancellationToken::new();
    let (trigger, pid_file) = (cancel.clone(), dir.path().join("child.pid"));
    let cancelled_at = Arc::new(Mutex::new(None));
    let mark = cancelled_at.clone();
    tokio::spawn(async move {
        // Cancel once the background child exists, however slowly the shell starts.
        while !std::fs::read_to_string(&pid_file).is_ok_and(|pid| pid.ends_with('\n')) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        *mark.lock().unwrap() = Some(Instant::now());
        trigger.cancel();
    });
    let args = json!({ "command": "sleep 30 & echo $! > child.pid; wait" });
    let err = tool.execute("c", args, cancel, super::noop()).await.unwrap_err();
    let cancelled_at = cancelled_at.lock().unwrap().expect("cancelled");
    assert!(cancelled_at.elapsed() < Duration::from_secs(5));
    assert_eq!(err.to_string(), "Command aborted");

    let pid = std::fs::read_to_string(dir.path().join("child.pid")).unwrap();
    let pid = pid.trim().to_string();
    // SIGKILL is asynchronous: a loaded CI runner can take seconds to schedule the exit.
    let deadline = Instant::now() + Duration::from_secs(20);
    let (gone, stat) = loop {
        let observation = process_observation(&pid);
        if observation.0 || Instant::now() >= deadline {
            break observation;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert!(gone, "background child {pid} still running: {stat}");
}

#[tokio::test]
async fn truncates_tail_and_saves_full_output() {
    let dir = tempfile::tempdir().unwrap();
    let result = run("bash", dir.path(), json!({ "command": "seq 1 3000" })).await.unwrap();
    let out = text(&result);
    assert!(out.starts_with("1001\n"), "{}", &out[..20]);
    let details = result.details.unwrap();
    let path = details["fullOutputPath"].as_str().unwrap().to_string();
    assert!(out.ends_with(&format!("[Showing lines 1001-3000 of 3000. Full output: {path}]")), "{out}");
    assert_eq!(details["truncation"]["truncatedBy"], "lines");
    let full = std::fs::read_to_string(&path).unwrap();
    assert_eq!(full.lines().count(), 3000);
    assert!(full.starts_with("1\n2\n"));
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn byte_truncation_mentions_limit() {
    let dir = tempfile::tempdir().unwrap();
    let cmd = "for i in $(seq 1 1000); do printf '%0100d\\n' $i; done";
    let result = run("bash", dir.path(), json!({ "command": cmd })).await.unwrap();
    let out = text(&result);
    assert!(out.contains("of 1000 (50.0KB limit). Full output: "), "{}", &out[out.len() - 150..]);
    let path = result.details.unwrap()["fullOutputPath"].as_str().unwrap().to_string();
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 101 * 1000);
    let _ = std::fs::remove_file(path);
}

#[tokio::test]
async fn streams_partial_updates() {
    let dir = tempfile::tempdir().unwrap();
    let tool = create_tool("bash", dir.path()).unwrap();
    let updates: Arc<Mutex<Vec<AgentToolResult>>> = Arc::default();
    let sink = updates.clone();
    let on_update = Arc::new(move |r: AgentToolResult| sink.lock().unwrap().push(r));
    let args = json!({ "command": "echo first; sleep 0.3; echo second" });
    let result = tool.execute("c", args, CancellationToken::new(), on_update).await.unwrap();
    assert_eq!(text(&result), "first\nsecond\n");
    let updates = updates.lock().unwrap();
    assert!(updates[0].content.is_empty());
    assert!(updates.iter().any(|u| text(u) == "first\n"));
    assert_eq!(text(updates.last().unwrap()), "first\nsecond\n");
}

#[cfg(unix)]
#[tokio::test]
async fn custom_shell_path_and_command_prefix() {
    use pi_agent::AgentTool;

    use crate::tools::BashTool;
    let dir = tempfile::tempdir().unwrap();
    let call = |tool: BashTool, command: &str| {
        let args = json!({ "command": command });
        async move { tool.execute("call-1", args, CancellationToken::new(), super::noop()).await }
    };
    let tool = BashTool::new(dir.path().to_path_buf())
        .with_shell_path(Some("/bin/sh".into()))
        .with_command_prefix(Some("PREFIXED=yes".into()));
    let result = call(tool, "echo $PREFIXED").await.unwrap();
    assert_eq!(text(&result), "yes\n");

    let missing = BashTool::new(dir.path().to_path_buf()).with_shell_path(Some(dir.path().join("no-shell")));
    let error = call(missing, "true").await.unwrap_err().to_string();
    assert!(error.starts_with("Custom shell path not found: "), "{error}");
}
