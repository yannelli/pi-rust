//! Negotiate session inputs once, before the agent starts its own loop.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::client::{ClientContext, agent_path};
use super::host::{AgentLaunch, SessionOptions, host};
use super::prompt::PromptCapabilities;
use super::session::{Connected, Runtime, SESSION_TIMEOUT, boolean_ids, connect, rpc, selectors};

fn apply_options(params: &mut Value, caps: &Value, options: &SessionOptions) -> Result<Vec<PathBuf>, String> {
    let config = &options.config;
    let session = &caps["sessionCapabilities"];
    if let Some(meta) = config.get("_meta") {
        if !meta.is_object() {
            return Err("ACP _meta must be an object".into());
        }
        if meta.pointer("/kiro/localSandbox").is_some()
            && caps.pointer("/_meta/kiro/sessionSandbox") != Some(&Value::Bool(true))
        {
            return Err("This agent does not support per-session sandbox settings".into());
        }
        params["_meta"] = meta.clone();
    }
    let mut roots = Vec::new();
    if let Some(directories) = config.get("additionalDirectories") {
        let directories = directories.as_array().ok_or("ACP additionalDirectories must be a list")?;
        if !directories.is_empty() && !session["additionalDirectories"].is_object() {
            return Err("This agent does not advertise additional directories".into());
        }
        for dir in directories {
            let path = Path::new(dir.as_str().ok_or("Expected an absolute directory path")?);
            if !path.is_absolute() || !path.is_dir() {
                return Err(format!("Not an absolute directory: {}", path.display()));
            }
            roots.push(path.canonicalize().map_err(|e| e.to_string())?);
        }
        if !roots.is_empty() {
            params["additionalDirectories"] = json!(roots.iter().map(|p| agent_path(p)).collect::<Vec<_>>());
        }
    }
    if let Some(configs) = config.get("configOptions") {
        if !configs.is_array() || !session["options"].is_object() {
            return Err("ACP configOptions requires an array and an agent with session options".into());
        }
        params["configOptions"] = configs.clone();
    }
    let mode = match config.get("systemPrompt") {
        None => "append",
        Some(value) => value.as_str().ok_or("Expected ACP systemPrompt append, override or off")?,
    };
    let text = options.instructions.trim();
    let prompt = &session["systemPrompt"];
    match mode {
        "off" => {}
        "override" if !prompt["mode"]["override"].is_object() || text.is_empty() => {
            return Err("ACP override needs agent support and non-empty system instructions".into());
        }
        "append" | "override" if !text.is_empty() && prompt.is_object() => {
            params["systemPrompt"] = json!({"mode":mode,"content":[{"type":"text","text":text}]});
        }
        "append"
            if !text.is_empty()
                && caps.pointer("/_meta/antigravity/systemPrompt/append") == Some(&Value::Bool(true)) =>
        {
            let meta = &mut params["_meta"]["antigravity"];
            if !meta.is_null() && !meta.is_object() {
                return Err("Expected _meta.antigravity to be an object".into());
            }
            if meta.get("systemPrompt").is_none() {
                meta["systemPrompt"] = json!({"append":text});
            }
        }
        "append" => {}
        _ => return Err("Expected ACP systemPrompt append, override or off".into()),
    }
    Ok(roots)
}

impl Runtime {
    pub fn supports(&self, key: &str) -> bool {
        self.initialize["agentCapabilities"]["sessionCapabilities"][key].is_object()
    }

    /// Interactive sessions may have opened before before_agent_start supplied instructions.
    pub fn options_changed(&self) -> bool {
        let prompt = self.supports("systemPrompt")
            || self.initialize.pointer("/agentCapabilities/_meta/antigravity/systemPrompt/append")
                == Some(&Value::Bool(true));
        if !prompt && self.options.config.is_null() {
            return false;
        }
        let Some(host) = host() else { return false };
        let options = host.session_options(&self.agent.provider, &self.client.pi_session);
        self.options.config != options.config
            || (prompt && options.config["systemPrompt"] != "off" && self.options.instructions != options.instructions)
    }

    pub async fn shutdown(&mut self) {
        if self.supports("close")
            && self.connection.closed_reason().is_none()
            && let Err(err) =
                self.exchange("session/close", json!({"sessionId":self.session_id}), Duration::from_secs(2)).await
        {
            self.notice(&format!("Could not close {} session: {err}", self.agent.name));
        }
        self.process.shutdown().await;
    }

