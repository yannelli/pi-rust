//! Agent loop events and hooks for extensions (upstream `_emitExtensionEvent`, `_beforeToolCall`,
//! `_afterToolCall`, `transformContext`, the turn boundary hooks, and the provider request hooks
//! of `sdk.ts`).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock, Weak};

use futures::FutureExt;
use futures::future::BoxFuture;
use pi_agent::{
    AfterToolCall, AfterToolCallResult, AgentEvent, AgentEventHookFn, BeforeToolCall, BeforeToolCallResult,
};
use pi_ai::{
    AssistantMessage, AssistantMessageEvent, ContentBlock, Message, Model, StopReason, StreamOptions, ToolResultMessage,
};
use serde_json::{Value, json};

use super::{AgentSession, lock};
use crate::extensions::ExtensionRunner;

/// Extension hooks around provider requests, shared with the session's stream function.
pub type RequestHooksSlot = Arc<RwLock<Option<Weak<ExtensionRunner>>>>;

fn slot_runner(slot: &RequestHooksSlot) -> Option<Arc<ExtensionRunner>> {
    slot.read().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref().and_then(Weak::upgrade)
}

/// pi-rust `before_provider_auth`: the account whose stored credential a request for `model` uses,
/// when a handler names one other than the model's provider. pi checks that it is a login of it.
pub(crate) async fn request_account(slot: &RequestHooksSlot, model: &Model) -> Option<String> {
    let runner = slot_runner(slot).filter(|runner| runner.has_handlers("before_provider_auth"))?;
    let event = json!({ "provider": model.provider, "model": { "provider": model.provider, "id": model.id, "api": model.api } });
    let result = runner.call_json("emitBeforeProviderAuth", vec![event]).await.ok()?;
    let account = result["authProvider"].as_str()?;
    (!account.is_empty() && account != model.provider).then(|| account.to_string())
}

/// `before_provider_headers` over the session, configured, and request headers in `options`.
/// Identity headers are added later by the provider, so handlers do not see them.
pub(crate) async fn apply_header_hooks(slot: &RequestHooksSlot, options: &mut StreamOptions) {
    let Some(runner) = slot_runner(slot).filter(|runner| runner.has_handlers("before_provider_headers")) else {
        return;
    };
    let headers = crate::extensions::convert::headers_to_json(&options.headers, &options.suppressed_headers);
    if let Ok(changed) = runner.call_json("emitBeforeProviderHeaders", vec![headers]).await {
        let (headers, suppressed) = crate::extensions::convert::headers_from_json(&changed);
        options.headers = headers;
        options.suppressed_headers = suppressed;
    }
}

/// Payload, response, and stream event observers for one request.
/// Response and stream events waiting for their handlers, in arrival order.
pub(crate) struct ObserverQueue {
    sender: tokio::sync::mpsc::UnboundedSender<Value>,
    pending: AtomicUsize,
    idle: tokio::sync::Notify,
}

impl ObserverQueue {
    fn start(runner: Arc<ExtensionRunner>) -> Arc<Self> {
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel::<Value>();
        let queue = Arc::new(Self { sender, pending: AtomicUsize::new(0), idle: tokio::sync::Notify::new() });
        let weak = Arc::downgrade(&queue);
        tokio::spawn(async move {
            while let Some(event) = receiver.recv().await {
                runner.emit(event).await;
                let Some(queue) = weak.upgrade() else { break };
                queue.done();
            }
        });
        queue
    }

    fn push(&self, event: Value) {
        self.pending.fetch_add(1, Ordering::SeqCst);
        if self.sender.send(event).is_err() {
            self.done();
        }
    }

    fn done(&self) {
        if self.pending.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.idle.notify_waiters();
        }
    }

    /// Wait until every queued event reached its handlers, as upstream awaits each emit.
    pub(crate) async fn settled(&self) {
        loop {
            let notified = self.idle.notified();
            if self.pending.load(Ordering::SeqCst) == 0 {
                return;
            }
            notified.await;
        }
    }
}

