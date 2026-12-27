//! What the app around pi-ai supplies to ACP agents: the agents it knows, permission dialogs, the
//! map from pi sessions to ACP sessions, and the plan display.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, RwLock};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How to start one ACP agent over stdio.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentLaunch {
    /// The pi provider ID of the agent, for example `kiro-acp`.
    pub provider: String,
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// One value of a selector, such as a model or a mode.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A setting of the agent session: `modes` (set with `session/set_mode`) or a `configOptions` select.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selector {
    pub id: String,
    pub name: String,
    /// `mode`, `model`, `thought_level`, or another `configOptions` category.
    pub category: String,
    pub current: Option<String>,
    pub choices: Vec<Choice>,
    /// True for the `modes` field of the session, which `session/set_mode` changes.
    pub legacy_mode: bool,
}

/// A slash command from `available_commands_update`, run by sending `/<name> <input>` as a prompt.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentCommand {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// The `input.hint` of a command that takes input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// What an agent session offers, reported when it starts and when it changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionInfo {
    pub provider: String,
    pub pi_session: String,
    pub acp_session: String,
    pub selectors: Vec<Selector>,
    pub commands: Vec<AgentCommand>,
    /// Whether the agent sent `available_commands_update`; an empty list then means no commands.
    pub commands_known: bool,
    /// The pi model ID of the last turn: `default` or a model the agent offers.
    pub pi_model: String,
    /// The context window from the last `usage_update`; `None` until the agent sends a size.
    pub context_window: Option<u64>,
    /// Whether the agent accepts images (`promptCapabilities.image`).
    pub images: bool,
}

impl SessionInfo {
    /// The models of the agent: the `model` selector, or `models.availableModels` of older agents.
    pub fn models(&self) -> Vec<Choice> {
        self.selectors
            .iter()
            .find(|selector| selector.category == "model")
            .map(|s| s.choices.clone())
            .unwrap_or_default()
    }
}

/// A `session/request_permission` request.
#[derive(Clone, Debug, PartialEq)]
pub struct PermissionRequest {
    pub provider: String,
    pub agent_name: String,
    pub pi_session: String,
    /// The title of the tool call, or its kind when the agent sent no title.
    pub title: String,
    pub kind: Option<String>,
    /// `(optionId, name, kind)`; the kinds are `allow_once`, `allow_always`, `reject_once`, `reject_always`.
    pub options: Vec<(String, String, String)>,
    pub tool_call: Value,
}

/// A plan entry: `content`, `priority`, and `status` (`pending`, `in_progress`, `completed`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlanEntry {
    pub content: String,
    pub status: String,
}

/// The state of a file before the first change of a prompt.
#[derive(Clone, Debug, PartialEq)]
pub enum PriorFile {
    Bytes(Vec<u8>),
    Missing,
    /// pi did not keep the earlier content; the text says why.
    NotRestorable(String),
}

/// A file that the agent changed, through `fs/write_text_file` or its own tools.
#[derive(Clone, Debug, PartialEq)]
pub struct FileChange {
    pub path: std::path::PathBuf,
    pub prior: PriorFile,
    /// The content after the change; `None` when the agent deleted the file.
    pub written: Option<Vec<u8>>,
}

/// An MCP tool that pi calls for the agent, from a server whose login pi holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProxyTool {
    /// The pi tool name, such as `mcp__docs__search`.
    pub name: String,
    pub description: String,
    pub schema: Value,
}

/// The MCP servers that the agent reaches through pi's loopback proxy, and their tools.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct McpProxy {
    pub servers: Vec<String>,
    pub tools: Vec<ProxyTool>,
}

/// Trusted instructions and settings for a live session, never the one-shot summarizer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionOptions {
    pub instructions: String,
    pub config: Value,
}

