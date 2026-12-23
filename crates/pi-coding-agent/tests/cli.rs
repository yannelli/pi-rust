//! End-to-end runs of the `pi` binary against a local OpenAI-compatible server.

use crate::cli_support;

use serde_json::{Value, json};

use cli_support::{events, mock_server, pi, pi_async, setup, sse, text_body, tool_call_body, write_settings};

#[tokio::test(flavor = "multi_thread")]
async fn print_mode_runs_tools_and_saves_the_session() {
    let root = tempfile::tempdir().unwrap();
    let (url, requests) = mock_server(vec![
        tool_call_body("call_1", "bash", r#"{"command":"echo from-bash > out.txt && cat out.txt"}"#),
        text_body("Done: from-bash"),
    ])
    .await;
    setup(root.path(), &url);
    let output = tokio::task::spawn_blocking({
        let root = root.path().to_path_buf();
        move || pi(&root, &["--model", "mock/mock-model", "-p", "Run the command"], None)
    })
    .await
    .unwrap();
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "Done: from-bash");
    assert_eq!(std::fs::read_to_string(root.path().join("work/out.txt")).unwrap().trim(), "from-bash");

    let requests = requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["model"], "mock-model");
    assert_eq!(requests[0]["stream"], true);
    let tool_names: Vec<&str> = requests[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(tool_names, ["read", "bash", "edit", "write"]);
    let tool_message =
        requests[1]["messages"].as_array().unwrap().iter().find(|message| message["role"] == "tool").unwrap();
    assert!(tool_message["content"].as_str().unwrap().contains("from-bash"));

    let sessions = root.path().join("agent/sessions");
    let dir = std::fs::read_dir(&sessions).unwrap().next().unwrap().unwrap().path();
    let file = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
    let lines: Vec<Value> =
        std::fs::read_to_string(&file).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(lines[0]["type"], "session");
    assert!(lines.iter().any(|line| line["type"] == "model_change" && line["modelId"] == "mock-model"));
    let messages: Vec<&Value> = lines.iter().filter(|line| line["type"] == "message").collect();
    assert_eq!(messages.len(), 5);
    assert_eq!(messages[0]["message"]["role"], "system", "the system prompt leads the transcript");
}

#[tokio::test(flavor = "multi_thread")]
async fn json_mode_streams_events_and_reads_stdin_and_files() {
    let root = tempfile::tempdir().unwrap();
    let (url, requests) = mock_server(vec![text_body("Hello")]).await;
    setup(root.path(), &url);
    std::fs::write(root.path().join("work/context.txt"), "file contents").unwrap();
    let output = tokio::task::spawn_blocking({
        let root = root.path().to_path_buf();
        move || {
            pi(
                &root,
                &["--model", "mock-model", "--mode", "json", "--no-session", "-nt", "@context.txt", "-p", "Summarize"],
                Some("piped text"),
            )
        }
    })
    .await
    .unwrap();
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));
    let events: Vec<Value> =
        String::from_utf8_lossy(&output.stdout).lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let kinds: Vec<&str> = events.iter().map(|event| event["type"].as_str().unwrap()).collect();
    assert_eq!(kinds[..2], ["session", "agent_start"], "the session header comes first");
    assert_eq!(events[0]["version"], 3);
    assert_eq!(kinds[kinds.len() - 2..], ["agent_end", "agent_settled"]);
    assert!(kinds.contains(&"message_update"));
    let request = &requests.lock().unwrap()[0];
    assert!(request.get("tools").is_none());
    let user = request["messages"].as_array().unwrap().iter().find(|message| message["role"] == "user").unwrap();
    let text = user["content"].to_string();
    assert!(
        text.contains("context.txt")
            && text.contains("file contents")
            && text.contains("piped text")
            && text.contains("Summarize")
    );
    assert!(!root.path().join("agent/sessions").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn reports_provider_errors_with_a_failing_exit_code() {
    let root = tempfile::tempdir().unwrap();
    let (url, _) = mock_server(vec![r#"ERROR{"error":{"message":"upstream exploded"}}"#.to_string()]).await;
    setup(root.path(), &url);
    write_settings(root.path(), json!({"retry": {"enabled": false}}));
    let output = tokio::task::spawn_blocking({
        let root = root.path().to_path_buf();
        move || pi(&root, &["--model", "mock/mock-model", "--no-session", "-p", "hi"], None)
    })
    .await
    .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("500") && stderr.contains("upstream exploded"), "{stderr}");
}

// Upstream #10799: a response cut off at the output token limit still prints, but fails the run.
#[tokio::test(flavor = "multi_thread")]
async fn truncated_responses_print_their_text_warn_and_fail() {
    let root = tempfile::tempdir().unwrap();
    let body = sse(&[
        json!({"choices": [{"index": 0, "delta": {"content": "partial answer"}}]}),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "length"}]}),
        json!({"choices": [], "usage": {"prompt_tokens": 30, "completion_tokens": 4000, "total_tokens": 4030}}),
    ]);
    let (url, _) = mock_server(vec![body]).await;
    setup(root.path(), &url);
    let output = tokio::task::spawn_blocking({
        let root = root.path().to_path_buf();
        move || pi(&root, &["--model", "mock/mock-model", "--no-session", "-p", "hi"], None)
    })
    .await
    .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "partial answer\n");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Response was truncated: the model reached its output token limit."), "{stderr}");
}