/// Payload, response, and stream event observers for one request. The returned queue holds the
/// response and stream events; await [`ObserverQueue::settled`] before passing an event on.
pub(crate) fn install_request_observers(
    slot: &RequestHooksSlot,
    options: &mut StreamOptions,
) -> Option<Arc<ObserverQueue>> {
    let runner = slot_runner(slot)?;
    if runner.has_handlers("before_provider_request") {
        let weak = Arc::downgrade(&runner);
        // Awaited like upstream's `onPayload`: no time limit, and no thread blocks on it.
        options.on_payload = Some(Arc::new(move |payload: &Value, _model: &Model| {
            let (weak, payload) = (weak.clone(), payload.clone());
            Box::pin(async move {
                let runner = weak.upgrade()?;
                let changed = runner.call_json("emitBeforeProviderRequest", vec![payload.clone()]).await.ok()?;
                (changed != payload).then_some(changed)
            })
        }));
    }
    let wants_response = runner.has_handlers("after_provider_response");
    let wants_stream = runner.has_handlers("provider_stream_event");
    if !wants_response && !wants_stream {
        return None;
    }
    // One ordered queue, so handlers see the response before its stream events.
    let queue = ObserverQueue::start(runner);
    if wants_response {
        let queue = queue.clone();
        options.on_response = Some(Arc::new(move |response: &pi_ai::ProviderResponse, _model: &Model| {
            queue.push(
                json!({"type": "after_provider_response", "status": response.status, "headers": response.headers}),
            );
        }));
    }
    if wants_stream {
        let queue = queue.clone();
        options.on_provider_stream_event = Some(Arc::new(move |data: &Value, model: &Model| {
            queue.push(json!({
                "type": "provider_stream_event",
                "data": data,
                "provider": model.provider,
                "api": model.api,
                "model": model.id,
            }));
        }));
    }
    Some(queue)
}

fn outcome(message: &AssistantMessage) -> &'static str {
    match message.stop_reason {
        StopReason::Aborted => "aborted",
        StopReason::Error => "error",
        _ => "completed",
    }
}

/// The fields of `message` around its content, as JSON.
fn content_free_json(message: &AssistantMessage) -> Value {
    let mut meta = serde_json::to_value(message.without_content()).unwrap_or_default();
    if let Some(fields) = meta.as_object_mut() {
        fields.remove("content");
    }
    meta
}

