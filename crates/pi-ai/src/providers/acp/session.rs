//! One ACP session per pi session and agent: the process, its connection, and the selectors
//! (modes, models, and other `configOptions`) the agent offers.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::client::ClientContext;
use super::connection::{Connection, RpcError};
use super::host::{AgentCommand, AgentLaunch, Choice, Selector, SessionInfo, host};
use super::process::{self, Process};
use super::prompt::PromptCapabilities;

const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(60);
pub(super) const SESSION_TIMEOUT: Duration = Duration::from_secs(120);
pub(crate) const AUTH_REQUIRED: i64 = -32000;

pub(crate) fn rpc(name: &str, error: RpcError) -> String {
    match error.code {
        AUTH_REQUIRED => format!("{name} needs a login. Run /acp, select the agent, and choose Log in."),
        _ => format!("{name}: {error}"),
    }
}

/// A started agent after `initialize`.
pub(crate) struct Connected {
    pub connection: Arc<Connection>,
    pub process: Process,
    pub initialize: Value,
}

impl Connected {
    /// Login and history import have already succeeded. Cleanup cannot undo either.
    pub(super) async fn close_temporary(&mut self, name: &str, id: Option<&str>) {
        if self.initialize["agentCapabilities"]["sessionCapabilities"]["close"].is_object()
            && let Some(id) = id
            && let Err(error) =
                self.connection.request("session/close", json!({"sessionId":id}), Duration::from_secs(2)).await
        {
            let warning = format!("Could not close the temporary {name} session: {error}");
            if let Some(host) = host() {
                host.notice("", &warning);
            } else {
                eprintln!("{warning}");
            }
        }
        self.process.shutdown().await;
    }
}

pub(crate) async fn connect(agent: &AgentLaunch, cwd: &Path, dialogs: bool) -> Result<Connected, String> {
    let process = process::spawn(agent, cwd)?;
    let connection = process.connection.clone();
    let mut client = json!({"fs": {"readTextFile": true, "writeTextFile": true}, "terminal": true,
        "auth": {"terminal": true}, "plan": {}, "subagents": {},
        "session": {"configOptions":{"boolean":{}}, "notices":{}, "compaction":{}}});
    if dialogs && host().is_some_and(|host| host.interactive()) {
        client["elicitation"] = json!({"form":{}, "url":{}});
        client["_meta"] = json!({"kiro":{"openExternalUrl":true}});
    }
    let params = json!({"protocolVersion": 1,
        "clientCapabilities": client,
        "clientInfo": {"name": "pi-rust", "title": "pi", "version": env!("CARGO_PKG_VERSION")}});
    let initialize = match connection.request("initialize", params, INITIALIZE_TIMEOUT).await {
        Ok(initialize) => initialize,
        Err(error) => {
            let stderr = process.stderr_tail();
            let detail = if stderr.is_empty() { String::new() } else { format!("\n{stderr}") };
            return Err(format!("{}{detail}", rpc(&agent.name, error)));
        }
    };
    if initialize["protocolVersion"] != 1 {
        return Err(format!("{} speaks ACP protocol {}; pi needs 1", agent.name, initialize["protocolVersion"]));
    }
    Ok(Connected { connection, process, initialize })
}

fn choices(options: &Value) -> Vec<Choice> {
    let flat = options.as_array().into_iter().flatten().flat_map(|option| match option["options"].as_array() {
        Some(group) => group.clone(),
        None => vec![option.clone()],
    });
    let text = |value: &Value, key: &str| value[key].as_str().map(str::to_string);
    flat.filter_map(|option| {
        let id = text(&option, "value")?;
        Some(Choice {
            name: text(&option, "name").unwrap_or_else(|| id.clone()),
            description: text(&option, "description"),
            id,
        })
    })
    .collect()
}

/// The category of a config option. Without one (or with `_custom`), the IDs `model`, `mode`,
/// `permission`, and the effort IDs that agents use name the category.
fn category(option: &Value) -> String {
    match option["category"].as_str().filter(|category| !category.is_empty() && *category != "_custom") {
        Some(category) => category.to_string(),
        None => match option["id"].as_str().unwrap_or_default() {
            "model" => "model".into(),
            "mode" | "permission" => "mode".into(),
            "thought_level" | "thinking_level" | "reasoning_effort" | "effortLevel" | "effort" => {
                "thought_level".into()
            }
            _ => "_custom".into(),
        },
    }
}