#[async_trait]
pub trait AcpHost: Send + Sync {
    /// The chosen `optionId`, or `None` to answer `cancelled`.
    async fn request_permission(&self, request: PermissionRequest) -> Option<String>;
    fn session_options(&self, _provider: &str, _pi_session: &str) -> SessionOptions {
        SessionOptions::default()
    }
    /// Stable session inputs, before turn-specific extension handlers.
    fn initial_session_options(&self, provider: &str, pi_session: &str) -> SessionOptions {
        self.session_options(provider, pi_session)
    }
    /// Number of inputs in this request before role conversion obscures extension notes.
    fn prompt_input_count(&self, _pi_session: &str) -> Option<usize> {
        None
    }
    fn interactive(&self) -> bool {
        false
    }
    async fn elicit(&self, _agent: &str, _params: &Value) -> Result<Value, String> {
        Ok(serde_json::json!({"action":"cancel"}))
    }
    async fn open_url(&self, _agent: &str, _url: &str) -> Result<bool, String> {
        Ok(false)
    }
    async fn consent(&self, _request: &PermissionRequest, _consent: &Value) -> Option<Value> {
        None
    }
    fn notice(&self, _pi_session: &str, _text: &str) {}
    fn activity(&self, _pi_session: &str, _lines: &[String]) {}
    fn context_percent(&self, _pi_session: &str, _percent: f64) {}
    fn title(&self, _pi_session: &str, _title: &str) {}
    fn session_changed(&self, _info: &SessionInfo) {}
    /// The ACP session that pi session `pi_session` used with `provider`, for `session/load`.
    fn recall_session(&self, _provider: &str, _pi_session: &str) -> Option<String> {
        None
    }
    fn plan(&self, _pi_session: &str, _entries: &[PlanEntry]) {}
    /// The working directory of `pi_session`; the process directory when `None`.
    fn session_cwd(&self, _pi_session: &str) -> Option<std::path::PathBuf> {
        None
    }
    /// Whether `pi_session` is a live pi session. Other requests, such as compaction summaries,
    /// run in a one-shot read-only ACP session.
    fn live_session(&self, _pi_session: &str) -> bool {
        true
    }
    /// A file change of a turn, for `/undo`.
    fn file_changed(&self, _pi_session: &str, _change: FileChange) {}
    /// Called on a blocking thread before the prompt of a turn goes to the agent.
    fn turn_started(&self, _pi_session: &str, _cwd: &std::path::Path) {}
    /// Called on a blocking thread after the turn ends, also when it fails or is cancelled.
    fn turn_ended(&self, _pi_session: &str, _cwd: &std::path::Path) {}
    /// The servers whose tools pi offers the agent through its proxy (see [`McpProxy`]).
    async fn mcp_proxy(&self, _pi_session: &str) -> McpProxy {
        McpProxy::default()
    }
    async fn mcp_proxy_for(&self, _provider: &str, pi_session: &str) -> McpProxy {
        self.mcp_proxy(pi_session).await
    }
    async fn call_mcp_proxy_for(&self, _provider: &str, pi_session: &str, tool: &str, arguments: Value) -> Value {
        self.call_mcp_proxy(pi_session, tool, arguments).await
    }
    /// Calls proxy tool `tool`; the reply is an MCP `CallToolResult`.
    async fn call_mcp_proxy(&self, _pi_session: &str, tool: &str, _arguments: Value) -> Value {
        crate::providers::antigravity_acp::error_result(&format!("pi has no MCP tool {tool}"))
    }
}

static AGENTS: LazyLock<RwLock<Vec<AgentLaunch>>> = LazyLock::new(RwLock::default);
static HOST: LazyLock<RwLock<Option<Arc<dyn AcpHost>>>> = LazyLock::new(RwLock::default);

/// Set the agents that the `acp` API can start, keyed by [`AgentLaunch::provider`].
pub fn set_agents(agents: Vec<AgentLaunch>) {
    *AGENTS.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = agents;
}

pub fn agent(provider: &str) -> Option<AgentLaunch> {
    AGENTS.read().unwrap_or_else(|poisoned| poisoned.into_inner()).iter().find(|a| a.provider == provider).cloned()
}

pub fn set_host(host: Option<Arc<dyn AcpHost>>) {
    *HOST.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = host;
}

pub(crate) fn host() -> Option<Arc<dyn AcpHost>> {
    HOST.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}