#[test]
fn rejects_unknown_flags_and_lists_models() {
    let root = tempfile::tempdir().unwrap();
    setup(root.path(), "http://127.0.0.1:9/v1");
    let output = pi(root.path(), &["--bogus"], None);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&output.stderr).trim(), "Error: Unknown option: --bogus");
    let output = pi(root.path(), &["--list-models", "mock"], None);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines[0].starts_with("provider  model") && lines[0].contains("max-out"), "{stdout}");
    assert!(lines[1].starts_with("mock      mock-model  100K"), "{stdout}");
}

#[test]
fn agent_dir_flag_overrides_the_variable_in_any_position() {
    let root = tempfile::tempdir().unwrap();
    setup(root.path(), "http://127.0.0.1:9/v1");
    let other = root.path().join("other-agent");
    std::fs::create_dir_all(&other).unwrap();
    let run = |args: &[&str]| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_pi"));
        cli_support::isolate(&mut command, root.path());
        let output = command
            .env("PI_CODING_AGENT_DIR", &other)
            .args(args)
            .current_dir(root.path().join("work"))
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        (output.status.code(), String::from_utf8_lossy(&output.stdout).into_owned(), output.stderr)
    };
    let (_, stdout, _) = run(&["--list-models", "mock"]);
    assert!(!stdout.contains("mock-model"), "the variable's directory has no models.json: {stdout}");
    for args in [
        &["--agent-dir", "../agent", "--list-models", "mock"][..],
        &["--list-models", "mock", "--agent-dir", "../agent"],
    ] {
        let (code, stdout, stderr) = run(args);
        assert_eq!(code, Some(0), "{}", String::from_utf8_lossy(&stderr));
        assert!(stdout.contains("mock-model"), "{args:?}: {stdout}");
    }
    let (code, _, stderr) = run(&["--list-models", "--agent-dir"]);
    assert_eq!(code, Some(1));
    assert_eq!(String::from_utf8_lossy(&stderr).trim(), "Error: --agent-dir requires a directory");
}

#[test]
fn metadata_commands_run_migrations_and_keep_stdout_free_outside_plain_mode() {
    let root = tempfile::tempdir().unwrap();
    setup(root.path(), "http://127.0.0.1:9/v1");
    std::fs::create_dir_all(root.path().join("agent/commands")).unwrap();
    let output = pi(root.path(), &["--help"], None);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Migrated Global commands/ → prompts/"), "{stdout}");
    assert!(stdout.contains(" - AI coding assistant"), "{stdout}");
    assert!(root.path().join("agent/prompts").is_dir());

    let output = pi(root.path(), &["-p", "--help"], None);
    assert!(output.stdout.is_empty(), "{}", String::from_utf8_lossy(&output.stdout));
    assert!(String::from_utf8_lossy(&output.stderr).contains(" - AI coding assistant"));

    let output = pi(root.path(), &["--mode", "json", "--list-models", "mock"], None);
    assert!(output.stdout.is_empty(), "{}", String::from_utf8_lossy(&output.stdout));
    assert!(String::from_utf8_lossy(&output.stderr).contains("mock-model"));
}

