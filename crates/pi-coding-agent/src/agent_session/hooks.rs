//! Agent hooks of a session (upstream `_installAgentRequestProjection`,
//! `_installAgentNextTurnRefresh`, and `_afterToolCall`): every request uses the session
//! projection, turns compact and declare prompt changes in between, and tool images are resized.

use std::sync::{Arc, Weak};

use futures::FutureExt;
use pi_agent::transcript::hide_tool_declarations;
use pi_agent::{
    AfterToolCallFn, AgentContext, AgentHooks, AgentLoopTurnUpdate, AgentTurnDecision, BeforeToolCall,
    BeforeToolCallFn, BeforeToolCallResult, CallableToolsFn, FinishTurnFn, PrepareNextTurnFn, PrepareRequestFn,
    TransformContextFn,
};
use pi_ai::Message;

use super::{AgentSession, lock};
use crate::images::{ProcessImageOptions, block_images, normalize_tool_result_images};
use crate::settings::SettingsManager;

impl AgentSession {
    /// The request context: the session projection with the active tools.
    pub(crate) fn projected_context(&self) -> AgentContext {
        let messages = self.session_manager().build_session_context().messages;
        let tools = self.with_state(|state| state.tools.clone());
        AgentContext { system_prompt: None, messages, tools }
    }

    /// [`Self::projected_context`], or `None` when the loop's `current` context already is it:
    /// since the loop last took a projection, the session only persisted the messages the loop
    /// appended (see [`super::ProjectionSync`]), and the loop has the session's tools.
    pub(crate) fn projected_context_unless(&self, current: &AgentContext) -> Option<AgentContext> {
        let tools = self.with_state(|state| state.tools.clone());
        let same_tools = tools.len() == current.tools.len()
            && tools.iter().zip(&current.tools).all(|(tool, current)| Arc::ptr_eq(tool, current));
        let now = super::ProjectionSync::of(&self.session_manager(), current.messages.len());
        if same_tools && current.system_prompt.is_none() && lock(&self.state).projection_sync.as_ref() == Some(&now) {
            debug_assert!(
                self.session_manager().session_context_is(&current.messages),
                "the loop's transcript is the session projection"
            );
            return None;
        }
        let (sync, messages) = {
            let session = self.session_manager();
            let messages = session.build_session_context().messages;
            (super::ProjectionSync::of(&session, messages.len()), messages)
        };
        lock(&self.state).projection_sync = Some(sync);
        Some(AgentContext { system_prompt: None, messages, tools })
    }

    /// Between turns of one run: compact when the threshold is crossed, then declare prompt
    /// and tool changes made during the run in a system message before the next request.
    async fn prepare_next_turn(&self, current: &AgentContext) -> AgentLoopTurnUpdate {
        self.compact_before_next_response().await;
        self.mcp_turn_start().await;
        let options = self.effective_prompt_options();
        self.refresh_loadout_hooks(&options.selected_tools).await;
        let context = self.projected_context_unless(current);
        let messages = context.as_ref().map_or(&current.messages, |context| &context.messages);
        let update = self.prepare_prompt_and_tool_loadout(&options, messages);
        let (model, thinking_level) = self.with_state(|state| (state.model.clone(), state.thinking_level));
        AgentLoopTurnUpdate {
            context,
            messages: update.map(Message::System).into_iter().collect(),
            model: Some(model),
            thinking_level: Some(thinking_level),
        }
    }

    /// Resize oversized images in tool results per `images.autoResize`.
    fn normalize_tool_images(&self, content: &[pi_ai::ContentBlock]) -> Option<Vec<pi_ai::ContentBlock>> {
        let auto_resize = self.settings().image_auto_resize();
        let options = match self.limits_model() {
            Some(model) => ProcessImageOptions::for_model(&model, auto_resize),
            None => ProcessImageOptions { auto_resize, ..ProcessImageOptions::default() },
        };
        normalize_tool_result_images(content, &options)
    }
}

fn prepare_request_hook(weak: Weak<AgentSession>) -> PrepareRequestFn {
    Arc::new(move |request, cancel| {
        let weak = weak.clone();
        async move {
            let session = weak.upgrade()?;
            Some(session.prepare_request_update(request.context, cancel).await)
        }
        .boxed()
    })
}

