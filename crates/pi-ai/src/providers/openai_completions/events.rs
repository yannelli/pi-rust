//! Chat Completions chunk handling, ported from the streaming loop of upstream
//! `api/openai-completions.ts`. One text block and one thinking block collect their deltas for
//! the whole response, so the handler emits those block events itself.

use serde_json::Value;

use super::convert::{GrammarInputs, REASONING_FIELDS};
use super::reasoning_details::{
    ThinkingSignature, append_reasoning_detail, encode_thinking_signature, is_reasoning_detail,
};
use super::tool_calls::ToolCalls;
use crate::providers::common::SseHandler;
use crate::sse::SseEvent;
use crate::stream::{AssistantMessageEvent, EventSender, MessageBuilder, OpenBlock};
use crate::types::{ContentBlock, Model, ModelCost, StopReason, Usage};

pub(super) struct CompletionsStream {
    sender: EventSender,
    model_id: String,
    cost: ModelCost,
    openrouter: bool,
    opencode_go: bool,
    supports_finish_reason: bool,
    text: Option<usize>,
    thinking: Option<usize>,
    tools: ToolCalls,
    finish: Option<Result<StopReason, String>>,
    reasoning_details: Option<Vec<Value>>,
    reasoning_field: Option<&'static str>,
    /// Copilot sends one opaque value per reasoning segment; like its VS Code client, the latest
    /// one is replayed with the concatenated reasoning text.
    reasoning_opaque: Option<String>,
}

impl CompletionsStream {
    pub fn new(model: &Model, supports_finish_reason: bool, grammar: GrammarInputs, sender: EventSender) -> Self {
        Self {
            sender,
            model_id: model.id.clone(),
            cost: model.cost.clone(),
            openrouter: crate::providers::openrouter_cost::is_openrouter_model(model),
            opencode_go: model.provider == "opencode-go",
            supports_finish_reason,
            text: None,
            thinking: None,
            tools: ToolCalls::new(grammar),
            finish: None,
            reasoning_details: None,
            reasoning_field: None,
            reasoning_opaque: None,
        }
    }
}

