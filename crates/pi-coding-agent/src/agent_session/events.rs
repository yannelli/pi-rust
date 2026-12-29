//! Session events (upstream `AgentSessionEvent`) and their JSON wire form for JSON and RPC
//! modes (upstream `modes/json-event.ts`, `docs/json.md`).

use pi_agent::AgentEvent;
use pi_ai::{AssistantMessage, AssistantMessageEvent, ContentBlock, Message, Model, ThinkingLevel};
use serde_json::{Map, Value, json};

use crate::cache_stats::CacheMiss;
use crate::compaction::CompactionResult;
use crate::virtual_models::{ModelRouteReason, RoutedModel};

/// Why a compaction ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompactionReason {
    Manual,
    Threshold,
    Overflow,
}

impl CompactionReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Threshold => "threshold",
            Self::Overflow => "overflow",
        }
    }
}

/// Which summarization a summarization retry belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SummarizationSource {
    BranchSummary,
    Compaction(CompactionReason),
}

/// One event of an [`super::AgentSession`], borrowed for the duration of a listener call.
#[derive(Clone, Debug)]
pub enum AgentSessionEvent<'a> {
    /// Any agent event other than `agent_end`.
    Agent(&'a AgentEvent),
    /// The end of one low-level agent run; `will_retry` is set when auto retry continues it.
    AgentEnd {
        messages: &'a [Message],
        will_retry: bool,
    },
    /// No automatic work (retry, recovery, queued messages) remains for the run.
    AgentSettled {
        aborted: bool,
    },
    QueueUpdate {
        steering: Vec<String>,
        follow_up: Vec<String>,
    },
    CompactionStart {
        reason: CompactionReason,
    },
    CompactionEnd {
        reason: CompactionReason,
        result: Option<&'a CompactionResult>,
        aborted: bool,
        will_retry: bool,
        error_message: Option<String>,
    },
    /// A session entry appended outside the message flow, as stored.
    EntryAppended {
        entry: Value,
    },
    SessionInfoChanged {
        name: Option<String>,
    },
    ThinkingLevelChanged {
        level: ThinkingLevel,
    },
    /// pi-rust extension.
    FastModeChanged {
        enabled: bool,
    },
    /// pi-rust extension: the session switched to another model. Only ACP mode forwards it.
    ModelChanged {
        model: &'a Model,
    },
    AutoRetryStart {
        attempt: u32,
        max_attempts: u32,
        delay_ms: u64,
        error_message: String,
    },
    AutoRetryEnd {
        success: bool,
        attempt: u32,
        final_error: Option<String>,
    },
    SummarizationRetryScheduled {
        attempt: u32,
        max_attempts: u32,
        delay_ms: u64,
        error_message: String,
    },
    SummarizationRetryAttemptStart {
        source: SummarizationSource,
    },
    SummarizationRetryFinished,
    /// One output chunk of a direct bash command (RPC `bash`, `!cmd`).
    BashExecutionUpdate {
        id: Option<String>,
        delta: String,
    },
    /// A request of a virtual model selection was routed (pi-rust; the footer shows the route).
    ModelRouted {
        route: &'a RoutedModel,
        reason: ModelRouteReason,
    },
    /// A completed response re-billed cached prompt tokens (pi-rust; `notices.cacheMisses`).
    /// Sent right after its `message_end`, with the transcript notice.
    CacheMiss {
        miss: CacheMiss,
        notice: String,
    },
    /// `--max-turns` or `--max-cost` stopped the run, or kept a prompt from starting one (pi-rust).
    RunLimit(super::RunLimitStop),
}

/// Per-subscription state for [`AgentSessionEvent::to_sdk_json_with`]: the delta run whose
/// full message was last sent, the content-free fields last sent with it, and the last
/// message sent (shared, so diffing tool arguments against it copies nothing).
#[derive(Default)]
pub struct SdkEventMirror {
    run: u64,
    meta: Option<AssistantMessage>,
    message: Option<std::sync::Arc<Message>>,
}