#[tokio::test(flavor = "multi_thread")]
async fn retries_transient_errors_and_streams_delta_events() {
    let root = tempfile::tempdir().unwrap();
    let error = r#"ERROR{"error":{"message":"overloaded"}}"#.to_string();
    let (url, requests) = mock_server(vec![error, text_body("Recovered")]).await;
    setup(root.path(), &url);
    write_settings(root.path(), json!({"retry": {"baseDelayMs": 1, "maxRetries": 2}}));
    let output = pi_async(root.path(), &["--model", "mock-model", "--mode", "json", "--no-session", "-nt", "hi"]).await;
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));
    let events = events(&output);
    let kinds: Vec<&str> = events.iter().map(|event| event["type"].as_str().unwrap()).collect();
    let retry_start = kinds.iter().position(|kind| *kind == "auto_retry_start").unwrap();
    assert_eq!(events[retry_start]["attempt"], 1);
    assert_eq!(events[retry_start]["maxAttempts"], 2);
    assert_eq!(events[retry_start]["delayMs"], 1);
    let ends: Vec<&Value> = events.iter().filter(|event| event["type"] == "agent_end").collect();
    assert_eq!((ends[0]["willRetry"].as_bool(), ends[1]["willRetry"].as_bool()), (Some(true), Some(false)));
    let retry_end = events.iter().find(|event| event["type"] == "auto_retry_end").unwrap();
    assert_eq!((retry_end["success"].as_bool(), retry_end["attempt"].as_u64()), (Some(true), Some(1)));
    for update in events.iter().filter(|event| event["type"] == "message_update") {
        assert!(update.get("message").is_none() && update["assistantMessageEvent"].get("partial").is_none());
        assert!(update["usage"].is_object());
    }
    let requests = requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    let roles: Vec<&str> =
        requests[1]["messages"].as_array().unwrap().iter().map(|message| message["role"].as_str().unwrap()).collect();
    assert!(!roles.contains(&"assistant"), "the failed response is not sent again: {roles:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn redirected_stdout_runs_print_mode_with_prompt_flags_and_markers() {
    let root = tempfile::tempdir().unwrap();
    let (url, requests) = mock_server(vec![
        tool_call_body("call_1", "bash", r#"{"command":"echo $PI_CODING_AGENT $AI_AGENT"}"#),
        text_body("All done"),
    ])
    .await;
    setup(root.path(), &url);
    write_settings(root.path(), json!({"defaultTools": ["+grep"], "shellCommandPrefix": "export EXTRA=1"}));
    std::fs::write(root.path().join("work/system.txt"), "System from file.").unwrap();
    let args = [
        "--model",
        "mock/mock-model",
        "--no-session",
        "--system-prompt",
        "system.txt",
        "--append-system-prompt",
        "First addition.",
        "--append-system-prompt",
        "Second addition.",
        "-xt",
        "edit",
        "Go",
    ];
    let output = pi_async(root.path(), &args).await;
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "All done\n");
    let requests = requests.lock().unwrap().clone();
    let first = requests[0]["messages"].to_string();
    assert!(first.contains("System from file.") && first.contains("First addition.\\n\\nSecond addition."), "{first}");
    let tools: Vec<&str> = requests[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(tools, ["read", "bash", "write", "grep"]);
    assert!(requests[1]["messages"].to_string().contains("true pi"));
}

#[tokio::test(flavor = "multi_thread")]
async fn print_mode_selects_a_model_an_extension_provider_lists_only_offline() {
    let root = tempfile::tempdir().unwrap();
    let (url, requests) = mock_server(vec![text_body("From the cache")]).await;
    setup(root.path(), &url);
    let source = r#"export default function (pi) {
	pi.registerProvider("cached", {
		baseUrl: "BASE_URL",
		api: "openai-completions",
		apiKey: "secret-key",
		async refreshModels(context) {
			if (context.allowNetwork) throw new Error("print mode asked for the network");
			return [{ id: "cached-model", name: "Cached", reasoning: false, input: ["text"],
				cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 }, contextWindow: 100000, maxTokens: 4000 }];
		},
	});
}
"#;
    std::fs::write(root.path().join("cached.ts"), source.replace("BASE_URL", &url)).unwrap();
    let extension = root.path().join("cached.ts").display().to_string();
    let args = ["-e", &extension, "--model", "cached/cached-model", "--no-session", "-p", "Hi"];
    let output = pi_async(root.path(), &args).await;
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "From the cache");
    let requests = requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["model"], "cached-model");
}