impl SseHandler for CompletionsStream {
    fn event(&mut self, builder: &mut MessageBuilder, event: SseEvent) -> Result<bool, String> {
        let data = event.data.trim();
        if data == "[DONE]" {
            return Ok(false);
        }
        if data.is_empty() {
            return Ok(true);
        }
        let chunk: Value = serde_json::from_str(data).map_err(|error| format!("Invalid stream chunk: {error}"))?;
        if !chunk.is_object() {
            return Ok(true);
        }
        if let Some(error) = chunk.get("error").filter(|error| !error.is_null()) {
            self.apply_replay_data(builder);
            return Err(chunk_error_message(error));
        }
        if builder.message().response_id.is_none()
            && let Some(id) = chunk.get("id").and_then(Value::as_str).filter(|id| !id.is_empty())
        {
            builder.message_mut().response_id = Some(id.to_string());
        }
        if let Some(routed) = chunk.get("model").and_then(Value::as_str)
            && !routed.is_empty()
            && routed != self.model_id
            && builder.message().response_model.is_none()
        {
            builder.message_mut().response_model = Some(routed.to_string());
        }
        let chunk_usage = chunk.get("usage").filter(|usage| usage.is_object());
        if let Some(usage) = chunk_usage {
            builder.set_usage(parse_usage(usage, &self.cost, self.openrouter));
        }
        let Some(choice) = chunk.get("choices").and_then(Value::as_array).and_then(|choices| choices.first()) else {
            return Ok(true);
        };
        // Some providers (for example Moonshot) report usage on the choice instead.
        if let (None, Some(usage)) = (chunk_usage, choice.get("usage").filter(|usage| usage.is_object())) {
            builder.set_usage(parse_usage(usage, &self.cost, self.openrouter));
        }
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str).filter(|reason| !reason.is_empty()) {
            builder.message_mut().raw_stop_reason = Some(reason.to_string());
            self.finish = Some(map_finish_reason(reason));
        }
        let Some(delta) = choice.get("delta").filter(|delta| delta.is_object()) else { return Ok(true) };
        // Reasoning goes first: proxies such as LiteLLM send reasoning and answer in one delta.
        let reasoning = REASONING_FIELDS.iter().find_map(|field| {
            delta.get(*field).and_then(Value::as_str).filter(|text| !text.is_empty()).map(|text| (*field, text))
        });
        if let Some((field, text)) = reasoning {
            let signature = if self.opencode_go && field == "reasoning" { "reasoning_content" } else { field };
            self.reasoning_field = Some(signature);
            self.thinking_delta(builder, signature, text);
        }
        if let Some(opaque) = delta.get("reasoning_opaque").and_then(Value::as_str).filter(|opaque| !opaque.is_empty())
        {
            self.ensure_thinking(builder, "");
            self.reasoning_opaque = Some(opaque.to_string());
        }
        let details = delta.get("reasoning_details").and_then(Value::as_array);
        for detail in details.into_iter().flatten().filter(|detail| is_reasoning_detail(detail)) {
            self.ensure_thinking(builder, "");
            append_reasoning_detail(self.reasoning_details.get_or_insert_default(), detail);
        }
        if let Some(text) = delta.get("content").and_then(Value::as_str).filter(|text| !text.is_empty()) {
            self.text_delta(builder, text);
        }
        for call in delta.get("tool_calls").and_then(Value::as_array).into_iter().flatten() {
            if let Err(error) = self.tools.delta(builder, &self.sender, call) {
                self.apply_replay_data(builder);
                return Err(error);
            }
        }
        Ok(true)
    }

    fn end(&mut self, builder: &mut MessageBuilder) -> Result<StopReason, String> {
        self.finish_blocks(builder)?;
        match self.finish.take() {
            Some(result) => result,
            None if !self.supports_finish_reason => Ok(StopReason::Stop),
            None => Err("Stream ended without finish_reason".into()),
        }
    }
}

impl CompletionsStream {
    fn push(&self, event: AssistantMessageEvent) {
        self.sender.push(event);
    }

    fn text_delta(&mut self, builder: &mut MessageBuilder, delta: &str) {
        let index = match self.text {
            Some(index) => index,
            None => {
                let content = &mut builder.message_mut().content;
                content.push(ContentBlock::text(""));
                let index = content.len() - 1;
                self.text = Some(index);
                self.push(AssistantMessageEvent::TextStart {
                    content_index: index,
                    partial: builder.message().clone().into(),
                });
                index
            }
        };
        builder.append_delta(OpenBlock::Text(index), delta);
    }

    /// The thinking block, created with `signature` when the response has none yet.
    fn ensure_thinking(&mut self, builder: &mut MessageBuilder, signature: &str) -> usize {
        if let Some(index) = self.thinking {
            return index;
        }
        let content = &mut builder.message_mut().content;
        content.push(ContentBlock::Thinking {
            thinking: String::new(),
            thinking_signature: Some(signature.to_string()),
            redacted: false,
        });
        let index = content.len() - 1;
        self.thinking = Some(index);
        self.push(AssistantMessageEvent::ThinkingStart {
            content_index: index,
            partial: builder.message().clone().into(),
        });
        index
    }

    fn thinking_delta(&mut self, builder: &mut MessageBuilder, signature: &str, delta: &str) {
        let index = self.ensure_thinking(builder, signature);
        builder.append_delta(OpenBlock::Thinking(index), delta);
    }

    /// Store the streamed `reasoning_details` or `reasoning_opaque` as the thinking signature for
    /// replay. Without either, the block keeps the reasoning field name it was created with.
    fn apply_replay_data(&mut self, builder: &mut MessageBuilder) {
        let Some(index) = self.thinking else { return };
        let signature = match (&self.reasoning_details, &self.reasoning_opaque) {
            (Some(details), _) => ThinkingSignature::Details(details.clone()),
            (None, Some(opaque)) => ThinkingSignature::Opaque { field: self.reasoning_field, opaque: opaque.clone() },
            (None, None) => return,
        };
        if let ContentBlock::Thinking { thinking_signature, .. } = &mut builder.message_mut().content[index] {
            *thinking_signature = Some(encode_thinking_signature(&signature));
        }
    }