fn prepare_next_turn_hook(weak: Weak<AgentSession>) -> PrepareNextTurnFn {
    Arc::new(move |turn, cancel| {
        let weak = weak.clone();
        async move {
            let session = weak.upgrade()?;
            if cancel.is_cancelled() {
                return None;
            }
            Some(session.prepare_next_turn(turn.context).await)
        }
        .boxed()
    })
}

/// `tool_result` handlers, then image normalization of the final content.
pub(super) fn after_tool_call_hook(weak: Weak<AgentSession>) -> AfterToolCallFn {
    Arc::new(move |call, _cancel| {
        let weak = weak.clone();
        async move {
            let session = weak.upgrade()?;
            let hooked = session.extension_tool_result(&call).await;
            let content = hooked.as_ref().and_then(|hooked| hooked.content.as_deref()).unwrap_or(&call.result.content);
            let Some(normalized) = session.normalize_tool_images(content) else { return hooked };
            let mut result = hooked.unwrap_or_default();
            result.content = Some(normalized);
            Some(result)
        }
        .boxed()
    })
}

/// `turn_end` boundary handlers decide whether the run continues (upstream `finishTurn`).
fn finish_turn_hook(weak: Weak<AgentSession>) -> FinishTurnFn {
    Arc::new(move |turn, _cancel| {
        let weak = weak.clone();
        async move {
            let session = weak.upgrade()?;
            let continued = session.finish_turn_boundary(turn.message, turn.tool_results).await;
            continued.then_some(AgentTurnDecision::Continue)
        }
        .boxed()
    })
}

/// Nested calls resolve against the callable tools: the active `direct` tools and every
/// `codemode` or `deferred` tool.
fn callable_tools_hook(weak: Weak<AgentSession>) -> CallableToolsFn {
    Arc::new(move || {
        weak.upgrade()
            .map(|session| session.with_tool_registry(|registry| registry.callable_tools()))
            .unwrap_or_default()
    })
}

/// The request's messages: extension `context` handlers, the declarations `prepare_loadout`
/// hooks hide (upstream `_installHiddenDeclarationsProjection`), and a forced system prompt apply
/// to the transcript, which then becomes provider messages (upstream's `convertToLlm`).
/// Converting here, where the messages are owned, moves them; a `convert_to_llm` hook would copy
/// each one again.
fn transform_context_hook(weak: Weak<AgentSession>, settings: Arc<SettingsManager>) -> TransformContextFn {
    Arc::new(move |messages, _cancel| {
        let (weak, settings) = (weak.clone(), settings.clone());
        async move {
            let messages = match weak.upgrade() {
                Some(session) => {
                    let messages = session.extension_context(messages).await;
                    let messages = hide_tool_declarations(messages, &session.hidden_declarations());
                    let run = lock(&session.state).run_prompt.as_ref().and_then(|run| run.force_system_prompt.clone());
                    match run {
                        Some(forced) => force_system_prompt(messages, forced),
                        None => messages,
                    }
                }
                None => messages,
            };
            let converted = crate::messages::convert_to_llm_owned(messages);
            if settings.block_images() { block_images(converted) } else { converted }
        }
        .boxed()
    })
}

/// A `before_agent_start` handler's `systemPrompt` as the request's only system message, with
/// the current tool declarations; the transcript keeps its sections (upstream
/// `_installAgentForcedPromptProjection`).
fn force_system_prompt(messages: Vec<Message>, forced: String) -> Vec<Message> {
    let current = pi_ai::transcript::current_system_message(&messages);
    let head = pi_ai::SystemMessage {
        content: pi_ai::UserContent::Text(forced),
        sections: None,
        tools_added: current.as_ref().and_then(|current| current.tools_added.clone()),
        tools_removed: None,
        timestamp: current.as_ref().map_or_else(pi_ai::now_ms, |current| current.timestamp),
    };
    let rest = messages.into_iter().filter(|message| !matches!(message, Message::System(_)));
    std::iter::once(Message::System(head)).chain(rest).collect()
}