/// The changes that turn one streamed tool-call arguments object into the next, as
/// `{op, path, ...}` records the JavaScript mirror applies in order. Strings that grew
/// by extension become `append`s of just the new text; anything else is a `set` of the
/// new value (or a `delete` for a member that disappeared), so a record never carries
/// more than the delta it describes.
fn arguments_changes(previous: &Map<String, Value>, current: &Map<String, Value>) -> Vec<Value> {
    let mut changes = Vec::new();
    let mut path: Vec<Value> = Vec::new();
    diff_objects(previous, current, &mut path, &mut changes);
    changes
}

fn diff_objects(
    previous: &Map<String, Value>,
    current: &Map<String, Value>,
    path: &mut Vec<Value>,
    changes: &mut Vec<Value>,
) {
    for (key, value) in current {
        path.push(json!(key));
        match previous.get(key) {
            Some(before) => diff_value(before, value, path, changes),
            None => changes.push(json!({"op": "set", "path": path, "value": value})),
        }
        path.pop();
    }
    for key in previous.keys() {
        if !current.contains_key(key) {
            path.push(json!(key));
            changes.push(json!({"op": "delete", "path": path}));
            path.pop();
        }
    }
}

fn diff_value(previous: &Value, current: &Value, path: &mut Vec<Value>, changes: &mut Vec<Value>) {
    if previous == current {
        return;
    }
    match (previous, current) {
        (Value::String(before), Value::String(after)) if after.starts_with(before.as_str()) => {
            changes.push(json!({"op": "append", "path": path, "text": &after[before.len()..]}));
        }
        (Value::Object(before), Value::Object(after)) => diff_objects(before, after, path, changes),
        (Value::Array(before), Value::Array(after)) if after.len() >= before.len() => {
            for (index, value) in after.iter().enumerate() {
                path.push(json!(index));
                match before.get(index) {
                    Some(before) => diff_value(before, value, path, changes),
                    None => changes.push(json!({"op": "set", "path": path, "value": value})),
                }
                path.pop();
            }
        }
        _ => changes.push(json!({"op": "set", "path": path, "value": current})),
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

impl AgentSessionEvent<'_> {
    /// The event's `type` tag.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Agent(event) => agent_event_kind(event),
            Self::AgentEnd { .. } => "agent_end",
            Self::AgentSettled { .. } => "agent_settled",
            Self::QueueUpdate { .. } => "queue_update",
            Self::CompactionStart { .. } => "compaction_start",
            Self::CompactionEnd { .. } => "compaction_end",
            Self::EntryAppended { .. } => "entry_appended",
            Self::SessionInfoChanged { .. } => "session_info_changed",
            Self::ThinkingLevelChanged { .. } => "thinking_level_changed",
            Self::FastModeChanged { .. } => "fast_mode_changed",
            Self::ModelChanged { .. } => "model_changed",
            Self::AutoRetryStart { .. } => "auto_retry_start",
            Self::AutoRetryEnd { .. } => "auto_retry_end",
            Self::SummarizationRetryScheduled { .. } => "summarization_retry_scheduled",
            Self::SummarizationRetryAttemptStart { .. } => "summarization_retry_attempt_start",
            Self::SummarizationRetryFinished => "summarization_retry_finished",
            Self::BashExecutionUpdate { .. } => "bash_execution_update",
            Self::ModelRouted { .. } => "model_routed",
            Self::CacheMiss { .. } => "cache_miss",
            Self::RunLimit(_) => "run_limit",
        }
    }

    /// Whether upstream pi sends this event too; JSON mode prints only those.
    pub fn is_upstream_event(&self) -> bool {
        !matches!(
            self,
            Self::ModelRouted { .. } | Self::CacheMiss { .. } | Self::RunLimit(_) | Self::ModelChanged { .. }
        )
    }

    /// Whether JSON and RPC mode send this event: upstream events, and `run_limit`, which only
    /// the pi-rust run limit flags cause.
    pub fn is_json_event(&self) -> bool {
        self.is_upstream_event() || matches!(self, Self::RunLimit(_))
    }

    /// [`to_json`](Self::to_json) as one JSONL record. A text, thinking, or tool call delta, the
    /// bulk of a stream, is written straight from the event without building a value.
    pub fn to_json_line(&self) -> String {
        if let Self::Agent(AgentEvent::MessageUpdate { message, assistant_message_event }) = self
            && let Message::Assistant(assistant) = message.as_ref()
            && let Some(line) = delta_line(&assistant.usage, assistant_message_event)
        {
            return line;
        }
        let mut line = self.to_json().to_string();
        line.push('\n');
        line
    }

    /// The JSON record for `--mode json` and RPC. `message_update` drops the cumulative
    /// `partial` snapshot and keeps the delta, the usage, and for `toolcall_start` the call id and name.
    pub fn to_json(&self) -> Value {
        match self {
            Self::Agent(AgentEvent::MessageUpdate { message, assistant_message_event }) => {
                let usage = match message.as_ref() {
                    Message::Assistant(assistant) => serde_json::to_value(assistant.usage).unwrap_or(Value::Null),
                    _ => Value::Null,
                };
                json!({
                    "type": "message_update",
                    "usage": usage,
                    "assistantMessageEvent": delta_event(assistant_message_event),
                })
            }
            Self::Agent(AgentEvent::AgentEnd { messages }) => agent_end(messages, false),
            Self::Agent(event) => serde_json::to_value(event).unwrap_or(Value::Null),
            Self::AgentEnd { messages, will_retry } => agent_end(messages, *will_retry),
            Self::AgentSettled { aborted } => json!({"type": "agent_settled", "aborted": aborted}),
            Self::QueueUpdate { steering, follow_up } => {
                json!({"type": "queue_update", "steering": steering, "followUp": follow_up})
            }
            Self::CompactionStart { reason } => json!({"type": "compaction_start", "reason": reason.as_str()}),
            Self::CompactionEnd { reason, result, aborted, will_retry, error_message } => {
                let mut event = Map::new();
                event.insert("type".into(), json!("compaction_end"));
                event.insert("reason".into(), json!(reason.as_str()));
                if let Some(result) = result {
                    event.insert("result".into(), compaction_result_json(result));
                }
                event.insert("aborted".into(), json!(aborted));
                event.insert("willRetry".into(), json!(will_retry));
                if let Some(message) = error_message {
                    event.insert("errorMessage".into(), json!(message));
                }
                Value::Object(event)
            }
            Self::EntryAppended { entry } => json!({"type": "entry_appended", "entry": entry}),
            Self::SessionInfoChanged { name } => match name {
                Some(name) => json!({"type": "session_info_changed", "name": name}),
                None => json!({"type": "session_info_changed"}),
            },
            Self::ThinkingLevelChanged { level } => json!({"type": "thinking_level_changed", "level": level.as_str()}),
            Self::FastModeChanged { enabled } => json!({"type": "fast_mode_changed", "enabled": enabled}),
            Self::ModelChanged { model } => json!({"type": "model_changed", "model": model}),
            Self::AutoRetryStart { attempt, max_attempts, delay_ms, error_message } => json!({
                "type": "auto_retry_start",
                "attempt": attempt,
                "maxAttempts": max_attempts,
                "delayMs": delay_ms,
                "errorMessage": error_message,
            }),
            Self::AutoRetryEnd { success, attempt, final_error } => {
                let mut event = json!({"type": "auto_retry_end", "success": success, "attempt": attempt});
                if let Some(error) = final_error {
                    event["finalError"] = json!(error);
                }
                event
            }
            Self::SummarizationRetryScheduled { attempt, max_attempts, delay_ms, error_message } => json!({
                "type": "summarization_retry_scheduled",
                "attempt": attempt,
                "maxAttempts": max_attempts,
                "delayMs": delay_ms,
                "errorMessage": error_message,
            }),
            Self::SummarizationRetryAttemptStart { source } => match source {
                SummarizationSource::BranchSummary => {
                    json!({"type": "summarization_retry_attempt_start", "source": "branchSummary"})
                }
                SummarizationSource::Compaction(reason) => json!({
                    "type": "summarization_retry_attempt_start",
                    "source": "compaction",
                    "reason": reason.as_str(),
                }),
            },
            Self::SummarizationRetryFinished => json!({"type": "summarization_retry_finished"}),
            Self::BashExecutionUpdate { id, delta } => match id {
                Some(id) => json!({"type": "bash_execution_update", "id": id, "delta": delta}),
                None => json!({"type": "bash_execution_update", "delta": delta}),
            },
            Self::ModelRouted { route, reason } => {
                let mut event = json!({"type": "model_routed", "reason": reason.as_str(), "model": route.model});
                if let Some(level) = route.thinking_level {
                    event["thinkingLevel"] = json!(level.as_str());
                }
                event
            }
            Self::CacheMiss { miss, notice } => json!({
                "type": "cache_miss",
                "missedTokens": miss.missed_tokens,
                "missedCost": miss.missed_cost,
                "idleMs": miss.idle_ms,
                "modelChanged": miss.model_changed,
                "notice": notice,
            }),
            Self::RunLimit(stop) => stop.to_json(),
        }
    }

    /// The record an SDK `subscribe` listener receives (upstream `AgentSessionEvent`):
    /// unlike the JSON/RPC wire form, `message_update` carries the cumulative message.
    ///
    /// Within a run of deltas the full message is sent only on the first record; later
    /// deltas carry just the delta, the content-free fields when they changed (`meta`,
    /// otherwise null), and for tool calls the changes to the parsed `arguments` since
    /// the previous record. The listener side
    /// (`sdk_session.js`) mirrors the message from those pieces, as `runner.js` does for
    /// extension handlers, so a long stream stays linear instead of resending a growing
    /// snapshot twice per delta.
    pub fn to_sdk_json_with(&self, mirror: &mut SdkEventMirror) -> Value {
        match self {
            Self::Agent(AgentEvent::MessageUpdate { message, assistant_message_event }) => {
                let assistant = match message.as_ref() {
                    Message::Assistant(assistant) => Some(assistant),
                    _ => None,
                };
                let delta = match assistant_message_event {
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
                let run = assistant_message_event.partial().and_then(pi_ai::Partial::delta_run).unwrap_or(0);
                if let (Some(assistant), Some((kind, index, text))) = (assistant, delta)
                    && run != 0
                    && mirror.run == run
                {
                    let meta = match &mirror.meta {
                        Some(previous) if previous.same_but_content(assistant) => Value::Null,
                        _ => {
                            mirror.meta = Some(assistant.without_content());
                            content_free_json(assistant)
                        }
                    };
                    let mut record = json!({
                        "type": "message_update",
                        "assistantMessageEvent": {"type": kind, "contentIndex": index, "delta": text},
                        "meta": meta,
                    });
                    if kind == "toolcall_delta" {
                        // Diff against the shared snapshot the listener already has: the
                        // changes are O(delta), never the growing arguments whole.
                        let empty = Map::new();
                        let previous = match mirror.message.as_ref() {
                            Some(message) => match message.as_ref() {
                                Message::Assistant(previous) => match previous.content.get(index) {
                                    Some(ContentBlock::ToolCall(call)) => &call.arguments,
                                    _ => &empty,
                                },
                                _ => &empty,
                            },
                            _ => &empty,
                        };
                        let current = match assistant.content.get(index) {
                            Some(ContentBlock::ToolCall(call)) => &call.arguments,
                            _ => &empty,
                        };
                        record["argumentsChanges"] = json!(arguments_changes(previous, current));
                    }
                    mirror.message = Some(message.clone());
                    return record;
                }
                mirror.run = run;
                mirror.meta = assistant.map(AssistantMessage::without_content);
                mirror.message = Some(message.clone());
                // The mirrored copy on the listener side stands in for these snapshots.
                let mut event = serde_json::to_value(assistant_message_event).unwrap_or(Value::Null);
                if let Some(fields) = event.as_object_mut() {
                    fields.remove("partial");
                    fields.remove("message");
                    fields.remove("error");
                }
                json!({
                    "type": "message_update",
                    "message": serde_json::to_value(message.as_ref()).unwrap_or(Value::Null),
                    "assistantMessageEvent": event,
                })
            }
            other => other.to_json(),
        }
    }
}

