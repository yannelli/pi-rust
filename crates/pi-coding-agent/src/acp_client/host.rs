//! pi's side of the `acp` provider ([`pi_ai::providers::acp::AcpHost`]): permission dialogs, the
//! plan widget, the ACP session of each pi session, what each agent advertised, and `/undo`.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, RwLock, Weak};

use async_trait::async_trait;
use pi_ai::providers::acp::{
    AcpHost, AgentCommand, FileChange, McpProxy, PermissionRequest, PlanEntry, PriorFile, SessionInfo,
};
mod state;
use state::session_key;
pub use state::{HostState, read_state, state_path};
pub(crate) use state::{bind_session, ensure_unlinked};

use super::workspace::{self, Snapshot};
use crate::agent_session::{AgentSession, ModelRuntime, Written};
use crate::extension_ui::{ExtensionMode, ExtensionUi};
use crate::tools::PriorContent;

const PLAN_WIDGET: &str = "acp-plan";

/// The workspace at the start of an ACP turn and the changes the agent reported since.
struct Turn {
    before: Snapshot,
    reported: BTreeMap<PathBuf, PriorContent>,
}

pub struct PiAcpHost {
    agent_dir: PathBuf,
    ui: RwLock<Option<(Arc<dyn ExtensionUi>, ExtensionMode)>>,
    runtime: RwLock<Weak<ModelRuntime>>,
    turns: Mutex<HashMap<String, Turn>>,
}

static HOST: LazyLock<RwLock<Option<Arc<PiAcpHost>>>> = LazyLock::new(RwLock::default);
static SESSIONS: LazyLock<Mutex<Vec<Weak<AgentSession>>>> = LazyLock::new(Mutex::default);

/// Makes `session` known to ACP agents: its directory, its checkpoints, and that it is live.
pub fn track_session(session: &Arc<AgentSession>) {
    let mut sessions = SESSIONS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    sessions.retain(|weak| weak.strong_count() > 0);
    sessions.push(Arc::downgrade(session));
}

pub(crate) fn untrack_session(pi_session: &str) {
    let mut sessions = SESSIONS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    sessions.retain(|session| session.upgrade().is_some_and(|session| session.session_id() != pi_session));
}

/// The live session whose ID is `pi_session`.
fn session(pi_session: &str) -> Option<Arc<AgentSession>> {
    let sessions: Vec<Arc<AgentSession>> = {
        let sessions = SESSIONS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        sessions.iter().filter_map(Weak::upgrade).collect()
    };
    sessions.into_iter().find(|session| session.session_id() == pi_session)
}

fn prior_content(prior: PriorFile) -> PriorContent {
    match prior {
        PriorFile::Bytes(bytes) => PriorContent::Bytes(bytes),
        PriorFile::Missing => PriorContent::Missing,
        PriorFile::NotRestorable(reason) => PriorContent::NotRestorable(reason),
    }
}

/// The commands that `provider` advertised in its last session.
pub fn commands(agent_dir: &Path, provider: &str) -> Vec<AgentCommand> {
    read_state(agent_dir).commands.remove(provider).unwrap_or_default()
}

/// The host for `agent_dir`, installed in pi-ai on first use.
pub fn install(agent_dir: &Path, runtime: &Arc<ModelRuntime>) -> Arc<PiAcpHost> {
    let mut slot = HOST.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    let host = match slot.as_ref().filter(|host| host.agent_dir == agent_dir) {
        Some(host) => host.clone(),
        None => {
            let host = Arc::new(PiAcpHost {
                agent_dir: agent_dir.to_path_buf(),
                ui: RwLock::default(),
                runtime: RwLock::default(),
                turns: Mutex::default(),
            });
            pi_ai::providers::acp::set_host(Some(host.clone()));
            *slot = Some(host.clone());
            host
        }
    };
    *host.runtime.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::downgrade(runtime);
    host
}

/// Where permission dialogs and the plan widget go: the UI that the mode bound last.
pub fn set_ui(ui: Arc<dyn ExtensionUi>, mode: ExtensionMode) {
    if let Some(host) = HOST.read().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref() {
        *host.ui.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((ui, mode));
    }
}

pub(crate) fn saved_session(agent_dir: &Path, provider: &str, pi_session: &str) -> Option<String> {
    read_state(agent_dir).sessions.remove(&session_key(provider, pi_session))
}

impl PiAcpHost {
    fn ui(&self) -> Option<Arc<dyn ExtensionUi>> {
        let ui = self.ui.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        ui.as_ref().filter(|(_, mode)| mode.has_ui()).map(|(ui, _)| ui.clone())
    }
}

#[async_trait]
impl AcpHost for PiAcpHost {
    async fn request_permission(&self, request: PermissionRequest) -> Option<String> {
        let Some(ui) = self.ui() else {
            let reject = request.options.iter().find(|(_, _, kind)| kind == "reject_once");
            return reject.map(|(id, _, _)| id.clone());
        };
        let session = session(&request.pi_session);
        let permissions = session.as_ref().map(|session| &session.acp_permissions);
        super::permissions::select(ui.as_ref(), &request, permissions).await
    }