    /// Finalize every block in content order and emit its end event.
    fn finish_blocks(&mut self, builder: &mut MessageBuilder) -> Result<(), String> {
        self.apply_replay_data(builder);
        for index in 0..builder.message().content.len() {
            let message = builder.message();
            let event = match &message.content[index] {
                ContentBlock::Text { text, .. } if self.text == Some(index) => {
                    let content = text.clone();
                    AssistantMessageEvent::TextEnd { content_index: index, content, partial: message.clone().into() }
                }
                ContentBlock::Thinking { thinking, .. } if self.thinking == Some(index) => {
                    let content = thinking.clone();
                    AssistantMessageEvent::ThinkingEnd {
                        content_index: index,
                        content,
                        partial: message.clone().into(),
                    }
                }
                ContentBlock::ToolCall(_) => {
                    self.tools.finish(builder, &self.sender, index)?;
                    continue;
                }
                _ => continue,
            };
            self.push(event);
        }
        Ok(())
    }
}

/// The in-stream error text, with OpenRouter's raw provider metadata when it adds detail.
fn chunk_error_message(error: &Value) -> String {
    let mut message = match error.get("message") {
        Some(Value::String(text)) if !text.is_empty() => text.clone(),
        None | Some(Value::Null | Value::String(_) | Value::Bool(false)) => error.to_string(),
        Some(other) => other.to_string(),
    };
    let raw = error.pointer("/metadata/raw").filter(|raw| !raw.is_null());
    let raw = raw.map(|raw| raw.as_str().map_or_else(|| raw.to_string(), str::to_string));
    if let Some(raw) = raw.filter(|raw| !raw.is_empty() && !message.contains(raw.as_str())) {
        message.push('\n');
        message.push_str(&raw);
    }
    message
}

fn number(value: Option<&Value>) -> Option<u64> {
    let value = value?;
    value.as_u64().or_else(|| value.as_f64().filter(|number| *number >= 0.0).map(|number| number as u64))
}

/// Usage from a chunk. `cached_tokens` counts cache reads and `cache_write_tokens` writes;
/// `completion_tokens` already includes reasoning tokens. OpenRouter adds its billed cost.
fn parse_usage(raw: &Value, cost: &ModelCost, openrouter: bool) -> Usage {
    let prompt = number(raw.get("prompt_tokens")).unwrap_or_default();
    let cache_read = [
        raw.pointer("/prompt_tokens_details/cached_tokens"),
        raw.get("prompt_cache_hit_tokens"),
        raw.get("cached_tokens"),
    ]
    .into_iter()
    .find_map(|value| value.filter(|value| !value.is_null()))
    .and_then(|value| number(Some(value)))
    .unwrap_or_default();
    let cache_write = number(raw.pointer("/prompt_tokens_details/cache_write_tokens")).unwrap_or_default();
    let input = prompt.saturating_sub(cache_read + cache_write);
    let output = number(raw.get("completion_tokens")).unwrap_or_default();
    let mut usage = Usage {
        input,
        output,
        cache_read,
        cache_write,
        reasoning: Some(number(raw.pointer("/completion_tokens_details/reasoning_tokens")).unwrap_or_default()),
        total_tokens: input + output + cache_read + cache_write,
        ..Usage::default()
    };
    usage.apply_cost(cost);
    if openrouter {
        crate::providers::openrouter_cost::apply_openrouter_reported_cost(&mut usage, raw);
    }
    usage
}

fn map_finish_reason(reason: &str) -> Result<StopReason, String> {
    match reason {
        "stop" | "end" => Ok(StopReason::Stop),
        "length" => Ok(StopReason::Length),
        "function_call" | "tool_calls" => Ok(StopReason::ToolUse),
        other => Err(format!("Provider finish_reason: {other}")),
    }
}