// Upstream issue 11238: print mode disposed the session before the command's turn ran.
#[tokio::test(flavor = "multi_thread")]
async fn print_mode_runs_the_turn_an_extension_command_sends() {
    let root = tempfile::tempdir().unwrap();
    let (url, requests) = mock_server(vec![text_body("hi")]).await;
    setup(root.path(), &url);
    let source = r#"export default function (pi) {
	pi.registerCommand("sayhi", { handler: async () => { await pi.sendUserMessage("Reply with one word: hi"); } });
	pi.on("turn_end", () => {});
}
"#;
    std::fs::write(root.path().join("sayhi.ts"), source).unwrap();
    let extension = root.path().join("sayhi.ts").display().to_string();
    let args = ["-e", &extension, "--model", "mock/mock-model", "--no-session", "-p", "/sayhi"];
    let output = pi_async(root.path(), &args).await;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert!(!stderr.contains("Extension error"), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hi");
    let requests = requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    assert!(requests[0]["messages"].to_string().contains("Reply with one word: hi"));
}

// Upstream `setupCli` silences process warnings, so loading `node:sqlite` prints nothing (#395).
#[tokio::test(flavor = "multi_thread")]
async fn print_mode_keeps_extension_process_warnings_off_stderr() {
    let root = tempfile::tempdir().unwrap();
    let (url, _requests) = mock_server(vec![text_body("hi")]).await;
    setup(root.path(), &url);
    let source = r#"import { DatabaseSync } from "node:sqlite";
export default function (pi) {
	new DatabaseSync(":memory:").exec("create table t(x)");
	process.emitWarning("from the extension", "DeprecationWarning");
}
"#;
    std::fs::write(root.path().join("sqlite.ts"), source).unwrap();
    let extension = root.path().join("sqlite.ts").display().to_string();
    let args = ["-e", &extension, "--model", "mock/mock-model", "--no-session", "-p", "Hi"];
    let output = pi_async(root.path(), &args).await;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert!(!stderr.contains("Warning"), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hi");
}

#[tokio::test(flavor = "multi_thread")]
async fn print_mode_runs_the_turn_an_agent_settled_follow_up_triggers() {
    let root = tempfile::tempdir().unwrap();
    let (url, requests) = mock_server(vec![text_body("first"), text_body("second")]).await;
    setup(root.path(), &url);
    let source = r#"export default function (pi) {
	let sent = false;
	pi.on("agent_settled", async () => {
		if (sent) return;
		sent = true;
		await pi.sendMessage({ customType: "nudge", content: "Continue", display: false }, { deliverAs: "followUp", triggerTurn: true });
	});
}
"#;
    std::fs::write(root.path().join("nudge.ts"), source).unwrap();
    let extension = root.path().join("nudge.ts").display().to_string();
    let args = ["-e", &extension, "--model", "mock/mock-model", "--no-session", "-p", "Hi"];
    let output = pi_async(root.path(), &args).await;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr: {stderr}");
    assert_eq!(requests.lock().unwrap().len(), 2, "stderr: {stderr}");
}