    fn interactive(&self) -> bool {
        self.ui().is_some()
    }

    fn session_options(&self, provider: &str, pi: &str) -> pi_ai::providers::acp::SessionOptions {
        session(pi).map(|s| s.acp_options(provider, false)).unwrap_or_default()
    }

    fn initial_session_options(&self, provider: &str, pi: &str) -> pi_ai::providers::acp::SessionOptions {
        session(pi).map(|s| s.acp_options(provider, true)).unwrap_or_default()
    }

    fn prompt_input_count(&self, pi: &str) -> Option<usize> {
        use crate::messages::{CustomMessage, CustomRole};
        session(pi)?.with_state(|state| {
            let (notes, message) =
                state.messages.iter().rev().enumerate().find(
                    |(_, message)| !matches!(message, pi_ai::Message::Custom(m) if m.role == CustomMessage::ROLE),
                )?;
            matches!(message, pi_ai::Message::User(_)).then_some(notes + 1)
        })
    }

    async fn elicit(&self, agent: &str, params: &serde_json::Value) -> Result<serde_json::Value, String> {
        let Some(ui) = self.ui() else { return Ok(serde_json::json!({"action":"cancel"})) };
        super::dialogs::elicit(ui.as_ref(), agent, params).await
    }

    async fn open_url(&self, agent: &str, url: &str) -> Result<bool, String> {
        let Some(ui) = self.ui() else { return Ok(false) };
        super::dialogs::open_url(ui.as_ref(), agent, url).await
    }

    async fn consent(&self, request: &PermissionRequest, consent: &serde_json::Value) -> Option<serde_json::Value> {
        super::dialogs::consent(self.ui()?.as_ref(), request, consent).await
    }

    fn notice(&self, _pi: &str, text: &str) {
        if let Some(ui) = self.ui() {
            ui.notify(text, None);
        }
    }

    fn activity(&self, _pi: &str, lines: &[String]) {
        if let Some(ui) = self.ui() {
            ui.set_widget("acp-activity", (!lines.is_empty()).then_some(lines), None);
        }
    }

    fn context_percent(&self, pi: &str, percent: f64) {
        if let Some(s) = session(pi)
            && let Some(model) = s.model()
        {
            crate::agent_session::lock(&s.state).acp_context = Some((model.provider, percent));
        }
    }

    fn title(&self, pi: &str, title: &str) {
        if let Some(s) = session(pi)
            && s.session_name().is_none()
            && let Err(e) = s.set_session_name(title)
        {
            self.notice(pi, &format!("Could not save agent title: {e}"));
        }
    }

    async fn mcp_proxy_for(&self, provider: &str, pi: &str) -> McpProxy {
        let mut offered = self.mcp_proxy(pi).await;
        if let Some(session) = session(pi) {
            offered.tools.extend(session.acp_tools(provider));
        }
        offered
    }

    async fn call_mcp_proxy_for(
        &self,
        provider: &str,
        pi: &str,
        tool: &str,
        arguments: serde_json::Value,
    ) -> serde_json::Value {
        if !tool.starts_with("mcp__")
            && let Some(session) = session(pi)
        {
            return session.acp_call(provider, tool, arguments).await;
        }
        self.call_mcp_proxy(pi, tool, arguments).await
    }

    fn session_changed(&self, info: &SessionInfo) {
        // pi_model describes the last turn, not a model picked before the next prompt.
        let selected = session(&info.pi_session)
            .and_then(|s| s.model())
            .filter(|model| model.provider == info.provider)
            .map(|model| model.id);
        let models = info.models();
        let agent_model = info.selectors.iter().find(|s| s.category == "model").and_then(|s| s.current.clone());
        let mut models_changed = false;
        let state = state::update(&self.agent_dir, |state| {
            let provider = &info.provider;
            let key = session_key(provider, &info.pi_session);
            let mut changed = state.sessions.insert(key, info.acp_session.clone()).as_ref() != Some(&info.acp_session);
            if !models.is_empty() && state.models.get(provider) != Some(&models) {
                if let Some(levels) = state.model_thought_levels.get_mut(provider) {
                    levels.retain(|id, _| models.iter().any(|model| model.id == *id));
                }
                state.models.insert(provider.clone(), models);
                models_changed = true;
            }
            models_changed |=
                state.update_thinking(info, selected.as_deref().unwrap_or(&info.pi_model), agent_model.as_deref());
            if state.images.insert(provider.clone(), info.images) != Some(info.images) {
                models_changed = true;
            }
            if let Some(size) = info.context_window {
                let windows = state.context.entry(provider.clone()).or_default();
                for model in std::iter::once(info.pi_model.clone()).chain(agent_model) {
                    models_changed |= windows.insert(model, size) != Some(size);
                }
            }
            let stored = state.commands.get(provider).map_or(&[][..], Vec::as_slice);
            if info.commands_known && stored != info.commands.as_slice() {
                match info.commands.is_empty() {
                    true => state.commands.remove(provider),
                    false => state.commands.insert(provider.clone(), info.commands.clone()),
                };
                changed = true;
            }
            Ok(changed || models_changed)
        });
        let state = match state {
            Ok(state) if models_changed => state,
            Ok(_) => return,
            Err(error) => return self.notice(&info.pi_session, &format!("Cannot save ACP session: {error}")),
        };
        let runtime = self.runtime.read().unwrap_or_else(|poisoned| poisoned.into_inner()).upgrade();
        if let Some(runtime) = runtime {
            super::register::refresh_models(&runtime, &state, &info.provider);
        }
    }

