//! ACP agents (Kiro CLI, Amp, and agents of the ACP registry) as a provider. pi starts the agent
//! over stdio and streams its session into one assistant message; the agent runs its own tools.

mod activity;
mod auth;
mod exchange;
mod setup;
mod steering;
mod vendor;
pub use steering::{steer, steer_with};
pub use vendor::{command, command_available, supports_command};
mod checkpoints;
mod client;
pub(crate) mod connection;
mod history;
mod host;
mod initial;
pub use history::{RemoteSession, delete_session, fork_session, import_session, list_sessions};
mod mcp;
pub(crate) mod process;
mod prompt;
mod proxy;
mod render;
mod session;
mod terminal;
mod turn;
mod updates;

use self::turn::drive;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

pub use self::auth::{AuthMethod, TerminalLogin, auth_methods, auth_methods_of, auth_status, authenticate, logout};
pub use self::host::{
    AcpHost, AgentCommand, AgentLaunch, Choice, FileChange, McpProxy, PermissionRequest, PlanEntry, PriorFile,
    ProxyTool, Selector, SessionInfo, SessionOptions, agent, set_agents, set_host,
};
pub(crate) use self::session::selectors as session_selectors;
use self::session::{Runtime, Shared, is_current, slot, take_slots};
use crate::registry::{ApiProvider, StreamOptions};
use crate::simple_options::{MappedLevel, mapped_thinking_level};
use crate::stream::{AssistantMessageEventStream, MessageBuilder, event_channel};
use crate::types::{Context, Message, Model, StopReason};

pub const API: &str = "acp";
/// The model ID that keeps the model the agent chose.
pub const DEFAULT_MODEL: &str = "default";
const ABORTED: &str = "Request was aborted";

/// Selector values per `(provider, pi session)` that wait for the session to start.
type Pending = HashMap<(String, String), Vec<(String, String)>>;
static PENDING: LazyLock<Mutex<Pending>> = LazyLock::new(Mutex::default);

pub struct Acp;

impl ApiProvider for Acp {
    fn stream(&self, model: &Model, context: &Context, options: StreamOptions) -> AssistantMessageEventStream {
        let (sender, stream) = event_channel();
        let (model, context) = (model.clone(), context.clone());
        tokio::spawn(async move {
            let mut out = MessageBuilder::new(&model, sender);
            match run(&mut out, &model, &context, &options).await {
                Ok(reason) => out.finish(reason),
                Err(_) if options.cancel.is_cancelled() => out.fail(StopReason::Aborted, ABORTED),
                Err(error) => out.fail(StopReason::Error, error),
            }
        });
        stream
    }
}

/// The selectors of the live session of `provider` in `pi_session`. `None` when no session runs
/// or a turn holds it.
pub fn session_info(provider: &str, pi_session: &str) -> Option<SessionInfo> {
    let shared = slot(provider, pi_session);
    let guard = shared.try_lock().ok()?;
    guard.as_ref().map(Runtime::info)
}

/// Sets a mode or another selector. Without a live session, the value applies when one starts.
pub async fn set_session_option(provider: &str, pi_session: &str, id: &str, value: &str) -> Result<(), String> {
    let shared = slot(provider, pi_session);
    let mut guard = shared.try_lock().map_err(|_| "Wait until the agent turn ends".to_string())?;
    match guard.as_mut() {
        Some(runtime) => runtime.set(id, value).await,
        None => {
            let mut pending = PENDING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let values = pending.entry((provider.to_string(), pi_session.to_string())).or_default();
            values.retain(|(known, _)| known != id);
            values.push((id.to_string(), value.to_string()));
            Ok(())
        }
    }
}

/// Starts the agent session of `pi_session` without a prompt, so its models, modes, and thinking
/// levels are known before the first turn, which then reuses the session. Waits for a running start or turn.
pub async fn open_session(provider: &str, pi_session: &str) -> Result<SessionInfo, String> {
    let agent = agent(provider).ok_or_else(|| format!("No ACP agent is set up for {provider}. Run /acp."))?;
    let live = !pi_session.is_empty() && host::host().is_none_or(|host| host.live_session(pi_session));
    if !live {
        return Err(format!("{pi_session} is not a live pi session"));
    }
    open_in(&agent, pi_session, slot(&agent.provider, pi_session)).await
}

