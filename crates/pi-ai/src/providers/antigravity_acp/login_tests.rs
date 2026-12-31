//! Login and logout against an in-process agent: pi signs the server out before each login and on
//! logout, and the next turn of a session opened with the previous account starts a new session.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio_util::sync::CancellationToken;

use super::login::{account, login, logout};
use super::runtime::set_test_agent;
use super::tests::SERIAL;
use super::{API, close_session, open_session};
use crate::auth::{AuthError, AuthEvent, AuthInteraction, AuthPrompt, AuthResult};
use crate::providers::acp::connection::Connection;
use crate::providers::mock_server::test_model;
use crate::types::{Context, Message, ThinkingLevel};

/// Methods the agent received, in order.
static LOG: LazyLock<Mutex<Vec<String>>> = LazyLock::new(Mutex::default);
static SESSIONS: AtomicUsize = AtomicUsize::new(0);

/// Answers every request; `initialize` offers ACP `logout` when `logout` is set.
async fn agent(stream: tokio::io::DuplexStream, logout: bool) {
    let (read, mut write) = tokio::io::split(stream);
    let mut lines = BufReader::new(read).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let message: Value = serde_json::from_str(&line).unwrap();
        let (Some(method), id) = (message["method"].as_str(), message["id"].clone()) else { continue };
        LOG.lock().unwrap().push(method.to_string());
        let result = match method {
            "initialize" => {
                let auth = if logout { json!({"logout": {}}) } else { json!({}) };
                json!({"protocolVersion": 1, "agentCapabilities": {"auth": auth},
                    "authMethods": [{"id": "oauth-personal", "name": "Log in with Google"}]})
            }
            "session/new" => json!({"sessionId": format!("s{}", SESSIONS.fetch_add(1, Ordering::SeqCst))}),
            _ => json!({}),
        };
        let reply = json!({"jsonrpc": "2.0", "id": id, "result": result});
        write.write_all(format!("{reply}\n").as_bytes()).await.unwrap();
    }
}

fn install_agent(logout: bool) {
    LOG.lock().unwrap().clear();
    set_test_agent(Some(Arc::new(move || {
        let (client, agent_side) = tokio::io::duplex(1 << 16);
        tokio::spawn(agent(agent_side, logout));
        let (read, write) = tokio::io::split(client);
        Connection::new(super::LABEL, read, write)
    })));
}

fn log() -> Vec<String> {
    LOG.lock().unwrap().clone()
}

/// The test agent prints no sign-in URL, so nothing is asked.
struct NoQuestions;

#[async_trait]
impl AuthInteraction for NoQuestions {
    async fn prompt(&self, _prompt: AuthPrompt, _cancel: CancellationToken) -> AuthResult<String> {
        Err(AuthError::other("unexpected prompt"))
    }

    fn notify(&self, _event: AuthEvent) {}
}

#[tokio::test]
async fn login_signs_the_server_out_before_it_authenticates() {
    let _serial = SERIAL.lock().await;
    install_agent(true);
    let before = account();
    login(&NoQuestions, &CancellationToken::new()).await.unwrap();
    assert_eq!(log(), ["initialize", "logout", "authenticate", "session/new"]);
    assert!(account() > before, "sessions of the previous account restart");

    install_agent(false);
    login(&NoQuestions, &CancellationToken::new()).await.unwrap();
    assert_eq!(log(), ["initialize", "authenticate", "session/new"], "a server without logout only authenticates");
    set_test_agent(None);
}

#[tokio::test]
async fn logout_signs_the_server_out() {
    let _serial = SERIAL.lock().await;
    install_agent(true);
    let before = account();
    logout().await.unwrap();
    assert_eq!(log(), ["initialize", "logout"]);
    assert!(account() > before);

    install_agent(false);
    let before = account();
    logout().await.unwrap();
    assert_eq!(log(), ["initialize"], "a server without logout keeps its credential");
    assert_eq!(account(), before);
    set_test_agent(None);
}

#[tokio::test]
async fn a_session_of_the_previous_account_restarts_before_its_next_turn() {
    let _serial = SERIAL.lock().await;
    install_agent(true);
    let model = test_model(API, "google-antigravity", "acp://antigravity");
    let context = Context { messages: vec![Message::user("hi")], ..Context::default() };
    let first = open_session("account", &context, &model, ThinkingLevel::Off).await.unwrap();
    let again = open_session("account", &context, &model, ThinkingLevel::Off).await.unwrap();
    assert_eq!(first.acp_session, again.acp_session, "the same account reuses the session");
    logout().await.unwrap();
    let after = open_session("account", &context, &model, ThinkingLevel::Off).await.unwrap();
    assert_ne!(first.acp_session, after.acp_session);
    close_session("account").await;
    set_test_agent(None);
}

/// A server without a stored login starts a Google sign-in for its first request and waits for it.
#[cfg(unix)]
#[tokio::test]
async fn a_sign_in_that_the_server_starts_fails_the_session_at_once() {
    use std::time::{Duration, Instant};

    use super::runtime::{NEEDS_LOGIN, new_session};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agy_acp_server");
    let lines = [
        "#!/bin/sh",
        "read line",
        "echo 'Open the following link to authenticate the ACP server: https://accounts.google.com/o/oauth2/auth?x=1' >&2",
        "sleep 300",
    ];
    let write = "printf '%s\\n' \"$@\" > \"$0\" && chmod 755 \"$0\"";
    let status = std::process::Command::new("/bin/sh").args(["-c", write]).arg(&path).args(lines).status().unwrap();
    assert!(status.success());
    let mut server = super::process::spawn(&path, dir.path()).unwrap();
    let connection = server.connection.clone();
    let started = Instant::now();
    let result = new_session(&connection, Some(&mut server), json!({"cwd": "/", "mcpServers": []})).await;
    assert_eq!(result.unwrap_err(), NEEDS_LOGIN);
    assert!(started.elapsed() < Duration::from_secs(20), "{:?}", started.elapsed());
    server.shutdown().await;
}
