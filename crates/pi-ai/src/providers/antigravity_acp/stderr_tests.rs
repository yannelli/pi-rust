//! What the server reports only on stderr ends a turn that would otherwise wait forever: model
//! errors that the server retries without limit, and a Google sign-in that only `/login` can finish.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::runtime::{NEEDS_LOGIN, set_test_agent, set_test_binary};
use super::tests::SERIAL;
use super::{API, AntigravityAcp};
use crate::providers::mock_server::{collect, test_model};
use crate::registry::{ApiProvider, StreamOptions};
use crate::types::{AssistantMessage, ContentBlock, Context, Message, StopReason};

const STEP_ERROR: &str = "W1231 local_connection.py:526] System step error (HTTP 429): Agent execution terminated due to error. (\"Error 429, Message: Resource has been exhausted (e.g. check quota)., Status: RESOURCE_EXHAUSTED, Details: []\")";
const SIGN_IN: &str =
    "Open the following link to authenticate the ACP server: https://accounts.google.com/o/oauth2/auth?x=1";
const NOTE: &str = "[Antigravity model error HTTP 429 RESOURCE_EXHAUSTED; the agent retries]";

/// Shell code that writes `line` to stderr `times` times.
fn to_stderr(line: &str, times: usize) -> String {
    format!("echo '{}' >&2; ", line.replace('\'', "'\\''")).repeat(times)
}

/// Shell code that answers the prompt with "ok" after `delay` seconds.
fn answer(delay: &str) -> String {
    let chunk = r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ok"}}}}"#;
    format!(
        r#"sleep {delay}; echo '{chunk}'; echo "{{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{{\"stopReason\":\"end_turn\"}}}}""#
    )
}

/// A server that answers every request and runs `on_prompt` for `session/prompt`, which replies only
/// if `on_prompt` does. A separate process writes the script (see `process::tests`).
fn fake_server(dir: &Path, on_prompt: &str) -> PathBuf {
    let path = dir.join("agy_acp_server");
    let lines = [
        "#!/bin/sh".to_string(),
        "while IFS= read -r line; do".to_string(),
        r#"  id=$(printf '%s' "$line" | sed -n 's/^{"jsonrpc":"2.0","id":\([0-9]*\),.*/\1/p')"#.to_string(),
        r#"  case "$line" in"#.to_string(),
        r#"    *'"method":"initialize"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"protocolVersion\":1}}";;"#
            .to_string(),
        r#"    *'"method":"session/new"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"sessionId\":\"s1\"}}";;"#
            .to_string(),
        format!(r#"    *'"method":"session/prompt"'*) {on_prompt};;"#),
        r#"    *) if [ -n "$id" ]; then echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{}}"; fi;;"#.to_string(),
        "  esac".to_string(),
        "done".to_string(),
    ];
    let write = "printf '%s\\n' \"$@\" > \"$0\" && chmod 755 \"$0\"";
    let status = std::process::Command::new("/bin/sh").args(["-c", write]).arg(&path).args(lines).status().unwrap();
    assert!(status.success());
    path
}

async fn turn(on_prompt: &str, session: &str) -> (AssistantMessage, Duration) {
    let dir = tempfile::tempdir().unwrap();
    set_test_agent(None);
    set_test_binary(Some(fake_server(dir.path(), on_prompt)));
    let model = test_model(API, "google-antigravity", "acp://antigravity");
    let context = Context { messages: vec![Message::user("hi")], ..Context::default() };
    let options = StreamOptions {
        api_key: Some("antigravity-acp".into()),
        session_id: Some(session.into()),
        ..StreamOptions::default()
    };
    let started = Instant::now();
    let (_, message) = collect(AntigravityAcp.stream(&model, &context, options)).await;
    set_test_binary(None);
    super::close_session(session).await;
    (message, started.elapsed())
}

fn notes(message: &AssistantMessage) -> usize {
    let thinking = message.content.iter().filter_map(|block| match block {
        ContentBlock::Thinking { thinking, .. } => Some(thinking.as_str()),
        _ => None,
    });
    thinking.collect::<String>().matches(NOTE).count()
}

#[tokio::test]
async fn model_errors_that_the_server_retries_end_the_turn() {
    let _serial = SERIAL.lock().await;
    let (message, elapsed) = turn(&to_stderr(STEP_ERROR, 4), "step-errors").await;
    assert_eq!(message.stop_reason, StopReason::Error);
    assert!(!crate::retry::is_retryable_assistant_error(&message), "the server already backed off");
    let error = message.error_message.clone().unwrap();
    assert!(error.starts_with("Antigravity model quota exceeded: "), "{error}");
    assert!(error.contains("failed 4 times with HTTP 429 RESOURCE_EXHAUSTED"), "{error}");
    assert_eq!(notes(&message), 3);
    assert!(elapsed < Duration::from_secs(20), "{elapsed:?}");
}

#[tokio::test]
async fn a_turn_that_recovers_from_model_errors_shows_them_and_finishes() {
    let _serial = SERIAL.lock().await;
    let on_prompt = format!("{}{}", to_stderr(STEP_ERROR, 2), answer("0.5"));
    let (message, _) = turn(&on_prompt, "recovers").await;
    assert_eq!((message.stop_reason, message.error_message.as_deref()), (StopReason::Stop, None));
    assert_eq!(notes(&message), 2);
    let text: String = message.content.iter().filter_map(ContentBlock::as_text).collect();
    assert_eq!(text, "ok");
}

#[tokio::test]
async fn a_sign_in_during_a_turn_ends_it_with_the_login_hint() {
    let _serial = SERIAL.lock().await;
    let (message, elapsed) = turn(&to_stderr(SIGN_IN, 1), "sign-in").await;
    assert_eq!((message.stop_reason, message.error_message.as_deref()), (StopReason::Error, Some(NEEDS_LOGIN)));
    assert!(elapsed < Duration::from_secs(20), "{elapsed:?}");
}