/// The SDK `agent.beforeToolCall` decides a call first; nested calls skip it, as upstream.
/// A call then waits for the MCP servers it needs (upstream MCP `tool_call` handler).
/// Extension `tool_call` handlers run after the wait and may block or edit the call.
pub(super) fn before_tool_call_hook(weak: Weak<AgentSession>) -> BeforeToolCallFn {
    Arc::new(move |call, cancel| {
        let weak = weak.clone();
        async move {
            let session = weak.upgrade()?;
            let gate = lock(&session.sdk_before_tool_call).clone().filter(|_| call.parent_tool_call_id.is_none());
            let gated = match gate {
                Some(gate) => gate(BeforeToolCall { ..call }, cancel.clone()).await,
                None => None,
            };
            if gated.as_ref().is_some_and(|gated| gated.block) {
                return gated;
            }
            let gated_args = gated.and_then(|gated| gated.args);
            let call = BeforeToolCall { args: gated_args.as_ref().unwrap_or(call.args), ..call };
            // Arguments the gate changed apply when later hooks leave them.
            let edited = |result: Option<BeforeToolCallResult>| match (&gated_args, result) {
                (Some(args), None) => Some(BeforeToolCallResult { args: Some(args.clone()), ..Default::default() }),
                (Some(args), Some(mut result)) if result.args.is_none() => {
                    result.args = Some(args.clone());
                    Some(result)
                }
                (_, result) => result,
            };
            if let Some(manager) = session.mcp_manager() {
                let name = &call.tool_call.name;
                // Outside the tools lock: an extension's `reachesTools` runs JavaScript.
                let reach = session.tool(name).and_then(|tool| tool.reaches_tools(call.args));
                manager.wait_for_tool_call(name, reach.as_ref(), &cancel).await;
            }
            let (result, blocker) = session.extension_tool_call(&call).await;
            if let Some(blocked) = result.as_ref().filter(|result| result.block) {
                let reason = blocked.reason.as_deref();
                let input = blocked.args.as_ref().unwrap_or(call.args);
                session.emit_tool_call_blocked(&call, input, reason, "extension", blocker.as_deref());
                return result;
            }
            let authorize = lock(&session.tool_authorizer).clone();
            if let Some(authorize) = authorize {
                let args = result.as_ref().and_then(|result| result.args.as_ref()).unwrap_or(call.args);
                let checked = BeforeToolCall { args, ..call };
                if let Some(denied) = authorize(checked, cancel).await {
                    if denied.block {
                        session.emit_tool_call_blocked(&call, args, denied.reason.as_deref(), "permission", None);
                    }
                    return edited(Some(denied));
                }
            }
            edited(result)
        }
        .boxed()
    })
}

/// The error text of the model's call of a tool the turn does not have: the first answer of the active tools'
/// `direct_call_error`, with the loadout as it is now. `None`: the loop's `Tool <name> not found`.
fn missing_tool_error_hook(weak: Weak<AgentSession>) -> pi_agent::MissingToolErrorFn {
    Arc::new(move |call: &pi_ai::ToolCall| {
        let session = weak.upgrade()?;
        // Outside the lock: an extension's hook may call `pi.getAllTools()`.
        let loadout = {
            let tools = lock(&session.tools);
            tools.loadout_for(&tools.registry.active_names())
        };
        loadout.declared.iter().find_map(|tool| tool.direct_call_error(&call.name, &loadout))
    })
}

impl AgentSession {
    /// Install the session's hooks on its agent; `stream_fn` already resolves auth per request.
    pub(crate) fn install_hooks(&self) {
        let weak = self.weak.clone();
        self.agent.set_hooks(AgentHooks {
            stream_fn: Some(AgentSession::loop_stream_fn(weak.clone())),
            // The context transform converts the messages it owns.
            convert_to_llm: None,
            prepare_request: Some(prepare_request_hook(weak.clone())),
            prepare_next_turn: Some(prepare_next_turn_hook(weak.clone())),
            before_tool_call: Some(before_tool_call_hook(weak.clone())),
            after_tool_call: Some(after_tool_call_hook(weak.clone())),
            missing_tool_error: Some(missing_tool_error_hook(weak.clone())),
            transform_context: Some(transform_context_hook(weak.clone(), self.settings().clone())),
            callable_tools: Some(callable_tools_hook(weak.clone())),
            finish_turn: Some(finish_turn_hook(weak.clone())),
            on_event: Some(super::extension_hooks::agent_event_hook(weak)),
            session_id: Some(self.session_id()),
            ..AgentHooks::default()
        });
    }
}