pub(super) fn agent_event_kind(event: &AgentEvent) -> &'static str {
    match event {
        AgentEvent::AgentStart => "agent_start",
        AgentEvent::AgentEnd { .. } => "agent_end",
        AgentEvent::TurnStart => "turn_start",
        AgentEvent::TurnEnd { .. } => "turn_end",
        AgentEvent::MessageStart { .. } => "message_start",
        AgentEvent::MessageUpdate { .. } => "message_update",
        AgentEvent::MessageEnd { .. } => "message_end",
        AgentEvent::ToolExecutionStart { .. } => "tool_execution_start",
        AgentEvent::ToolExecutionUpdate { .. } => "tool_execution_update",
        AgentEvent::ToolExecutionEnd { .. } => "tool_execution_end",
    }
}

/// A compaction result in upstream field order; `estimatedTokensAfter` and `details` are
/// left out when unknown.
pub fn compaction_result_json(result: &CompactionResult) -> Value {
    let mut object = Map::new();
    object.insert("summary".into(), json!(result.summary));
    object.insert("firstKeptEntryId".into(), json!(result.first_kept_entry_id));
    object.insert("tokensBefore".into(), json!(result.tokens_before));
    if let Some(after) = result.estimated_tokens_after {
        object.insert("estimatedTokensAfter".into(), json!(after));
    }
    object.insert("usage".into(), serde_json::to_value(result.usage).unwrap_or(Value::Null));
    if let Some(details) = &result.details {
        object.insert("details".into(), details.clone());
    }
    Value::Object(object)
}