/// Opens the session in `shared`. A `close_session` while this open waited for the slot removed it,
/// so the open fails and starts no agent; a later open gets a new slot.
async fn open_in(agent: &AgentLaunch, pi_session: &str, shared: Shared) -> Result<SessionInfo, String> {
    let mut guard = shared.lock().await;
    if !is_current(&agent.provider, pi_session, &shared) {
        return Err(format!("The {} session of {pi_session} was closed", agent.name));
    }
    let stale =
        guard.as_ref().is_some_and(|runtime| runtime.connection.closed_reason().is_some() || runtime.agent != *agent);
    if stale && let Some(mut old) = guard.take() {
        old.shutdown().await;
    }
    if guard.is_none() {
        *guard = Some(start_live(agent, pi_session).await?);
    }
    Ok(guard.as_ref().expect("started above").info())
}

/// A logout must not leave the selected agent running with its old credentials.
pub async fn close_provider(provider: &str, pi_session: &str) {
    let shared = slot(provider, pi_session);
    let mut guard = shared.lock().await;
    if let Some(mut runtime) = guard.take() {
        runtime.shutdown().await;
    }
}

/// Stops the agents of `pi_session` with their process groups, and drops the values waiting for
/// a session; a running turn ends first. Other pi sessions keep theirs.
pub async fn close_session(pi_session: &str) {
    PENDING.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).retain(|(_, session), _| session != pi_session);
    for shared in take_slots(pi_session) {
        let runtime = shared.lock().await.take();
        if let Some(mut runtime) = runtime {
            runtime.shutdown().await;
        }
    }
}

/// The live session of `pi_session`: `session/load` or `session/new`, the replay dropped, the
/// values set before it started applied, and the host told.
async fn start_live(agent: &AgentLaunch, pi_session: &str) -> Result<Runtime, String> {
    let cwd = match host::host().and_then(|host| host.session_cwd(pi_session)) {
        Some(cwd) => cwd,
        None => std::env::current_dir().map_err(|error| format!("Cannot read the working directory: {error}"))?,
    };
    let mut runtime = Runtime::start(agent.clone(), cwd, pi_session, false).await?;
    let key = (agent.provider.clone(), pi_session.to_string());
    let pending = PENDING.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&key);
    for (id, value) in pending.unwrap_or_default() {
        runtime.set(&id, &value).await?;
    }
    runtime.report();
    Ok(runtime)
}