impl AgentSession {
    pub(crate) fn install_request_hooks(&self, runner: &Arc<ExtensionRunner>) {
        *self.request_hooks.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Arc::downgrade(runner));
    }

    /// Live steering can overlap the loop. Keep its reserved entry ID with its own message.
    pub(super) async fn extension_message_end(&self, message: &Message) -> (Option<String>, Option<Message>) {
        let Some(runner) = self.extension_runner().filter(|r| r.has_handlers("message_end")) else {
            return (None, None);
        };
        let entry_id = (!matches!(message, Message::Custom(_))).then(|| self.session_manager().new_entry_id());
        let event = json!({"type": "message_end", "message": message});
        let replaced = runner
            .call_json("emitMessageEnd", vec![event, json!(entry_id)])
            .await
            .ok()
            .and_then(crate::extensions::convert::message_from_json);
        (entry_id, replaced)
    }

    /// Loop events in upstream extension form; `message_end` handlers may replace the message.
    pub(super) async fn emit_agent_event(&self, event: AgentEvent) -> Option<Message> {
        let runner = self.extension_runner()?;
        // Only these events change state here; skip the JSON of the others when nothing listens.
        let stateful =
            matches!(event, AgentEvent::AgentStart | AgentEvent::TurnEnd { .. } | AgentEvent::MessageEnd { .. });
        if !stateful && !runner.has_handlers(super::events::agent_event_kind(&event)) {
            // Updates nobody saw leave the runtime's copy behind.
            if matches!(event, AgentEvent::MessageUpdate { .. }) {
                self.extensions.mirrored_run.store(0, Ordering::SeqCst);
            }
            return None;
        }
        let state = &self.extensions;
        let event = match event {
            AgentEvent::AgentStart => {
                state.turn_index.store(0, Ordering::SeqCst);
                json!({"type": "agent_start"})
            }
            AgentEvent::AgentEnd { messages } => json!({"type": "agent_end", "messages": messages}),
            AgentEvent::TurnStart => json!({
                "type": "turn_start",
                "turnIndex": state.turn_index.load(Ordering::SeqCst),
                "timestamp": pi_ai::now_ms(),
            }),
            AgentEvent::TurnEnd { message, tool_results } => {
                if let Message::Assistant(assistant) = &message {
                    let dispatched = {
                        let mut dispatched = lock(&state.dispatched);
                        let index = dispatched.iter().position(|stamp| *stamp == assistant.timestamp);
                        index.map(|index| dispatched.remove(index)).is_some()
                    };
                    if !dispatched {
                        self.dispatch_turn_end(&runner, assistant, &tool_results).await;
                    }
                }
                state.turn_index.fetch_add(1, Ordering::SeqCst);
                return None;
            }
            AgentEvent::MessageStart { message } => json!({"type": "message_start", "message": message}),
            AgentEvent::MessageUpdate { message, assistant_message_event } => {
                self.emit_message_update(&runner, &message, &assistant_message_event).await;
                return None;
            }
            AgentEvent::MessageEnd { message } => {
                let (entry_id, replaced) = self.extension_message_end(&message).await;
                *lock(&state.message_entry_id) = entry_id;
                return replaced;
            }
            AgentEvent::ToolExecutionStart { tool_call_id, tool_name, args, .. } => json!({
                "type": "tool_execution_start",
                "toolCallId": tool_call_id,
                "toolName": tool_name,
                "args": args,
            }),
            AgentEvent::ToolExecutionUpdate { tool_call_id, tool_name, args, partial_result, .. } => json!({
                "type": "tool_execution_update",
                "toolCallId": tool_call_id,
                "toolName": tool_name,
                "args": args,
                "partialResult": partial_result,
            }),
            AgentEvent::ToolExecutionEnd { tool_call_id, tool_name, result, is_error, duration_ms, .. } => {
                let mut event = json!({
                    "type": "tool_execution_end",
                    "toolCallId": tool_call_id,
                    "toolName": tool_name,
                    "result": result,
                    "isError": is_error,
                });
                if let Some(duration) = duration_ms {
                    event["durationMs"] = json!(duration);
                }
                event
            }
        };
        runner.emit(event).await;
        None
    }

    /// `message_update` handlers see one live copy of the streaming message in the runtime, as
    /// upstream's see the provider's own partial. Within a run of deltas the runtime gets the
    /// delta, and the fields around the content only when they changed; otherwise, and when it
    /// has no copy, the message.
    async fn emit_message_update(&self, runner: &ExtensionRunner, message: &Message, event: &AssistantMessageEvent) {
        let Message::Assistant(assistant) = message else { return };
        let mirrored = &self.extensions.mirrored_run;
        let run = event.partial().and_then(pi_ai::Partial::delta_run).unwrap_or(0);
        let delta = match event {
            AssistantMessageEvent::TextDelta { content_index, delta, .. } => {
                Some(("text_delta", *content_index, delta))
            }
            AssistantMessageEvent::ThinkingDelta { content_index, delta, .. } => {
                Some(("thinking_delta", *content_index, delta))
            }
            AssistantMessageEvent::ToolcallDelta { content_index, delta, .. } => {
                Some(("toolcall_delta", *content_index, delta))
            }
            _ => None,
        };
        for _ in 0..2 {
            let result = match delta {
                Some((kind, index, text)) if run != 0 && mirrored.load(Ordering::SeqCst) == run => {
                    let meta = {
                        let mut sent = lock(&self.extensions.sent_meta);
                        match sent.as_ref() {
                            Some(previous) if previous.same_but_content(assistant) => Value::Null,
                            _ => {
                                *sent = Some(assistant.without_content());
                                content_free_json(assistant)
                            }
                        }
                    };
                    let arguments = match assistant.content.get(index) {
                        Some(ContentBlock::ToolCall(call)) => json!(call.arguments),
                        _ => Value::Null,
                    };
                    let args = vec![json!(kind), json!(index), json!(text), meta, arguments];
                    runner.call_json("emitMessageDelta", args).await
                }
                _ => {
                    let mut event = serde_json::to_value(event).unwrap_or_default();
                    if let Some(fields) = event.as_object_mut() {
                        fields.remove("partial");
                    }
                    *lock(&self.extensions.sent_meta) = Some(assistant.without_content());
                    mirrored.store(run, Ordering::SeqCst);
                    runner
                        .call_json(
                            "emitMessageUpdate",
                            vec![json!({"assistantMessageEvent": event, "message": message})],
                        )
                        .await
                }
            };
            match result {
                // A new runtime has no copy yet.
                Ok(Value::Bool(false)) => mirrored.store(0, Ordering::SeqCst),
                _ => return,
            }
        }
    }

    /// `tool_call` handlers: a throwing handler blocks the call; edits of `input` apply. The
    /// second value is the path of the extension that blocked the call.
    pub(crate) async fn extension_tool_call(
        &self,
        call: &BeforeToolCall<'_>,
    ) -> (Option<BeforeToolCallResult>, Option<String>) {
        let Some(runner) = self.extension_runner().filter(|runner| runner.has_handlers("tool_call")) else {
            return (None, None);
        };
        let mut event = json!({
            "type": "tool_call",
            "toolName": call.tool_call.name,
            "toolCallId": call.tool_call.id,
            "input": call.args,
        });
        if let Some(parent) = call.parent_tool_call_id {
            event["parentToolCallId"] = json!(parent);
        }
        match runner.call_json("emitToolCall", vec![event]).await {
            Ok(result) => {
                let input = result.get("input").filter(|input| *input != call.args).cloned();
                let block = result["block"].as_bool().unwrap_or(false);
                let reason = result["reason"].as_str().map(str::to_string);
                let blocker = result["extensionPath"].as_str().filter(|_| block).map(str::to_string);
                let hooked = (block || input.is_some()).then_some(BeforeToolCallResult {
                    block,
                    reason,
                    terminate: false,
                    args: input,
                });
                (hooked, blocker)
            }
            Err(error) => {
                (Some(BeforeToolCallResult { block: true, reason: Some(error.message), ..Default::default() }), None)
            }
        }
    }

    /// pi-rust `tool_call_blocked` after an extension or the permission policy blocked a call.
    pub(crate) fn emit_tool_call_blocked(
        &self,
        call: &BeforeToolCall<'_>,
        input: &Value,
        reason: Option<&str>,
        source: &str,
        extension: Option<&str>,
    ) {
        let Some(runner) = self.extension_runner().filter(|runner| runner.has_handlers("tool_call_blocked")) else {
            return;
        };
        let mut event = json!({
            "type": "tool_call_blocked",
            "toolCallId": call.tool_call.id,
            "toolName": call.tool_call.name,
            "input": input,
            "reason": reason,
            "source": source,
        });
        if let Some(extension) = extension {
            event["extension"] = json!(extension);
        }
        runner.emit_detached(event);
    }

    /// `tool_result` handlers: changed content, details, and error state.
    pub(crate) async fn extension_tool_result(&self, call: &AfterToolCall<'_>) -> Option<AfterToolCallResult> {
        let runner = self.extension_runner().filter(|runner| runner.has_handlers("tool_result"))?;
        let mut event = json!({
            "type": "tool_result",
            "toolName": call.tool_call.name,
            "toolCallId": call.tool_call.id,
            "input": call.args,
            "content": call.result.content,
            "details": call.result.details,
            "isError": call.is_error,
            "usage": call.result.usage,
        });
        if let Some(structured) = &call.result.structured_content {
            event["structuredContent"] = structured.clone();
        }
        if let Some(parent) = call.parent_tool_call_id {
            event["parentToolCallId"] = json!(parent);
        }
        let result = runner.call_json("emitToolResult", vec![event]).await.ok().filter(|result| !result.is_null())?;
        Some(AfterToolCallResult {
            content: serde_json::from_value(result["content"].clone()).ok(),
            details: result.get("details").cloned(),
            structured_content: result.get("structuredContent").filter(|value| !value.is_null()).cloned(),
            is_error: result["isError"].as_bool(),
            usage: serde_json::from_value(result["usage"].clone()).ok(),
            terminate: None,
        })
    }

    /// `context` and `context_with_system` handlers on the request messages.
    pub(crate) async fn extension_context(&self, messages: Vec<Message>) -> Vec<Message> {
        let Some(runner) = self
            .extension_runner()
            .filter(|runner| runner.has_handlers("context") || runner.has_handlers("context_with_system"))
        else {
            return messages;
        };
        match runner.call_json("emitContext", vec![json!(messages)]).await {
            Ok(changed) => serde_json::from_value(changed).unwrap_or(messages),
            Err(_) => messages,
        }
    }

    /// `turn_end` from the loop's `finish_turn`: whether a handler asked to continue.
    pub(crate) async fn finish_turn_boundary(&self, message: &AssistantMessage, results: &[ToolResultMessage]) -> bool {
        let Some(runner) = self.extension_runner() else { return false };
        lock(&self.extensions.dispatched).push(message.timestamp);
        self.dispatch_turn_end(&runner, message, results).await
    }

    async fn dispatch_turn_end(
        &self,
        runner: &ExtensionRunner,
        message: &AssistantMessage,
        results: &[ToolResultMessage],
    ) -> bool {
        let outcome = outcome(message);
        *lock(&self.extensions.outcome) = outcome;
        if !runner.has_handlers("turn_end") {
            return false;
        }
        let (entry_id, result_ids) = {
            let state = lock(&self.state);
            let entry = state.last_assistant.as_ref().filter(|(last, _)| last.timestamp == message.timestamp);
            (entry.and_then(|(_, id)| id.clone()), state.turn_tool_results.clone())
        };
        let Some(entry_id) = entry_id else {
            runner.emit_error(crate::extensions::ExtensionError {
                extension_path: "<boundary>".into(),
                event: "turn_end".into(),
                error: "turn_end could not resolve the persisted assistant entry ID".into(),
                stack: None,
            });
            return false;
        };
        let event = json!({
            "type": "turn_end",
            "turnIndex": self.extensions.turn_index.load(Ordering::SeqCst),
            "message": Message::Assistant(message.clone()),
            "toolResults": results.iter().cloned().map(Message::ToolResult).collect::<Vec<_>>(),
            "messageEntryId": entry_id,
            "toolResultEntryIds": result_ids,
            "outcome": outcome,
        });
        self.run_boundary(runner, event, "turn_end").await
    }

    /// `agent_before_settle`: whether the run continues before it settles.
    pub(crate) async fn before_settle_boundary(&self) -> bool {
        let runner = self.extension_runner().filter(|runner| runner.has_handlers("agent_before_settle"));
        let Some(runner) = runner else { return self.agent.has_queued_messages() };
        let outcome = *lock(&self.extensions.outcome);
        let event = json!({"type": "agent_before_settle", "outcome": outcome});
        let continued = self.run_boundary(&runner, event, "agent_before_settle").await;
        self.flush_pending_custom_messages();
        let should_continue = continued || self.agent.has_queued_messages();
        if should_continue && !self.boundary_can_continue("agent_before_settle") {
            if continued {
                report_invalid_continuation(&runner, "agent_before_settle");
            }
            return false;
        }
        should_continue
    }

    async fn run_boundary(&self, runner: &ExtensionRunner, event: Value, kind: &str) -> bool {
        let Ok(result) = runner.call_json("emitBoundary", vec![event]).await else { return false };
        let drafts = result["entries"].as_array().cloned().unwrap_or_default();
        self.commit_boundary_drafts(&drafts);
        let continued = result["continue"].as_bool().unwrap_or(false);
        if continued && kind == "turn_end" && !self.boundary_can_continue(kind) {
            report_invalid_continuation(runner, kind);
            return false;
        }
        continued
    }
}

fn report_invalid_continuation(runner: &ExtensionRunner, event: &str) {
    runner.emit_error(crate::extensions::ExtensionError {
        extension_path: "<boundary>".into(),
        event: event.into(),
        error: format!("{event} requested continuation without runnable model context"),
        stack: None,
    });
}

/// `on_event` for the agent: extension events before session listeners, as upstream awaits them.
pub(crate) fn agent_event_hook(weak: Weak<AgentSession>) -> AgentEventHookFn {
    Arc::new(move |event, _cancel| -> BoxFuture<'static, Option<Message>> {
        let weak = weak.clone();
        async move {
            let session = weak.upgrade()?;
            session.emit_agent_event(event).await
        }
        .boxed()
    })
}