#[tokio::test(flavor = "multi_thread")]
async fn startup_errors_exit_with_status_one() {
    let root = tempfile::tempdir().unwrap();
    setup(root.path(), "http://127.0.0.1:9/v1");
    let output = pi_async(root.path(), &["--provider", "mock", "hi"]).await;
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--provider requires --model (for example: --provider mock --model <pattern>)"),
        "{stderr}"
    );
    let output = pi_async(root.path(), &["--model", "nothing-like-this", "hi"]).await;
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Model \"nothing-like-this\" not found"));
    let output = pi_async(root.path(), &["--mode", "xml"]).await;
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn auth_commands_print_and_check_credentials() {
    let root = tempfile::tempdir().unwrap();
    setup(root.path(), "http://127.0.0.1:9/v1");
    let output = pi(root.path(), &["auth", "print-api-key", "--provider", "mock"], None);
    assert_eq!((output.status.code(), String::from_utf8_lossy(&output.stdout).as_ref()), (Some(0), "secret-key\n"));
    let output = pi(root.path(), &["auth", "check", "--model", "mock-model", "--json"], None);
    assert_eq!(output.status.code(), Some(0));
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result, json!({"status": "ready", "provider": "mock", "authType": "api_key"}));
    let output = pi(root.path(), &["auth", "check"], None);
    assert_eq!(output.status.code(), Some(2));
    let output = pi(root.path(), &["auth", "print-api-key", "--json"], None);
    assert_eq!(output.status.code(), Some(1));
}