async fn run(
    out: &mut MessageBuilder,
    model: &Model,
    context: &Context,
    options: &StreamOptions,
) -> Result<StopReason, String> {
    let agent =
        agent(&model.provider).ok_or_else(|| format!("No ACP agent is set up for {}. Run /acp.", model.provider))?;
    let live = options.session_id.as_deref().is_some_and(|id| host::host().is_none_or(|host| host.live_session(id)));
    let Some(pi_session) = options.session_id.as_deref().filter(|_| live) else {
        return one_shot(out, agent, model, context, options).await;
    };
    let shared = slot(&agent.provider, pi_session);
    let mut guard = options.cancel.run_until_cancelled(shared.lock()).await.ok_or(ABORTED)?;
    if !session::is_current(&agent.provider, pi_session, &shared) {
        return Err(format!("The {} session of {pi_session} was closed", agent.name));
    }
    let messages = &context.messages;
    if let Some(runtime) = guard.as_mut()
        && let Some(index) = last_reply(messages, &agent.provider, runtime.last_reply)
    {
        runtime.seen = index + 1;
    }
    let current = host::host().map(|h| h.session_options(&agent.provider, pi_session)).unwrap_or_default();
    let stale = guard.as_ref().is_some_and(|runtime| {
        runtime.connection.closed_reason().is_some()
            || runtime.seen > messages.len()
            || runtime.agent != agent
            || runtime.options.config != current.config
    });
    let setup = async {
        if stale && let Some(mut old) = guard.take() {
            old.shutdown().await;
        }
        if guard.is_none() {
            *guard = Some(start_live(&agent, pi_session).await?);
        }
        let runtime = guard.as_mut().expect("started above");
        if std::mem::take(&mut runtime.resumed) {
            runtime.seen = prompt::resumed_boundary(messages, &agent.provider);
        }
        if let Some(proxy) = &runtime.proxy {
            proxy.refresh(pi_session).await;
        }
        prepare(runtime, model, options).await
    };
    let Some(ready) = options.cancel.run_until_cancelled(setup).await else {
        // A half-applied control request cannot safely share the next prompt's connection.
        guard.take();
        return Err(ABORTED.into());
    };
    ready?;
    let runtime = guard.as_mut().expect("started above");
    let inputs = host::host().and_then(|h| h.prompt_input_count(pi_session));
    let mut blocks = prompt::build(messages, runtime.seen, inputs, runtime.capabilities, &runtime.client.cwd);
    if let Some(extra) = runtime.turn_instructions(&current) {
        blocks.insert(
            0,
            serde_json::json!({"type":"text","text":format!("# Instructions for this turn only\n\n{extra}")}),
        );
    }
    out.start();
    for notice in std::mem::take(&mut runtime.notices) {
        out.text_delta(&format!("> {notice}\n\n"));
    }
    turn::hook(runtime, true).await;
    let result = drive(out, runtime, blocks, &model.cost, &options.cancel).await;
    turn::hook(runtime, false).await;
    if runtime.process.is_stopped() {
        guard.take();
        return result;
    }
    runtime.seen = messages.len();
    runtime.last_reply = Some(out.message().timestamp);
    runtime.report();
    result
}

/// The index of the reply with `timestamp` that this agent wrote, also after compaction.
fn last_reply(messages: &[Message], provider: &str, timestamp: Option<i64>) -> Option<usize> {
    let timestamp = timestamp?;
    messages.iter().rposition(|message| {
        matches!(message, Message::Assistant(reply)
            if reply.api == API && reply.provider == provider && reply.timestamp == timestamp)
    })
}

/// Selects the model and thinking level of the request.
async fn prepare(runtime: &mut Runtime, model: &Model, options: &StreamOptions) -> Result<(), String> {
    if model.id != DEFAULT_MODEL {
        runtime.set("model", &model.id).await?;
    }
    runtime.pi_model = model.id.clone();
    let Some(thought) = runtime.selectors.iter().find(|selector| selector.category == "thought_level") else {
        return Ok(());
    };
    let Some(level) = options.reasoning else { return Ok(()) };
    let value = match mapped_thinking_level(model, level) {
        MappedLevel::Value(value) => value.to_string(),
        MappedLevel::Default => level.as_str().to_string(),
        MappedLevel::Unsupported => return Ok(()),
    };
    if thought.choices.iter().any(|choice| choice.id == value) {
        let id = thought.id.clone();
        runtime.set(&id, &value).await?;
    }
    Ok(())
}

/// A request outside a live pi session, such as a compaction summary: a new read-only session
/// of its own, whose process ends with the reply.
async fn one_shot(
    out: &mut MessageBuilder,
    agent: AgentLaunch,
    model: &Model,
    context: &Context,
    options: &StreamOptions,
) -> Result<StopReason, String> {
    let cwd = std::env::current_dir().map_err(|error| format!("Cannot read the working directory: {error}"))?;
    let pi_session = options.session_id.clone().unwrap_or_default();
    let start = Runtime::start(agent, cwd, &pi_session, true);
    let mut runtime = options.cancel.run_until_cancelled(start).await.ok_or(ABORTED)??;
    let result = async {
        options.cancel.run_until_cancelled(prepare(&mut runtime, model, options)).await.ok_or(ABORTED)??;
        let blocks = prompt::one_shot(context, runtime.capabilities, &runtime.client.cwd);
        out.start();
        drive(out, &mut runtime, blocks, &model.cost, &options.cancel).await
    }
    .await;
    if !runtime.process.is_stopped() {
        runtime.shutdown().await;
    }
    result
}

#[cfg(test)]
mod open_tests;
