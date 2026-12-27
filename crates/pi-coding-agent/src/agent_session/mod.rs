//! The agent session (upstream `core/agent-session.ts`): one conversation with its model, tools,
//! system prompt, queues, persistence, auto retry, compaction, tree navigation, and bash
//! execution. Every mode (print, JSON, RPC, interactive) drives a session through this API.

mod acp_tools;
mod antigravity;
pub mod auth;
pub mod bash;
mod boundary;
pub mod builtins;
mod cache;
mod compaction;
pub mod context_breakdown;
pub mod events;
mod export_tools;
mod extension_hooks;
mod extension_host;
mod file_checkpoints;
mod hooks;
mod listener;
mod llama_api;
pub mod login;
mod login_flows;
mod model;
pub mod model_runtime;
pub(crate) mod output_file;
mod prompt;
mod routing;
mod run;
mod run_limits;
pub mod runtime;
mod runtime_catalog;
mod runtime_extension_ops;
mod runtime_extensions;
mod runtime_native;
mod runtime_virtual;
pub mod sdk;
pub mod services;
mod tool_api;
mod tools;
mod tree;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use pi_agent::{Agent, AgentState, StreamFn};
use pi_ai::{AssistantMessage, Message, Model, ThinkingLevel};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

pub use self::bash::BashResult;
pub(crate) use self::builtins::factory_definition;
pub use self::builtins::{BUILTIN_EXTENSIONS, McpSessionOptions, NotifyFn, NotifyLevel};
pub use self::cache::CacheWarmingDecider;
pub use self::events::{AgentSessionEvent, CompactionReason, SummarizationSource, compaction_result_json};
pub use self::extension_hooks::RequestHooksSlot;
pub use self::file_checkpoints::{
    MAX_CHECKPOINT_FILE_BYTES, MAX_UNDO_PROMPTS, UndoCandidate, UndoReport, UndoSkip, Written,
};
pub use self::llama_api::LlamaProgressFn;
pub use self::model::ModelCycleResult;
pub(crate) use self::model::next_cycle_level;
pub use self::model_runtime::{ModelRuntime, ModelRuntimeOptions};
pub(crate) use self::prompt::AcpSteeringError;
pub use self::prompt::{BranchPrompt, PromptDisposition, PromptOptions, StreamingBehavior};
pub use self::run_limits::{RUN_LIMIT_EXIT_CODE, RunLimitKind, RunLimitStop, RunLimits};
pub use self::runtime::{
    AgentSessionRuntime, AsyncSetupFn, ForkPosition, ForkResult, InvalidateFn, RuntimeFactory, RuntimeParts,
    RuntimeTarget, SessionImportFileNotFound, SwitchResult, TrustPromptFn, TrustUi,
};
pub use self::runtime_catalog::{CachedFileModelsStore, CatalogSetup, LlamaAuth, ProviderAuth, catalog_base_url};
pub use self::runtime_extensions::{ExtensionProviderHooks, RefreshModelsContext};
pub use self::runtime_native::{NativeProvider, NativeProviderInfo, NativeRefreshContext, NativeRegistration};
pub use self::runtime_virtual::RouteOptions;
pub use self::sdk::{CreateAgentSessionOptions, CreateAgentSessionResult, NoTools, create_agent_session};
pub use self::services::{
    AgentSessionServices, CreateServicesOptions, DiagnosticLevel, ResourceOptions, RuntimeDiagnostic,
    create_agent_session_services,
};
pub use self::tools::{ToolInfo, ToolSource};
pub use self::tree::{NavigateTreeOptions, NavigateTreeResult, SessionStatsReport};
use crate::model_resolver::ScopedModel;
use crate::session::SessionManager;
use crate::settings::SettingsManager;
use crate::system_prompt::BuildSystemPromptOptions;