/// The selectors of a `session/new` or `session/load` reply, or of a `config_option_update`.
pub(crate) fn selectors(reply: &Value, config: Option<&[Value]>) -> Vec<Selector> {
    let text = |value: &Value, key: &str| value[key].as_str().map(str::to_string);
    let config =
        config.map(<[Value]>::to_vec).or_else(|| reply["configOptions"].as_array().cloned()).unwrap_or_default();
    let mut selectors: Vec<Selector> = config
        .iter()
        .filter(|option| option["type"] == "select" || option["type"] == "boolean")
        .map(|option| Selector {
            id: text(option, "id").unwrap_or_default(),
            name: text(option, "name").or_else(|| text(option, "id")).unwrap_or_default(),
            category: category(option),
            current: text(option, "currentValue").or_else(|| option["currentValue"].as_bool().map(|v| v.to_string())),
            choices: if option["type"] == "boolean" {
                [("true", "On"), ("false", "Off")]
                    .into_iter()
                    .map(|(id, name)| Choice { id: id.into(), name: name.into(), description: None })
                    .collect()
            } else {
                choices(&option["options"])
            },
            legacy_mode: false,
        })
        .collect();
    let (has_mode, has_model) = ["mode", "model"].map(|c| selectors.iter().any(|s| s.category == c)).into();
    if let Some(modes) = reply.get("modes").filter(|modes| modes.is_object()).filter(|_| !has_mode) {
        let available = modes["availableModes"].as_array().into_iter().flatten();
        let choices = available.filter_map(|mode| {
            let id = text(mode, "id")?;
            Some(Choice {
                name: text(mode, "name").unwrap_or_else(|| id.clone()),
                description: text(mode, "description"),
                id,
            })
        });
        let (current, choices) = (text(modes, "currentModeId"), choices.collect());
        selectors.push(Selector {
            id: "mode".into(),
            name: "Mode".into(),
            category: "mode".into(),
            current,
            choices,
            legacy_mode: true,
        });
    }
    if let Some(models) = reply.get("models").filter(|models| models.is_object()).filter(|_| !has_model) {
        let available = models["availableModels"].as_array().into_iter().flatten();
        let choices = available.filter_map(|model| {
            let id = text(model, "modelId")?;
            Some(Choice {
                name: text(model, "name").unwrap_or_else(|| id.clone()),
                description: text(model, "description"),
                id,
            })
        });
        let (current, choices) = (text(models, "currentModelId"), choices.collect());
        selectors.push(Selector {
            id: "model".into(),
            name: "Model".into(),
            category: "model".into(),
            current,
            choices,
            legacy_mode: true,
        });
    }
    selectors
}

pub(super) fn boolean_ids(config: &[Value]) -> std::collections::HashSet<String> {
    config
        .iter()
        .filter(|option| option["type"] == "boolean")
        .filter_map(|option| option["id"].as_str().map(str::to_owned))
        .collect()
}

pub(crate) struct Runtime {
    pub agent: AgentLaunch,
    pub connection: Arc<Connection>,
    pub process: Process,
    pub session_id: String,
    pub capabilities: PromptCapabilities,
    pub initialize: Value,
    pub activity: super::activity::Activity,
    pub booleans: std::collections::HashSet<String>,
    pub options: super::SessionOptions,
    pub status: super::vendor::Status,
    pub setup: Value,
    pub selectors: Vec<Selector>,
    pub client: ClientContext,
    /// Messages of the pi transcript the session has seen.
    pub seen: usize,
    /// The session cost in USD from the last `usage_update`.
    pub cost_usd: Option<f64>,
    pub commands: Vec<AgentCommand>,
    pub commands_known: bool,
    /// The `size` of the last `usage_update`.
    pub context_window: Option<u64>,
    /// The pi model ID of the last turn.
    pub pi_model: String,
    /// Find the last remote reply in the local transcript on the first turn after restore.
    pub resumed: bool,
    /// The timestamp of the last reply of this session, to find it in a compacted transcript.
    pub last_reply: Option<i64>,
    /// Shown once in the next reply, for example MCP servers the agent did not get.
    pub notices: Vec<String>,
    pub proxy: Option<super::proxy::Proxy>,
}

