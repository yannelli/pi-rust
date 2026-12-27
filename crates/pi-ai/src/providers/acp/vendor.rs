//! Agent-specific status snapshots. A tool inventory is not a permission grant.
use super::host::host;
use super::session::{Runtime, SESSION_TIMEOUT, rpc, slot};
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct Status {
    servers: Vec<(String, String, bool)>,
    tools: Vec<String>,
    sandbox: Option<String>,
    auth: Option<String>,
}

fn clean(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).take(240).collect()
}

impl Runtime {
    pub fn extension(&self, method: &str) -> bool {
        self.initialize
            .pointer("/agentCapabilities/_meta/kiro/extensionMethods")
            .and_then(Value::as_array)
            .is_some_and(|methods| methods.iter().any(|m| m == method))
    }
    pub fn vendor_event(&mut self, method: &str, params: &Value) {
        match method {
            "auth/status_update" | "_auth/status_update" => self.status.auth = super::auth::status_label(params),
            "_kiro/error/rate_limit" => self.notice("Kiro reached its rate limit."),
            "_kiro/sandbox/status" => self.status.sandbox = params["status"].as_str().map(clean),
            "_kiro/tools/didChange" => {
                self.status.tools = params["tools"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v["name"].as_str().or_else(|| v["id"].as_str()).or_else(|| v.as_str()).map(clean))
                    .collect();
            }
            "_kiro/mcp/status" => {
                let mut servers = Vec::new();
                for server in params["servers"].as_array().into_iter().flatten() {
                    let Some(name) = server["name"].as_str().or_else(|| server["serverName"].as_str()) else {
                        continue;
                    };
                    let status = server["status"].as_str().unwrap_or("unknown");
                    let auth = server["failedAuthorization"] == true;
                    let row = (clean(name), clean(status), auth);
                    if (status == "failed" || auth) && !self.status.servers.contains(&row) {
                        self.notice(&format!(
                            "MCP server {}: {}. See /acp status.",
                            row.0,
                            if auth { "sign-in required" } else { "failed" }
                        ));
                    }
                    servers.push(row);
                }
                self.status.servers = servers;
            }
            "elicitation/complete" => self.notice("Agent sign-in completed."),
            _ => {}
        }
    }
    pub fn session_update(&mut self, update: &Value) {
        let Some(host) = host() else { return };
        let pi = &self.client.pi_session;
        if let Some(title) = update["title"].as_str().filter(|t| !t.is_empty()) {
            host.title(pi, &clean(title));
        }
        let kiro = &update["_meta"]["kiro"];
        if let Some(used) = kiro["contextUsage"]["usagePercentage"]
            .as_f64()
            .or_else(|| kiro["usagePercentage"].as_f64())
            .filter(|v| (0.0..=100.0).contains(v))
        {
            host.context_percent(pi, used);
        }
        if kiro["kind"] == "turn_completion" {
            let credits: f64 = kiro["promptTurnSummaries"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v["credits"].as_f64().or_else(|| v["creditUsage"].as_f64()))
                .sum();
            if credits > 0.0 {
                self.notice(&format!("Kiro: {credits:.3} credits"));
            }
        }
    }
}

pub fn supports_command(provider: &str, pi_session: &str, action: &str) -> bool {
    command_available(provider, pi_session, action).unwrap_or(false)
}

/// Only a connected idle agent can report whether an action is supported.
pub fn command_available(provider: &str, pi_session: &str, action: &str) -> Result<bool, &'static str> {
    let shared = slot(provider, pi_session);
    let guard = shared.try_lock().map_err(|_| "Wait until the agent turn ends.")?;
    let rt = guard.as_ref().filter(|rt| rt.connection.closed_reason().is_none()).ok_or("No ACP session is open.")?;
    Ok(match action {
        "rename" => rt.supports("title") || rt.extension("_kiro/session/rename"),
        "compact" => rt.extension("_kiro/session/compact"),
        "context" => rt.extension("_kiro/session/context"),
        "login-mcp" => rt.extension("_kiro/mcp/resetServer"),
        "status" => true,
        _ => false,
    })
}

pub async fn command(provider: &str, pi_session: &str, action: &str, arg: &str) -> Result<String, String> {
    let shared = slot(provider, pi_session);
    let mut session = shared.try_lock().map_err(|_| "Wait for the current turn to finish")?;
    let rt = session.as_mut().ok_or("No ACP session is open")?;
    let mut params = json!({"sessionId":rt.session_id});
    let method = match action {
        "status" => {
            let mut lines = vec![rt.agent.name.clone()];
            if let Some(auth) = &rt.status.auth {
                lines.push(auth.clone());
            }
            if let Some(sandbox) = &rt.status.sandbox {
                lines.push(format!("Sandbox: {sandbox}"));
            }
            for (name, state, auth) in &rt.status.servers {
                let login = if *auth && rt.extension("_kiro/mcp/resetServer") {
                    format!(" · /acp login-mcp {name}")
                } else {
                    String::new()
                };
                lines.push(format!("{name}: {state}{login}"));
            }
            if !rt.status.tools.is_empty() {
                lines.push(format!("Tools: {}", rt.status.tools.join(", ")));
            }
            return Ok(lines.join("\n"));
        }
        "login-mcp" if rt.status.servers.iter().any(|(name, _, auth)| *auth && name == arg) => {
            params["serverName"] = json!(arg);
            params["startOAuth"] = json!(true);
            "_kiro/mcp/resetServer"
        }
        "context" => "_kiro/session/context",
        "compact" => {
            if !arg.is_empty() {
                params["instructions"] = json!(arg);
            }
            "_kiro/session/compact"
        }
        "rename" if !arg.trim().is_empty() => {
            params["title"] = json!(arg);
            if rt.supports("title") { "session/set_title" } else { "_kiro/session/rename" }
        }
        _ => return Err("Unknown ACP action or server".into()),
    };
    if method.starts_with('_') && !rt.extension(method) {
        return Err(format!("{} does not offer {action}", rt.agent.name));
    }
    let reply = rt.exchange(method, params, SESSION_TIMEOUT).await.map_err(|e| rpc(&rt.agent.name, e))?;
    Ok(match action {
        "context" => serde_json::to_string_pretty(&reply).map_err(|e| e.to_string())?.chars().take(4096).collect(),
        "compact" => "Agent context compacted".into(),
        "rename" => reply["title"].as_str().unwrap_or(arg).to_owned(),
        _ => "Sign-in requested".into(),
    })
}
