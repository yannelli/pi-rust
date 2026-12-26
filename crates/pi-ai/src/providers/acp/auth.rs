//! Agent login: the `authMethods` of `initialize`, `authenticate` for agent methods, and the
//! command line of terminal methods, which the app runs in a terminal.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use super::host::AgentLaunch;
use super::session::{AUTH_REQUIRED, connect, rpc};

/// A login can wait for a browser sign-in.
const AUTHENTICATE_TIMEOUT: Duration = Duration::from_secs(600);
const CHECK_TIMEOUT: Duration = Duration::from_secs(120);

/// A program that the user runs in a terminal to log in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerminalLogin {
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AuthMethod {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    /// Set for `type: "terminal"` and `_meta["terminal-auth"]` methods.
    pub terminal: Option<TerminalLogin>,
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

fn env(value: &Value) -> BTreeMap<String, String> {
    let object = value.as_object().into_iter().flatten();
    object.filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_string()))).collect()
}

/// The auth methods of an `initialize` reply.
pub fn auth_methods_of(agent: &AgentLaunch, initialize: &Value) -> Vec<AuthMethod> {
    let methods = initialize["authMethods"].as_array().into_iter().flatten();
    methods
        .filter_map(|method| {
            let id = method["id"].as_str()?.to_string();
            let legacy = method.pointer("/_meta/terminal-auth").filter(|meta| meta.is_object());
            let terminal = match (method["type"].as_str(), legacy) {
                (Some("terminal"), _) => Some(TerminalLogin {
                    command: agent.command.clone(),
                    args: agent.args.iter().cloned().chain(strings(&method["args"])).collect(),
                    env: agent.env.clone().into_iter().chain(env(&method["env"])).collect(),
                }),
                (_, Some(meta)) => Some(TerminalLogin {
                    command: meta["command"].as_str().map_or_else(|| agent.command.clone(), str::to_string),
                    args: strings(&meta["args"]),
                    env: agent.env.clone().into_iter().chain(env(&meta["env"])).collect(),
                }),
                _ => None,
            };
            Some(AuthMethod {
                name: method["name"].as_str().map_or_else(|| id.clone(), str::to_string),
                description: method["description"].as_str().map(str::to_string),
                id,
                terminal,
            })
        })
        .collect()
}

pub(super) fn status_label(params: &Value) -> Option<String> {
    let label = match params["state"].as_str()? {
        "authenticated" => "Signed in",
        "unauthenticated" => "Signed out",
        "not_required" => "No login required",
        "unknown" => "Login status unknown",
        _ => return None,
    };
    let mut text = label.to_string();
    if params["state"] == "authenticated" {
        for account in params["accounts"].as_array().into_iter().flatten().filter(|a| a["active"] == true).take(5) {
            if let Some(name) = account["label"].as_str() {
                text.push_str(" · ");
                text.extend(name.chars().filter(|c| !c.is_control()).take(80));
            }
        }
    }
    Some(text)
}

pub async fn auth_status(agent: &AgentLaunch, cwd: &Path) -> Result<String, String> {
    let connected = connect(agent, cwd, false).await?;
    if !connected.initialize["agentCapabilities"]["auth"]["status"].is_object() {
        return Err(format!("{} does not report login status", agent.name));
    }
    let reply =
        connected.connection.request("auth/status", json!({}), CHECK_TIMEOUT).await.map_err(|e| rpc(&agent.name, e))?;
    status_label(&reply).ok_or_else(|| format!("{} sent an invalid login status", agent.name))
}

pub async fn logout(agent: &AgentLaunch, cwd: &Path) -> Result<(), String> {
    let connected = connect(agent, cwd, false).await?;
    if !connected.initialize["agentCapabilities"]["auth"]["logout"].is_object() {
        return Err(format!("{} does not support logout through ACP", agent.name));
    }
    connected.connection.request("logout", json!({}), CHECK_TIMEOUT).await.map_err(|e| rpc(&agent.name, e))?;
    Ok(())
}

#[test]
fn status_shows_only_active_account_labels() {
    let auth = json!({"state":"authenticated","accounts":[{"active":true,"label":"Example","email":"private"},{"label":"Other"}]});
    assert_eq!(status_label(&auth).as_deref(), Some("Signed in · Example"));
    assert_eq!(status_label(&json!({"state":"unauthenticated"})).as_deref(), Some("Signed out"));
}

/// Starts the agent and returns its auth methods.
pub async fn auth_methods(agent: &AgentLaunch, cwd: &Path) -> Result<Vec<AuthMethod>, String> {
    let connected = connect(agent, cwd, false).await?;
    Ok(auth_methods_of(agent, &connected.initialize))
}

/// Sends `authenticate` with `method` (`None` skips it, after a terminal login), then checks that
/// a session starts.
pub async fn authenticate(agent: &AgentLaunch, cwd: &Path, method: Option<&str>) -> Result<(), String> {
    let mut connected = connect(agent, cwd, true).await?;
    if let Some(method) = method {
        let params = json!({"methodId": method});
        login_request(&connected, agent, "authenticate", params, AUTHENTICATE_TIMEOUT)
            .await
            .map_err(|e| rpc(&agent.name, e))?;
    }
    let params = json!({"cwd": super::client::agent_path(cwd), "mcpServers": []});
    let reply = login_request(&connected, agent, "session/new", params, CHECK_TIMEOUT).await.map_err(|error| {
        match error.code {
            AUTH_REQUIRED => format!("The {} login did not complete", agent.name),
            _ => rpc(&agent.name, error),
        }
    })?;
    if connected.initialize["agentCapabilities"]["sessionCapabilities"]["close"].is_object()
        && let Some(id) = reply["sessionId"].as_str()
    {
        login_request(&connected, agent, "session/close", json!({"sessionId":id}), CHECK_TIMEOUT)
            .await
            .map_err(|e| rpc(&agent.name, e))?;
    }
    connected.process.shutdown().await;
    Ok(())
}

async fn login_request(
    connected: &super::session::Connected,
    agent: &AgentLaunch,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, super::connection::RpcError> {
    let conn = &connected.connection;
    let mut events = conn.incoming.lock().await;
    let request = conn.request(method, params, timeout);
    tokio::pin!(request);
    loop {
        tokio::select! {
            reply = &mut request => return reply,
            Some(event) = events.recv() => {
                let Some(id) = event.id else { continue };
                let dialog = super::client::dialog(&agent.name, &event.method, &event.params);
                tokio::select! {
                    reply = &mut request => return reply,
                    result = dialog => match result {
                        Ok(result) => conn.respond(id, result),
                        Err(message) => conn.respond_error(id, -32602, &message),
                    }
                }
            }
        }
    }
}