fn agent_end(messages: &[Message], will_retry: bool) -> Value {
    json!({"type": "agent_end", "messages": messages, "willRetry": will_retry})
}

/// The `message_update` record of a delta, as `to_json` writes it.
fn delta_line(usage: &pi_ai::Usage, event: &AssistantMessageEvent) -> Option<String> {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Delta<'a> {
        #[serde(rename = "type")]
        kind: &'static str,
        content_index: usize,
        delta: &'a str,
    }
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Record<'a> {
        #[serde(rename = "type")]
        kind: &'static str,
        usage: &'a pi_ai::Usage,
        assistant_message_event: Delta<'a>,
    }
    let (kind, content_index, delta) = match event {
        AssistantMessageEvent::TextDelta { content_index, delta, .. } => ("text_delta", *content_index, delta),
        AssistantMessageEvent::ThinkingDelta { content_index, delta, .. } => ("thinking_delta", *content_index, delta),
        AssistantMessageEvent::ToolcallDelta { content_index, delta, .. } => ("toolcall_delta", *content_index, delta),
        _ => return None,
    };
    let record =
        Record { kind: "message_update", usage, assistant_message_event: Delta { kind, content_index, delta } };
    let mut line = serde_json::to_string(&record).ok()?;
    line.push('\n');
    Some(line)
}