    fn session_cwd(&self, pi_session: &str) -> Option<PathBuf> {
        session(pi_session).map(|session| session.cwd().to_path_buf())
    }

    fn live_session(&self, pi_session: &str) -> bool {
        session(pi_session).is_some()
    }

    fn file_changed(&self, pi_session: &str, change: FileChange) {
        let mut turns = self.turns.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(turn) = turns.get_mut(pi_session) {
            turn.reported.entry(change.path).or_insert_with(|| prior_content(change.prior));
            return;
        }
        drop(turns);
        if let Some(session) = session(pi_session) {
            let written = change.written.as_deref().map_or(Written::Deleted, Written::Bytes);
            session.record_file_change(&change.path, prior_content(change.prior), written, false);
        }
    }

    fn turn_started(&self, pi_session: &str, cwd: &Path) {
        let Some(session) = session(pi_session) else { return };
        let before = match workspace::capture(cwd, || session.abort_requested()) {
            Ok(Some(before)) => before,
            // Without a snapshot, file_changed records reported edits directly.
            Ok(None) => return,
            Err(error) => return self.notice(pi_session, &error),
        };
        let turn = Turn { before, reported: BTreeMap::new() };
        self.turns.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(pi_session.to_string(), turn);
    }

    /// Records what changed under `cwd` since the turn started. The snapshot gives the prior
    /// state; changes the agent did not report are marked as detected.
    fn turn_ended(&self, pi_session: &str, cwd: &Path) {
        let turn = self.turns.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(pi_session);
        let (Some(Turn { before, mut reported }), Some(session)) = (turn, session(pi_session)) else { return };
        // A cancelled turn still ends here with the abort set; its edits must reach /undo, so
        // only the scan timeout bounds this comparison.
        match workspace::compare(cwd, before, || false) {
            Ok(Some((before, changes))) => {
                for difference in changes {
                    let detected = reported.remove(&difference.path).is_none();
                    let written = if difference.exists { Written::OnDisk } else { Written::Deleted };
                    session.record_file_change(&difference.path, difference.prior, written, detected);
                }
                let root = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
                reported.retain(|path, _| !before.covers(&root, path));
            }
            Ok(None) => {}
            Err(error) => self.notice(pi_session, &error),
        }
        for (path, prior) in reported {
            let written = if path.exists() { Written::OnDisk } else { Written::Deleted };
            session.record_file_change(&path, prior, written, false);
        }
    }

    async fn mcp_proxy(&self, pi_session: &str) -> McpProxy {
        let manager = session(pi_session).and_then(|session| session.mcp_manager());
        match manager {
            Some(manager) => super::mcp_proxy::offer(&manager).await,
            None => McpProxy::default(),
        }
    }

    async fn call_mcp_proxy(&self, pi_session: &str, tool: &str, arguments: serde_json::Value) -> serde_json::Value {
        let manager = session(pi_session).and_then(|session| session.mcp_manager());
        match manager {
            Some(manager) => super::mcp_proxy::call(&manager, tool, arguments).await,
            None => {
                serde_json::json!({"content": [{"type": "text", "text": "The pi session has ended"}], "isError": true})
            }
        }
    }

    fn recall_session(&self, provider: &str, pi_session: &str) -> Option<String> {
        saved_session(&self.agent_dir, provider, pi_session)
    }

    fn plan(&self, _pi_session: &str, entries: &[PlanEntry]) {
        let Some(ui) = self.ui() else { return };
        if entries.iter().all(|entry| entry.status == "completed") {
            return ui.set_widget(PLAN_WIDGET, None, None);
        }
        let lines: Vec<String> = entries
            .iter()
            .map(|entry| {
                let mark = match entry.status.as_str() {
                    "completed" => "[x]",
                    "in_progress" => "[~]",
                    _ => "[ ]",
                };
                format!("{mark} {}", entry.content)
            })
            .collect();
        ui.set_widget(PLAN_WIDGET, Some(&lines), None);
    }
}