/// Upstream `print-mode.ts` signal handlers: SIGTERM kills the running bash command's process
/// group, disposes the runtime, and exits 143. Startup migrations ran before the prompt.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn print_mode_exits_143_on_sigterm_and_kills_detached_children() {
    let root = tempfile::tempdir().unwrap();
    let command = r#"{"command":"echo $$ > pid.txt; sleep 60"}"#;
    let (url, _) = mock_server(vec![tool_call_body("call_1", "bash", command), text_body("unused")]).await;
    setup(root.path(), &url);
    std::fs::write(root.path().join("agent/oauth.json"), r#"{"legacy": {"access": "a"}}"#).unwrap();
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_pi"));
    cli_support::isolate(command.as_std_mut(), root.path());
    let mut child = command
        .args(["--model", "mock/mock-model", "-p", "Run it"])
        .current_dir(root.path().join("work"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let pid_file = root.path().join("work/pid.txt");
    let shell_pid = tokio::time::timeout(std::time::Duration::from_secs(20), async {
        loop {
            if let Some(pid) = std::fs::read_to_string(&pid_file).ok().filter(|text| text.ends_with('\n')) {
                return pid.trim().to_string();
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the bash command started");
    let auth: Value =
        serde_json::from_str(&std::fs::read_to_string(root.path().join("agent/auth.json")).unwrap()).unwrap();
    assert_eq!(auth["legacy"], json!({"type": "oauth", "access": "a"}));

    let pid = child.id().unwrap().to_string();
    assert!(tokio::process::Command::new("kill").args(["-TERM", &pid]).status().await.unwrap().success());
    let status = tokio::time::timeout(std::time::Duration::from_secs(20), child.wait()).await.unwrap().unwrap();
    assert_eq!(status.code(), Some(143));
    let mut alive = true;
    for _ in 0..40 {
        alive = std::process::Command::new("kill").args(["-0", &shell_pid]).status().unwrap().success();
        if !alive {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!alive, "the bash command survived");
}

const ISOLATION_PROBE: &str = "PI_TEST_ISOLATION_PROBE";
const FAKE_OPENAI_KEY: &str = "sk-test-fake-key-for-isolation";

/// `pi auth check --json` for `provider`: through [`cli_support::isolate`], or with only the
/// home and agent directories set, so inherited variables still reach `pi`.
fn auth_check(root: &std::path::Path, provider: &str, isolated: bool) -> Value {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_pi"));
    if isolated {
        cli_support::isolate(&mut command, root);
    } else {
        command.env("HOME", root).env("PI_CODING_AGENT_DIR", root.join("agent")).env("PI_OFFLINE", "1");
    }
    let output = command
        .args(["auth", "check", "--provider", provider, "--json"])
        .current_dir(root.join("work"))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)))
}

/// Runs in a copy of this test binary whose own environment holds fake provider credentials.
#[test]
fn isolation_probe() {
    if std::env::var_os(ISOLATION_PROBE).is_none() {
        return;
    }
    assert_eq!(std::env::var("OPENAI_API_KEY").as_deref(), Ok(FAKE_OPENAI_KEY));
    let root = tempfile::tempdir().unwrap();
    setup(root.path(), "http://127.0.0.1:9/v1");
    for provider in ["openai", "amazon-bedrock"] {
        let inherited = auth_check(root.path(), provider, false);
        assert_eq!(inherited["status"], "ready", "the probe sees inherited {provider} credentials: {inherited}");
        let isolated = auth_check(root.path(), provider, true);
        assert_eq!(isolated["status"], "not_ready", "isolated pi sees {provider} credentials: {isolated}");
    }
}

#[test]
fn spawned_pi_does_not_inherit_provider_credentials() {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "cli::isolation_probe", "--nocapture", "--test-threads=1"])
        .env(ISOLATION_PROBE, "1")
        .env("OPENAI_API_KEY", FAKE_OPENAI_KEY)
        .env("AWS_ACCESS_KEY_ID", "AKIATESTFAKE")
        .env("AWS_SECRET_ACCESS_KEY", "fake-secret")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}{}", String::from_utf8_lossy(&output.stderr));
    assert!(stdout.contains("test cli::isolation_probe ... ok"), "the probe ran: {stdout}");
}

/// A hosted persistent run is a background response that a closed connection does not stop, so
/// Ctrl+C aborts the run, cancels the response on the server, and exits 130.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn print_mode_ctrl_c_cancels_a_background_persistent_response() {
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let paths: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = paths.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 65536];
                let read = socket.read(&mut buffer).await.unwrap_or_default();
                let head = String::from_utf8_lossy(&buffer[..read]).into_owned();
                let path = head.split_whitespace().nth(1).unwrap_or_default().to_string();
                seen.lock().unwrap().push(path.clone());
                if path.ends_with("/cancel") {
                    let body = r#"{"status":"cancelled"}"#;
                    let reply =
                        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                    let _ = socket.write_all(reply.as_bytes()).await;
                    return;
                }
                let created = r#"{"type":"response.created","sequence_number":0,"response":{"id":"resp_bg","status":"queued","background":true}}"#;
                let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
                let _ =
                    socket.write_all(format!("{head}event: response.created\ndata: {created}\n\n").as_bytes()).await;
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            });
        }
    });
    let root = tempfile::tempdir().unwrap();
    setup(root.path(), &url);
    let models = json!({"providers": {"hosted": {"baseUrl": url, "api": "openai-responses", "apiKey": "sk-test",
        "models": [{"id": "gpt-6.3-astra", "reasoning": true, "contextWindow": 100000, "maxTokens": 4000,
            "thinkingLevelMap": {"persistent": "persistent"}}]}}});
    std::fs::write(root.path().join("agent/models.json"), models.to_string()).unwrap();
    cli_support::assert_models_file_loads(&root.path().join("agent/models.json"));
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_pi"));
    cli_support::isolate(command.as_std_mut(), root.path());
    let mut child = command
        .args(["--model", "hosted/gpt-6.3-astra", "--thinking", "persistent", "--no-session", "-p", "Work on it"])
        .current_dir(root.path().join("work"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        while !paths.lock().unwrap().iter().any(|path| path == "/responses") {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the persistent request started");
    // The stream is open once `response.created` arrived; give the client a moment to read it.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let pid = child.id().unwrap().to_string();
    assert!(tokio::process::Command::new("kill").args(["-INT", &pid]).status().await.unwrap().success());
    let status = tokio::time::timeout(std::time::Duration::from_secs(30), child.wait()).await.unwrap().unwrap();
    assert_eq!(status.code(), Some(130));
    let paths = paths.lock().unwrap().clone();
    assert_eq!(paths, ["/responses", "/responses/resp_bg/cancel"]);
}