/// Receives session events; see [`AgentSession::subscribe`].
pub type SessionListener = Arc<dyn Fn(&AgentSessionEvent<'_>) + Send + Sync>;

impl RunState {
    fn is_compacting(&self) -> bool {
        self.manual_compaction.is_some() || self.auto_compaction.is_some() || self.branch_summary.is_some()
    }

    fn idle_for_extensions(&self) -> bool {
        !self.run_active && !self.is_compacting()
    }

    fn idle_for_waiters(&self) -> bool {
        self.idle_for_extensions() && !self.emitting_agent_settled && self.pending_extension_prompts == 0
    }
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Mutable run state shared by the prompt loop and the agent event listener.
#[derive(Default)]
pub(crate) struct RunState {
    pub acp_context: Option<(String, f64)>,
    pub steering: Vec<String>,
    pub follow_up: Vec<String>,
    /// Text of each queued message whose images added hints to it, with the text the queues show.
    pub queued_image_hints: Vec<(String, String)>,
    pub pending_next_turn: Vec<Message>,
    pub pending_custom: Vec<Message>,
    pub pending_bash: Vec<Message>,
    pub run_active: bool,
    /// Prompts between their acceptance and their run, in input handlers or auth checks. Tree
    /// navigation waits for them, as it would drop the context they are for.
    pub prompt_preflights: usize,
    /// `pi.sendUserMessage` prompts started in the background and not finished yet.
    pub pending_extension_prompts: usize,
    /// `agent_settled` handlers are running; prompts and turn-starting messages wait for them
    /// (upstream `_isEmittingAgentSettled`).
    pub emitting_agent_settled: bool,
    /// Aborts so far. Extension prompts and turn-starting messages that were pending at an abort
    /// do not start a run (pi-rust).
    pub abort_epoch: u64,
    /// Runs started so far.
    pub runs_started: u64,
    pub abort_requested: bool,
    pub retry_attempt: u32,
    pub retry_sleep: Option<CancellationToken>,
    pub overflow_recovery_attempted: bool,
    /// The latest assistant message of the run and its session entry.
    pub last_assistant: Option<(AssistantMessage, Option<String>)>,
    pub turn_tool_results: Vec<String>,
    pub last_tool_results: Vec<String>,
    pub manual_compaction: Option<CancellationToken>,
    pub auto_compaction: Option<CancellationToken>,
    pub branch_summary: Option<CancellationToken>,
    pub bash: Vec<(u64, CancellationToken)>,
    pub next_bash: u64,
    /// Prompt options of the active run.
    pub run_prompt: Option<BuildSystemPromptOptions>,
    /// The failed response the next request retries (upstream `_failedResponse`).
    pub failed_response: Option<AssistantMessage>,
    /// Why routing the current request failed; its stream ends with this error.
    pub route_failure: Option<String>,
    /// A `session_before_compact` handler cancelled the running compaction.
    pub compaction_cancelled_by_extension: bool,
    /// Timestamp and text of each user message an extension sent, so `/retry` can skip them.
    pub extension_prompts: Vec<(i64, String)>,
    /// What the run's loop holds of the session projection; see [`ProjectionSync`].
    pub projection_sync: Option<ProjectionSync>,
}

/// The session as it was when the run's loop last took its projection, and the length of the
/// loop's transcript since. The loop appends each message it finalizes and the session persists
/// the same message; while nothing else changes the session, the loop's transcript is the
/// projection and need not be rebuilt and copied (upstream's projections hold the loop's own
/// message objects, which costs a pass over references).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProjectionSync {
    pub generation: u64,
    pub leaf: Option<String>,
    pub entries: usize,
    pub loop_len: usize,
}

impl ProjectionSync {
    pub fn of(session: &SessionManager, loop_len: usize) -> Self {
        Self {
            generation: session.generation(),
            leaf: session.leaf_id().map(str::to_string),
            entries: session.entry_count(),
            loop_len,
        }
    }

    /// Once the session persisted, going from `before` to `after`, a message the loop appended:
    /// still in sync if nothing else changed the session meanwhile.
    pub fn appended(self, before: &Self, after: Self) -> Option<Self> {
        let same = self.generation == before.generation && self.leaf == before.leaf && self.entries == before.entries;
        same.then(|| Self { loop_len: self.loop_len + 1, ..after })
    }
}

/// One conversation. Create it with [`create_agent_session`]; it is always held in an `Arc`.
pub struct AgentSession {
    agent: Agent,
    services: AgentSessionServices,
    session: Mutex<SessionManager>,
    listeners: Mutex<Vec<(u64, SessionListener)>>,
    next_listener: AtomicU64,
    pub(crate) state: Mutex<RunState>,
    idle: watch::Sender<bool>,
    pub(crate) tools: Mutex<tools::ToolState>,
    pub(crate) tool_authorizer: Mutex<Option<pi_agent::BeforeToolCallFn>>,
    /// The SDK `agent.beforeToolCall` of a child session, before the extension `tool_call` handlers.
    pub(crate) sdk_before_tool_call: Mutex<Option<pi_agent::BeforeToolCallFn>>,
    pub(crate) builtins: Mutex<builtins::BuiltinState>,
    pub(crate) acp_permissions: crate::acp_client::permissions::SessionPermissions,
    /// The auth-wrapped stream function, shared by session and summarization requests.
    stream_fn: StreamFn,
    model_selected: AtomicBool,
    scoped_models: Mutex<Vec<ScopedModel>>,
    agent_listener: Mutex<Option<u64>>,
    disposed: AtomicBool,
    cache_warmer: Arc<crate::cache_warmer::CacheWarmer>,
    warmer_host: Arc<cache::SessionWarmerHost>,
    pub(crate) extensions: extension_host::ExtensionState,
    run_limits: run_limits::RunLimitState,
    /// The extensions provider request hooks reach; shared with `stream_fn`.
    request_hooks: RequestHooksSlot,
    /// The login of the latest request for each provider; shared with `stream_fn`.
    request_logins: auth::RequestLogins,
    /// Files the edit and write tools changed, per prompt, for `/undo`.
    file_checkpoints: file_checkpoints::FileCheckpoints,
    /// The last [`Self::context_usage`] and what it depends on (pi-rust): native extensions read
    /// it with every event.
    context_usage_cache: Mutex<Option<(tree::UsageKey, Option<crate::compaction::ContextUsage>)>>,
    weak: Weak<AgentSession>,
}

impl AgentSession {
    /// The low-level agent. Its transcript mirrors the session projection.
    pub fn agent(&self) -> &Agent {
        &self.agent
    }

    pub fn services(&self) -> &AgentSessionServices {
        &self.services
    }

    pub fn settings(&self) -> &Arc<SettingsManager> {
        &self.services.settings
    }

    pub fn model_runtime(&self) -> &Arc<ModelRuntime> {
        &self.services.model_runtime
    }

    pub fn cwd(&self) -> &Path {
        &self.services.cwd
    }

    pub(crate) fn stream_fn(&self) -> &StreamFn {
        &self.stream_fn
    }

    /// The session tree, locked. Do not hold the guard across session calls.
    pub fn session_manager(&self) -> MutexGuard<'_, SessionManager> {
        lock(&self.session)
    }

    /// A copy of the agent state (messages, model, tools, streaming flags).
    pub fn state(&self) -> AgentState {
        self.agent.state()
    }

    /// Read part of the agent state without copying the transcript.
    pub fn with_state<R>(&self, read: impl FnOnce(&AgentState) -> R) -> R {
        let mut result = None;
        self.agent.update_state(|state| result = Some(read(state)));
        result.expect("update_state runs the closure")
    }

    /// The finalized transcript, including custom roles such as `bashExecution`.
    pub fn messages(&self) -> Vec<Message> {
        self.with_state(|state| state.messages.clone())
    }

    /// The selected model; `None` until one is chosen (for example before `/login`).
    pub fn model(&self) -> Option<Model> {
        self.model_selected.load(Ordering::Relaxed).then(|| self.with_state(|state| state.model.clone()))
    }

    pub fn thinking_level(&self) -> ThinkingLevel {
        self.with_state(|state| state.thinking_level)
    }

    pub fn session_file(&self) -> Option<PathBuf> {
        self.session_manager().file().map(Path::to_path_buf)
    }

    pub fn session_id(&self) -> String {
        self.session_manager().id().to_string()
    }

    pub fn session_name(&self) -> Option<String> {
        self.session_manager().session_name()
    }

    /// Models for cycling, from `--models` or `enabledModels`.
    pub fn scoped_models(&self) -> Vec<ScopedModel> {
        lock(&self.scoped_models).clone()
    }

    pub fn set_scoped_models(&self, scoped: Vec<ScopedModel>) {
        *lock(&self.scoped_models) = scoped;
    }

    /// Whether an agent run or its post-run continuation is active.
    pub fn is_streaming(&self) -> bool {
        lock(&self.state).run_active
    }

    /// Whether compaction or branch summarization is running.
    pub fn is_compacting(&self) -> bool {
        lock(&self.state).is_compacting()
    }

    /// Like upstream, extensions see the run as idle during `agent_settled`.
    pub(crate) fn is_idle_for_extensions(&self) -> bool {
        lock(&self.state).idle_for_extensions()
    }

    /// No agent run, `agent_settled` handler, extension prompt, compaction, branch summary, or
    /// retry is active. Unlike upstream, the `agent_settled` handlers count, so `abort()` returns
    /// after the run's last event.
    pub fn is_idle(&self) -> bool {
        lock(&self.state).idle_for_waiters()
    }

    /// Publish idleness, read under the state lock so that a stale value cannot win a race.
    pub(crate) fn notify_idle(&self) {
        let state = lock(&self.state);
        self.idle.send_replace(state.idle_for_waiters());
    }

    pub(crate) fn abort_epoch(&self) -> u64 {
        lock(&self.state).abort_epoch
    }

    pub(crate) fn runs_started(&self) -> u64 {
        lock(&self.state).runs_started
    }

    /// Wait until no extension prompt is pending; one that starts a run counts until it ends.
    pub(crate) async fn wait_for_extension_prompts(&self) {
        let mut receiver = self.idle.subscribe();
        while lock(&self.state).pending_extension_prompts > 0 {
            if receiver.changed().await.is_err() {
                return;
            }
        }
    }

    /// Wait until no compaction or branch summary runs.
    pub(crate) async fn wait_while_compacting(&self) {
        let mut receiver = self.idle.subscribe();
        while self.is_compacting() {
            if receiver.changed().await.is_err() {
                return;
            }
        }
    }

    /// Wait until the `agent_settled` handlers of the last run finished.
    pub(crate) async fn wait_while_settling(&self) {
        let mut receiver = self.idle.subscribe();
        while lock(&self.state).emitting_agent_settled {
            if receiver.changed().await.is_err() {
                return;
            }
        }
    }

    /// Wait until an aborted run has ended and any `agent_settled` handlers finished. A prompt
    /// sent meanwhile starts a new run instead of joining the one that stops (pi-rust; upstream
    /// rejects or queues it), and starts after the previous run's last event.
    pub(crate) async fn wait_for_aborted_run(&self) {
        let mut receiver = self.idle.subscribe();
        let busy = |state: &RunState| (state.run_active && state.abort_requested) || state.emitting_agent_settled;
        while busy(&lock(&self.state)) {
            if receiver.changed().await.is_err() {
                return;
            }
        }
    }

    /// Wait until the session is idle.
    pub async fn wait_for_idle(&self) {
        let mut receiver = self.idle.subscribe();
        if self.is_idle() {
            return;
        }
        let _ = receiver.wait_for(|idle| *idle).await;
    }

    /// Receive session events until [`Self::unsubscribe`]. Listeners run synchronously and
    /// must not block; they may call back into the session.
    pub fn subscribe(&self, listener: impl Fn(&AgentSessionEvent<'_>) + Send + Sync + 'static) -> u64 {
        let id = self.next_listener.fetch_add(1, Ordering::Relaxed);
        lock(&self.listeners).push((id, Arc::new(listener)));
        id
    }

    pub fn unsubscribe(&self, id: u64) {
        lock(&self.listeners).retain(|(listener, _)| *listener != id);
    }

    pub(crate) fn emit(&self, event: &AgentSessionEvent<'_>) {
        let listeners: Vec<SessionListener> =
            lock(&self.listeners).iter().map(|(_, listener)| listener.clone()).collect();
        for listener in listeners {
            listener(event);
        }
    }

    pub(crate) fn emit_entry(&self, entry_id: &str) {
        let entry =
            self.session_manager().get_entry(entry_id).map(|entry| serde_json::Value::Object(entry.raw().clone()));
        if let Some(entry) = entry {
            self.emit(&AgentSessionEvent::EntryAppended { entry });
        }
    }

    /// Set the agent transcript from the session projection (upstream `refreshContext`).
    pub fn refresh_context(&self) {
        let messages = self.session_manager().build_session_context().messages;
        self.agent.update_state(|state| state.messages = messages);
    }

    /// Abort all work, detach from the agent, and drop every listener.
    pub fn dispose(&self) {
        if self.disposed.swap(true, Ordering::SeqCst) {
            return;
        }
        self.request_abort();
        self.abort_bash();
        self.cache_warmer.cancel();
        if let Some(manager) = self.stop_mcp()
            && let Ok(handle) = tokio::runtime::Handle::try_current()
        {
            handle.spawn(async move { manager.shutdown().await });
        }
        if let Some(id) = lock(&self.agent_listener).take() {
            self.agent.unsubscribe(id);
        }
        lock(&self.listeners).clear();
        pi_ai::session_resources::cleanup_session_resources(Some(&self.session_id()));
    }

    /// Stop the active run, retry, compaction, and branch summary without waiting.
    pub fn request_abort(&self) {
        {
            let mut state = lock(&self.state);
            if state.run_active {
                state.abort_requested = true;
            }
            state.abort_epoch += 1;
        }
        // Wakes the waits that watch for aborts, such as running `agent_settled` handlers.
        self.notify_idle();
        self.abort_retry();
        self.abort_compaction();
        self.abort_branch_summary();
        self.agent.abort();
    }

    /// Stop the current operation and wait until the session is idle.
    pub async fn abort(&self) {
        self.request_abort();
        self.wait_for_idle().await;
    }

    /// Text of the last assistant reply. Messages without text from a turn that did not end
    /// normally (aborted, failed, or only calling tools) are skipped.
    pub fn last_assistant_text(&self) -> Option<String> {
        self.with_state(|state| {
            let last = state.messages.iter().rev().find_map(|message| match message {
                Message::Assistant(assistant)
                    if assistant.stop_reason == pi_ai::StopReason::Stop
                        || assistant
                            .content
                            .iter()
                            .any(|block| block.as_text().is_some_and(|text| !text.trim().is_empty())) =>
                {
                    Some(assistant)
                }
                _ => None,
            })?;
            let text: String = last.content.iter().filter_map(pi_ai::ContentBlock::as_text).collect();
            let text = text.trim().to_string();
            (!text.is_empty()).then_some(text)
        })
    }
}

impl Drop for AgentSession {
    fn drop(&mut self) {
        if let Some(id) = lock(&self.agent_listener).take() {
            self.agent.unsubscribe(id);
        }
    }
}