fn delta_event(event: &AssistantMessageEvent) -> Value {
    // Do not serialize an ever-growing partial just to remove it from each record.
    let delta = |kind: &str, index: usize, text: &str| json!({"type": kind, "contentIndex": index, "delta": text});
    match event {
        AssistantMessageEvent::TextDelta { content_index, delta: text, .. } => {
            return delta("text_delta", *content_index, text);
        }
        AssistantMessageEvent::ThinkingDelta { content_index, delta: text, .. } => {
            return delta("thinking_delta", *content_index, text);
        }
        AssistantMessageEvent::ToolcallDelta { content_index, delta: text, .. } => {
            return delta("toolcall_delta", *content_index, text);
        }
        _ => {}
    }
    let mut value = serde_json::to_value(event).unwrap_or(Value::Null);
    if let Some(fields) = value.as_object_mut() {
        fields.remove("partial");
        if let AssistantMessageEvent::ToolcallStart { content_index, partial } = event
            && let Some(ContentBlock::ToolCall(call)) = partial.content.get(*content_index)
        {
            fields.insert("id".into(), json!(call.id));
            fields.insert("toolName".into(), json!(call.name));
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use pi_ai::{AssistantMessage, Model, ToolCall};

    use super::*;

    #[test]
    fn delta_lines_match_the_json_records() {
        use std::sync::Arc;
        let mut partial = AssistantMessage::empty(&Model::default());
        partial.usage.input = 12;
        partial.usage.cost.total = 0.1 + 0.2;
        let message = Arc::new(Message::Assistant(partial.clone()));
        let partial: pi_ai::Partial = partial.into();
        for event in [
            AssistantMessageEvent::TextDelta {
                content_index: 1,
                delta: "π \"q\"\n\u{2028}".into(),
                partial: partial.clone(),
            },
            AssistantMessageEvent::ThinkingDelta { content_index: 0, delta: "💡".into(), partial: partial.clone() },
            AssistantMessageEvent::ToolcallDelta {
                content_index: 2,
                delta: r#"{"a":"#.into(),
                partial: partial.clone(),
            },
            AssistantMessageEvent::TextStart { content_index: 1, partial },
        ] {
            let event = AgentEvent::MessageUpdate { message: message.clone(), assistant_message_event: event };
            let session = AgentSessionEvent::Agent(&event);
            assert_eq!(session.to_json_line(), format!("{}\n", session.to_json()));
        }
    }

    #[test]
    fn compact_delta_records_match_serialized_events_without_partial() {
        use AssistantMessageEvent::*;
        let partial = AssistantMessage::empty(&Model::default());
        for event in [
            TextDelta { content_index: 1, delta: "π".into(), partial: partial.clone().into() },
            ThinkingDelta { content_index: 2, delta: "💡".into(), partial: partial.clone().into() },
            ToolcallDelta { content_index: 3, delta: r#"{"a":"#.into(), partial: partial.into() },
        ] {
            let mut expected = serde_json::to_value(&event).unwrap();
            expected.as_object_mut().unwrap().remove("partial");
            assert_eq!(delta_event(&event).to_string(), expected.to_string());
        }
    }

    #[test]
    fn message_updates_carry_deltas_and_usage_only() {
        let mut partial = AssistantMessage::empty(&Model::default());
        partial.content.push(ContentBlock::text("Hel"));
        partial.usage.output = 3;
        let event = AgentEvent::MessageUpdate {
            message: Message::Assistant(partial.clone()).into(),
            assistant_message_event: AssistantMessageEvent::TextDelta {
                content_index: 0,
                delta: "lo".into(),
                partial: partial.clone().into(),
            },
        };
        let value = AgentSessionEvent::Agent(&event).to_json();
        assert_eq!(value["type"], "message_update");
        assert_eq!(value["usage"]["output"], 3);
        assert_eq!(value["assistantMessageEvent"], json!({"type": "text_delta", "contentIndex": 0, "delta": "lo"}));
        assert!(value.get("message").is_none());
        // A fresh SDK mirror sends the full message without the snapshot fields, which
        // the JavaScript side reattaches from its mirrored copy.
        let mut mirror = SdkEventMirror::default();
        let sdk = AgentSessionEvent::Agent(&event).to_sdk_json_with(&mut mirror);
        assert_eq!(sdk["message"]["role"], "assistant");
        assert!(sdk["assistantMessageEvent"].get("partial").is_none());
        assert_eq!(sdk["assistantMessageEvent"]["delta"], "lo");
        assert!(sdk.get("meta").is_none());

        partial.content =
            vec![ContentBlock::ToolCall(ToolCall { id: "c1".into(), name: "bash".into(), ..Default::default() })];
        let start = AgentEvent::MessageUpdate {
            message: Message::Assistant(partial.clone()).into(),
            assistant_message_event: AssistantMessageEvent::ToolcallStart { content_index: 0, partial: partial.into() },
        };
        let value = AgentSessionEvent::Agent(&start).to_json();
        assert_eq!(
            value["assistantMessageEvent"],
            json!({"type": "toolcall_start", "contentIndex": 0, "id": "c1", "toolName": "bash"})
        );
    }

    #[tokio::test]
    async fn sdk_deltas_after_the_first_in_a_run_go_out_compact() {
        use futures::StreamExt;
        use pi_ai::stream::{MessageBuilder, event_channel};

        let (sender, mut stream) = event_channel();
        let mut builder = MessageBuilder::new(&Model::default(), sender);
        builder.start();
        builder.text_delta("Hel");
        builder.text_delta("lo");
        let call = builder.tool_call_start("c1", "bash");
        builder.tool_call_delta(call, "{\"a\":\"h");
        builder.tool_call_delta(call, "el");
        builder.tool_call_delta(call, "lo");
        builder.tool_call_delta(call, "\"}");
        builder.finish(pi_ai::StopReason::Stop);

        let mut mirror = SdkEventMirror::default();
        let mut records: Vec<(String, Value)> = Vec::new();
        while let Some(event) = stream.next().await {
            let message = match event.partial() {
                Some(partial) => partial.message().clone(),
                None => Arc::new(Message::Assistant(event.final_message().unwrap().clone())),
            };
            let update = AgentEvent::MessageUpdate { message, assistant_message_event: event };
            records.push((String::new(), AgentSessionEvent::Agent(&update).to_sdk_json_with(&mut mirror)));
        }
        let kinds: Vec<&str> =
            records.iter().map(|(_, r)| r["assistantMessageEvent"]["type"].as_str().unwrap()).collect();
        assert_eq!(
            kinds,
            [
                "start",
                "text_start",
                "text_delta",
                "text_delta",
                "text_end",
                "toolcall_start",
                "toolcall_delta",
                "toolcall_delta",
                "toolcall_delta",
                "toolcall_delta",
                "toolcall_end",
                "done"
            ]
        );
        // Non-delta updates carry the full message, as does the first delta of each run:
        // the second text delta (record 3) and the toolcall deltas after the run opens
        // (record 8, once the first piece went out whole) are the compact ones.
        for (index, kind) in kinds.iter().enumerate() {
            let record = &records[index].1;
            let full = !matches!(index, 3 | 8 | 9);
            assert_eq!(record.get("message").is_some(), full, "{kind} record: {record}");
            assert!(record["assistantMessageEvent"].get("partial").is_none(), "{kind} record: {record}");
        }
        // Later deltas in the run are compact: delta only, content-free `meta` when fields
        // changed, and for tool calls just the changes to the parsed arguments.
        let second_text = &records[3].1;
        assert_eq!(second_text["assistantMessageEvent"]["delta"], "lo");
        assert!(second_text["meta"].get("content").is_none());
        let third_call = &records[8].1;
        assert!(third_call.get("arguments").is_none());
        assert_eq!(third_call["argumentsChanges"], json!([{"op": "append", "path": ["a"], "text": "lo"}]));
        let done = &records[11].1;
        assert!(done["assistantMessageEvent"].get("message").is_none());
        assert_eq!(done["message"]["role"], "assistant");
    }

    #[test]
    fn session_events_use_upstream_shapes() {
        let start = AgentSessionEvent::AutoRetryStart {
            attempt: 1,
            max_attempts: 3,
            delay_ms: 2000,
            error_message: "503".into(),
        };
        assert_eq!(
            start.to_json(),
            json!({"type": "auto_retry_start", "attempt": 1, "maxAttempts": 3, "delayMs": 2000, "errorMessage": "503"})
        );
        let end = AgentSessionEvent::AutoRetryEnd { success: true, attempt: 2, final_error: None };
        assert_eq!(end.to_json(), json!({"type": "auto_retry_end", "success": true, "attempt": 2}));
        let agent_end = AgentSessionEvent::AgentEnd { messages: &[], will_retry: true };
        assert_eq!(agent_end.to_json(), json!({"type": "agent_end", "messages": [], "willRetry": true}));
        let failed = AgentSessionEvent::CompactionEnd {
            reason: CompactionReason::Overflow,
            result: None,
            aborted: false,
            will_retry: false,
            error_message: Some("boom".into()),
        };
        assert_eq!(
            failed.to_json(),
            json!({"type": "compaction_end", "reason": "overflow", "aborted": false, "willRetry": false, "errorMessage": "boom"})
        );
        let cleared = AgentSessionEvent::SessionInfoChanged { name: None };
        assert_eq!(cleared.to_json(), json!({"type": "session_info_changed"}));
        let attempt = AgentSessionEvent::SummarizationRetryAttemptStart {
            source: SummarizationSource::Compaction(CompactionReason::Threshold),
        };
        assert_eq!(
            attempt.to_json(),
            json!({"type": "summarization_retry_attempt_start", "source": "compaction", "reason": "threshold"})
        );
        let bash = AgentSessionEvent::BashExecutionUpdate { id: Some("req-1".into()), delta: "x\n".into() };
        assert_eq!(bash.to_json(), json!({"type": "bash_execution_update", "id": "req-1", "delta": "x\n"}));
        assert_eq!(AgentSessionEvent::SummarizationRetryFinished.kind(), "summarization_retry_finished");
    }
}