    pub async fn start(agent: AgentLaunch, cwd: PathBuf, pi_session: &str, read_only: bool) -> Result<Self, String> {
        let Connected { connection, process, initialize } = connect(&agent, &cwd, !read_only).await?;
        let caps = &initialize["agentCapabilities"];
        let live_host = host().filter(|_| !read_only);
        let options = live_host.as_ref().map(|h| h.session_options(&agent.provider, pi_session)).unwrap_or_default();
        let mut setup = json!({"cwd":agent_path(&cwd)});
        let roots = apply_options(&mut setup, caps, &options)?;
        let (mut servers, mut notices) =
            if read_only { (vec![], vec![]) } else { super::mcp::servers(caps, &agent.name) };
        let mut proxy = None;
        if !read_only {
            match super::proxy::start(caps, &agent.name, pi_session, &agent.provider).await {
                Ok(Some((server, started))) => {
                    servers.push(server);
                    proxy = Some(started);
                }
                Ok(None) => {}
                Err(notice) => notices.push(notice),
            }
        }
        setup["mcpServers"] = Value::Array(servers);
        let client = ClientContext {
            provider: agent.provider.clone(),
            agent_name: agent.name.clone(),
            pi_session: pi_session.into(),
            cwd,
            roots,
            terminals: Default::default(),
            read_only,
            checkpoints: Arc::new(Mutex::default()),
        };
        let capabilities = PromptCapabilities {
            embedded_context: caps["promptCapabilities"]["embeddedContext"] == true,
            images: caps["promptCapabilities"]["image"] == true,
        };
        let saved = live_host.and_then(|h| h.recall_session(&agent.provider, pi_session));
        let mut runtime = Self {
            connection,
            process,
            agent,
            client,
            setup,
            options,
            initialize,
            session_id: String::new(),
            capabilities,
            selectors: vec![],
            commands: vec![],
            commands_known: false,
            context_window: None,
            pi_model: super::DEFAULT_MODEL.into(),
            seen: 0,
            cost_usd: None,
            resumed: false,
            last_reply: None,
            notices,
            proxy,
            activity: Default::default(),
            booleans: Default::default(),
            status: Default::default(),
        };
        runtime.open(saved).await?;
        Ok(runtime)
    }

    async fn open(&mut self, saved: Option<String>) -> Result<(), String> {
        if self.supports("options") && !self.client.read_only {
            self.apply_pending_options(saved.as_deref()).await?;
        }
        let mut reply = None;
        if let Some(id) = saved {
            self.session_id = id.clone();
            let mut params = self.setup.clone();
            params["sessionId"] = json!(id);
            if let Some(kiro) = params["_meta"]["kiro"].as_object_mut() {
                kiro.remove("localSandbox");
            }
            let load = self.initialize["agentCapabilities"]["loadSession"] == true;
            let resume = self.supports("resume");
            for (method, enabled) in [("session/resume", resume), ("session/load", load)] {
                if !enabled {
                    continue;
                }
                match self.exchange(method, params.clone(), SESSION_TIMEOUT).await {
                    Ok(value) => {
                        reply = Some(value);
                        break;
                    }
                    Err(error) if error.code == -32601 && method == "session/resume" => continue,
                    Err(error) if error.code == -32002 => {
                        self.activity = Default::default();
                        self.notices.push("Saved agent session not found. Starting with pi history.".into());
                        break;
                    }
                    Err(error) => return Err(rpc(&self.agent.name, error)),
                }
            }
        }
        self.resumed = reply.is_some();
        let reply = match reply {
            Some(reply) => reply,
            None => {
                self.session_id.clear();
                let reply = self
                    .exchange("session/new", self.setup.clone(), SESSION_TIMEOUT)
                    .await
                    .map_err(|e| rpc(&self.agent.name, e))?;
                self.session_id = reply["sessionId"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("The agent returned no session id")?
                    .into();
                reply
            }
        };
        self.selectors = selectors(&reply, None);
        self.booleans = boolean_ids(reply["configOptions"].as_array().map_or(&[], Vec::as_slice));
        if reply.pointer("/_meta/workspace_trust/status").and_then(Value::as_str) == Some("untrusted") {
            self.notices.push(format!("{} has not trusted this workspace.", self.agent.name));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sandbox_requires_an_explicit_capability() {
        let options = SessionOptions { config: json!({"_meta":{"kiro":{"localSandbox":true}}}), ..Default::default() };
        let mut setup = json!({});
        assert!(apply_options(&mut setup, &json!({}), &options).is_err());
        apply_options(&mut setup, &json!({"_meta":{"kiro":{"sessionSandbox":true}}}), &options).unwrap();
        assert_eq!(setup["_meta"]["kiro"]["localSandbox"], true);
    }

    #[test]
    fn negotiated_instructions_preserve_metadata() {
        let mut options = SessionOptions {
            instructions: "rules".into(),
            config: json!({"_meta":{"antigravity":{"disabledTools":["x"]}}}),
        };
        let mut params = json!({});
        apply_options(&mut params, &Value::Null, &options).unwrap();
        assert!(params.get("systemPrompt").is_none());
        apply_options(&mut params, &json!({"_meta":{"antigravity":{"systemPrompt":{"append":true}}}}), &options)
            .unwrap();
        assert_eq!(params["_meta"]["antigravity"]["systemPrompt"]["append"], "rules");
        assert_eq!(params["_meta"]["antigravity"]["disabledTools"][0], "x");
        options.config["systemPrompt"] = json!("override");
        assert!(apply_options(&mut params, &json!({"sessionCapabilities":{"systemPrompt":{}}}), &options).is_err());
        apply_options(&mut params, &json!({"sessionCapabilities":{"systemPrompt":{"mode":{"override":{}}}}}), &options)
            .unwrap();
        assert_eq!(params["systemPrompt"]["mode"], "override");
    }
}