impl Runtime {
    pub fn info(&self) -> SessionInfo {
        SessionInfo {
            provider: self.agent.provider.clone(),
            pi_session: self.client.pi_session.clone(),
            acp_session: self.session_id.clone(),
            selectors: self.selectors.clone(),
            commands: self.commands.clone(),
            commands_known: self.commands_known,
            pi_model: self.pi_model.clone(),
            context_window: self.context_window,
            images: self.capabilities.images,
        }
    }

    /// Tells the host of the session state; a read-only session stays out of it.
    pub fn report(&self) {
        if self.client.read_only {
            return;
        }
        if let Some(host) = host() {
            host.session_changed(&self.info());
        }
    }

    /// Sets selector `id` (or the first selector of category `id`) to `value` when it differs.
    pub async fn set(&mut self, id: &str, value: &str) -> Result<(), String> {
        let Some(selector) =
            self.selectors.iter().find(|s| s.id == id).or_else(|| self.selectors.iter().find(|s| s.category == id))
        else {
            return Err(format!("{} has no setting {id}", self.agent.name));
        };
        if selector.current.as_deref() == Some(value) {
            return Ok(());
        }
        if !selector.choices.iter().any(|choice| choice.id == value) {
            let offered: Vec<&str> = selector.choices.iter().map(|choice| choice.id.as_str()).collect();
            return Err(format!(
                "{} does not offer {} {value}; it offers: {}",
                self.agent.name,
                selector.name,
                offered.join(", ")
            ));
        }
        let (method, params) = match (selector.legacy_mode, selector.category.as_str()) {
            (true, "mode") => ("session/set_mode", json!({"sessionId": self.session_id, "modeId": value})),
            (true, _) => ("session/set_model", json!({"sessionId": self.session_id, "modelId": value})),
            _ if self.booleans.contains(&selector.id) => (
                "session/set_config_option",
                json!({"sessionId":self.session_id,"configId":selector.id,"type":"boolean","value":value=="true"}),
            ),
            _ => (
                "session/set_config_option",
                json!({"sessionId": self.session_id, "configId": selector.id, "value": value}),
            ),
        };
        let selector_id = selector.id.clone();
        let reply = self.exchange(method, params, SESSION_TIMEOUT).await.map_err(|e| rpc(&self.agent.name, e))?;
        match reply["configOptions"].as_array() {
            Some(config) => self.apply_config(config),
            None => self.set_current(&selector_id, value),
        }
        self.report();
        Ok(())
    }

    pub fn set_current(&mut self, id: &str, value: &str) {
        if let Some(selector) = self.selectors.iter_mut().find(|selector| selector.id == id) {
            selector.current = Some(value.to_string());
        }
    }

    /// Replaces the `configOptions` selectors and keeps the `modes` and `models` ones.
    pub fn apply_config(&mut self, config: &[Value]) {
        self.booleans = boolean_ids(config);
        let mut next = selectors(&Value::Null, Some(config));
        let categories: Vec<String> = next.iter().map(|selector| selector.category.clone()).collect();
        next.extend(self.selectors.drain(..).filter(|s| s.legacy_mode && !categories.contains(&s.category)));
        self.selectors = next;
    }
}

pub(crate) type Shared = Arc<tokio::sync::Mutex<Option<Runtime>>>;
static RUNTIMES: LazyLock<Mutex<HashMap<(String, String), Shared>>> = LazyLock::new(Mutex::default);

/// Removes the runtime slots of `pi_session`, for every provider.
pub(crate) fn take_slots(pi_session: &str) -> Vec<Shared> {
    let mut runtimes = RUNTIMES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let keys: Vec<(String, String)> = runtimes.keys().filter(|(_, session)| session == pi_session).cloned().collect();
    keys.iter().filter_map(|key| runtimes.remove(key)).collect()
}

/// Whether `shared` is still the slot of `provider` and `pi_session`; `close_session` removes it.
pub(crate) fn is_current(provider: &str, pi_session: &str, shared: &Shared) -> bool {
    let runtimes = RUNTIMES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    runtimes.get(&(provider.to_string(), pi_session.to_string())).is_some_and(|current| Arc::ptr_eq(current, shared))
}

/// The runtime slot of a pi session and agent provider.
pub(crate) fn slot(provider: &str, pi_session: &str) -> Shared {
    let mut runtimes = RUNTIMES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    runtimes.entry((provider.to_string(), pi_session.to_string())).or_default().clone()
}
