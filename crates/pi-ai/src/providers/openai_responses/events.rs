//! Responses API stream events to assistant message events, ported from upstream
//! `processResponsesStream` in `api/openai-responses-shared.ts`.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};

use super::persistent::{is_timing_item, timing_item_text};
use crate::providers::common::{SseHandler, as_u64};
use crate::providers::constrained_sampling::{
    GrammarToolInputJsonBuffer, append_grammar_tool_input_json_delta, close_grammar_tool_input_json,
};
use crate::sse::SseEvent;
use crate::stream::MessageBuilder;
use crate::types::{ContentBlock, JsonObject, Model, ModelCost, StopReason, ThinkingLevel, Usage};

const CHATGPT_USAGE_URL: &str = "https://chatgpt.com/settings/usage";
const CHATGPT_WORKSPACE_LIMIT_HINT: &str = "You've reached your ChatGPT workspace's usage limit. Ask your workspace admin to increase it at admin.openai.com → Workspace → Usage limits.";

/// Streamed raw input of a grammar (custom) tool, re-encoded as JSON argument text.
struct GrammarInput {
    property: String,
    buffer: GrammarToolInputJsonBuffer,
    /// JSON text of the item's initial input, sent with the first delta.
    unsent: String,
}

impl GrammarInput {
    fn new(property: String, initial: &str) -> Self {
        let mut buffer = GrammarToolInputJsonBuffer::default();
        let unsent = append_grammar_tool_input_json_delta(&mut buffer, &property, initial).ok().flatten();
        Self { property, buffer, unsent: unsent.unwrap_or_default() }
    }

    fn append(&mut self, delta: &str) -> Result<Option<String>, String> {
        let json = append_grammar_tool_input_json_delta(&mut self.buffer, &self.property, delta)?;
        Ok(self.send(json))
    }

    /// Close the input with the provider's complete input, if it sent one.
    fn close(&mut self, input: Option<&str>) -> Result<Option<String>, String> {
        let json = close_grammar_tool_input_json(&mut self.buffer, &self.property, input)?;
        Ok(self.send(json))
    }

    fn send(&mut self, json: Option<String>) -> Option<String> {
        if self.unsent.is_empty() {
            return json;
        }
        Some(std::mem::take(&mut self.unsent) + &json.unwrap_or_default())
    }

    fn arguments(&self) -> JsonObject {
        JsonObject::from_iter([(self.property.clone(), json!(self.buffer.input))])
    }
}

enum Slot {
    /// Content index of the thinking block.
    Thinking(usize),
    /// Text streamed so far.
    Text(String),
    Function {
        handle: usize,
        json: String,
    },
    Custom {
        handle: usize,
        grammar: GrammarInput,
    },
}

/// SSE handler for Responses API streams.
pub(crate) struct ResponsesStream {
    cost: ModelCost,
    grammar_properties: BTreeMap<String, String>,
    slots: HashMap<u64, Slot>,
    reasoning_blocks: HashMap<String, usize>,
    unfinished_tools: HashMap<usize, String>,
    terminal: Option<Result<StopReason, String>>,
    /// Model id and requested service tier, when tier pricing applies.
    service_tier_pricing: Option<(String, Option<String>)>,
    /// Recorded on the reply so later requests replay its `configuration_update` unchanged.
    provider_thinking_level: Option<String>,
    /// `sequence_number` of the last stored event, where a background stream resumes.
    sequence: Option<u64>,
    /// The request uses persistent reasoning.
    persistent: bool,
}

/// Cost multiplier of an OpenAI service tier.
pub(crate) fn service_tier_multiplier(model_id: &str, tier: Option<&str>) -> f64 {
    match tier {
        Some("flex") => 0.5,
        Some("priority" | "fast") if model_id == "gpt-5.5" => 2.5,
        Some("priority" | "fast") => 2.0,
        _ => 1.0,
    }
}

impl ResponsesStream {
    pub(crate) fn new(model: &Model) -> Self {
        Self {
            cost: model.cost.clone(),
            grammar_properties: BTreeMap::new(),
            slots: HashMap::new(),
            reasoning_blocks: HashMap::new(),
            unfinished_tools: HashMap::new(),
            terminal: None,
            service_tier_pricing: None,
            provider_thinking_level: None,
            sequence: None,
            persistent: false,
        }
    }

    pub(crate) fn with_persistent(mut self, persistent: bool) -> Self {
        self.persistent = persistent;
        self
    }

    pub(crate) fn last_sequence(&self) -> Option<u64> {
        self.sequence
    }

    /// Whether a terminal response event arrived.
    pub(crate) fn finished(&self) -> bool {
        self.terminal.is_some()
    }

    pub(crate) fn with_provider_thinking_level(mut self, level: Option<String>) -> Self {
        self.provider_thinking_level = level;
        self
    }

    /// Price usage by the service tier the response reports, else the requested one.
    pub(crate) fn with_service_tier_pricing(mut self, model: &Model, requested: Option<String>) -> Self {
        self.service_tier_pricing = Some((model.id.clone(), requested));
        self
    }

    /// Grammar tools by name, with the argument property that receives their raw input.
    pub(crate) fn with_grammar_tool_input_properties(mut self, properties: BTreeMap<String, String>) -> Self {
        self.grammar_properties = properties;
        self
    }
}

impl SseHandler for ResponsesStream {
    fn start(&mut self, builder: &mut MessageBuilder) {
        let message = builder.message_mut();
        message.provider_thinking_level = self.provider_thinking_level.clone();
        // Later requests find persistent turns by this level, also without the agent loop.
        if self.persistent {
            message.thinking_level.get_or_insert(ThinkingLevel::Persistent);
        }
    }

    fn event(&mut self, builder: &mut MessageBuilder, event: SseEvent) -> Result<bool, String> {
        if event.data.trim().is_empty() || event.data.trim() == "[DONE]" {
            return Ok(true);
        }
        let data: Value =
            serde_json::from_str(&event.data).map_err(|error| format!("Invalid stream event: {error}"))?;
        let kind = data["type"].as_str().or(event.event.as_deref()).unwrap_or_default().to_string();
        // Keepalives count connection traffic, not stored events.
        if kind != "keepalive"
            && let Some(sequence) = data["sequence_number"].as_u64()
        {
            self.sequence = Some(sequence);
        }
        let output_index = data["output_index"].as_u64().unwrap_or_default();
        let delta = data["delta"].as_str().unwrap_or_default();
        match kind.as_str() {
            "response.created" => {
                if let Some(id) = data.pointer("/response/id").and_then(Value::as_str) {
                    builder.message_mut().response_id = Some(id.to_string());
                }
            }
            "response.output_item.added" => self.create_slot(builder, output_index, &data["item"]),
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                if let Some(Slot::Thinking(_)) = self.slots.get(&output_index) {
                    builder.thinking_delta(delta);
                }
            }
            "response.reasoning_summary_part.done" => {
                if let Some(Slot::Thinking(_)) = self.slots.get(&output_index) {
                    builder.thinking_delta("\n\n");
                }
            }
            "response.output_text.delta" | "response.refusal.delta" => {
                if let Some(Slot::Text(text)) = self.slots.get_mut(&output_index) {
                    text.push_str(delta);
                    builder.text_delta(delta);
                }
            }
            "response.function_call_arguments.delta" => {
                if let Some(Slot::Function { handle, json }) = self.slots.get_mut(&output_index) {
                    json.push_str(delta);
                    builder.tool_call_delta(*handle, delta);
                }
            }
            "response.function_call_arguments.done" => {
                if let (Some(Slot::Function { handle, json }), Some(arguments)) =
                    (self.slots.get_mut(&output_index), data["arguments"].as_str())
                {
                    match arguments.strip_prefix(json.as_str()) {
                        Some(rest) if !rest.is_empty() => builder.tool_call_delta(*handle, rest),
                        Some(_) => {}
                        None => builder.tool_call_json(*handle, arguments),
                    }
                    *json = arguments.to_string();
                }
            }
            "response.custom_tool_call_input.delta" | "response.custom_tool_call_input.done" => {
                if let Some(Slot::Custom { handle, grammar }) = self.slots.get_mut(&output_index) {
                    let text = if kind.ends_with(".done") {
                        grammar.close(data["input"].as_str())?
                    } else {
                        grammar.append(delta)?
                    };
                    if let Some(text) = text {
                        builder.tool_call_delta(*handle, &text);
                    }
                }
            }
            "response.output_item.done" => self.finish_item(builder, output_index, &data["item"])?,
            "response.completed" | "response.incomplete" => self.finalize(builder, &data["response"]),
            "error" => {
                let code = data["code"].as_str().map_or_else(|| data["code"].to_string(), str::to_string);
                return Err(format!("Error Code {code}: {}", data["message"].as_str().unwrap_or("Unknown error")));
            }
            "response.failed" => {
                let response = &data["response"];
                builder.message_mut().raw_stop_reason = response["status"].as_str().map(str::to_string);
                return Err(failure_message(response));
            }
            _ => {}
        }
        Ok(true)
    }

    fn end(&mut self, builder: &mut MessageBuilder) -> Result<StopReason, String> {
        let reason = self
            .terminal
            .take()
            .unwrap_or_else(|| Err("OpenAI Responses stream ended before a terminal response event".into()))?;
        let has_tools = builder.message().tool_calls().next().is_some();
        if (reason == StopReason::ToolUse || (reason == StopReason::Stop && has_tools))
            && let Some(name) = self.unfinished_tools.values().next()
        {
            return Err(format!("OpenAI Responses stream completed with an unfinished tool call: {name}"));
        }
        Ok(reason)
    }

    fn error_message(&self, message: String) -> String {
        // Sign in with ChatGPT shares the subscription's usage limit with other apps.
        // On ChatGPT Business plans, the workspace admin also sets a per-user limit.
        if message.contains("subscription_sharing_usage_limit_exceeded") {
            return format!("{message}\nCheck your ChatGPT usage: {CHATGPT_USAGE_URL}");
        }
        if message.contains("subscription_sharing_workplace_individual_usage_limit_exceeded") {
            return format!("{message}\n{CHATGPT_WORKSPACE_LIMIT_HINT}");
        }
        message
    }
}

impl ResponsesStream {
    fn create_slot(&mut self, builder: &mut MessageBuilder, output_index: u64, item: &Value) {
        let text = |key: &str| item[key].as_str().unwrap_or_default().to_string();
        let slot = match item["type"].as_str() {
            Some("reasoning") => {
                builder.thinking_delta("");
                Slot::Thinking(builder.message().content.len() - 1)
            }
            Some("message") => Slot::Text(String::new()),
            Some(kind @ ("function_call" | "custom_tool_call")) => {
                let (id, name) = (format!("{}|{}", text("call_id"), text("id")), text("name"));
                let handle = builder.tool_call_start(id.clone(), name.clone());
                if let (Some(call), Some(namespace)) = (builder.tool_call_mut(handle), item["namespace"].as_str()) {
                    call.namespace = Some(namespace.to_string());
                }
                self.unfinished_tools.insert(handle, format!("{name} ({id})"));
                if kind == "function_call" {
                    let json = text("arguments");
                    if !json.is_empty() {
                        builder.tool_call_delta(handle, &json);
                    }
                    Slot::Function { handle, json }
                } else {
                    let property = self.grammar_properties.get(&name).cloned().unwrap_or_else(|| "input".into());
                    // Partial arguments come from the JSON deltas, which start with the initial input.
                    let grammar = GrammarInput::new(property, &text("input"));
                    if let Some(call) = builder.tool_call_mut(handle) {
                        call.arguments = grammar.arguments();
                    }
                    Slot::Custom { handle, grammar }
                }
            }
            _ => return,
        };
        self.slots.insert(output_index, slot);
    }

    fn finish_item(&mut self, builder: &mut MessageBuilder, output_index: u64, item: &Value) -> Result<(), String> {
        if !self.slots.contains_key(&output_index) {
            self.create_slot(builder, output_index, item);
        }
        match (self.slots.remove(&output_index), item["type"].as_str()) {
            (Some(Slot::Thinking(index)), Some("reasoning")) => {
                let join = |key: &str| {
                    let parts: Vec<&str> =
                        item[key].as_array().into_iter().flatten().filter_map(|part| part["text"].as_str()).collect();
                    parts.join("\n\n")
                };
                let (summary, content) = (join("summary"), join("content"));
                if let Some(ContentBlock::Thinking { thinking, thinking_signature, .. }) =
                    builder.message_mut().content.get_mut(index)
                {
                    if !summary.is_empty() || !content.is_empty() {
                        *thinking = if summary.is_empty() { content } else { summary };
                    }
                    *thinking_signature = Some(item.to_string());
                }
                if let Some(id) = item["id"].as_str() {
                    self.reasoning_blocks.insert(id.to_string(), index);
                }
                builder.close_open_block();
            }
            (Some(Slot::Text(streamed)), Some("message")) => {
                let parts = item["content"].as_array().into_iter().flatten();
                let text: String =
                    parts.filter_map(|part| part["text"].as_str().or(part["refusal"].as_str())).collect();
                match text.strip_prefix(streamed.as_str()) {
                    Some(rest) => builder.text_delta(rest),
                    None => replace_last_text(builder, text),
                }
                let mut signature = json!({"v": 1, "id": item["id"].as_str().unwrap_or_default()});
                if let Some(phase) = item["phase"].as_str() {
                    signature["phase"] = json!(phase);
                }
                builder.text_signature(signature.to_string());
                builder.close_open_block();
            }
            (Some(Slot::Function { handle, json }), Some("function_call")) => {
                let arguments = item["arguments"].as_str().filter(|arguments| !arguments.is_empty()).unwrap_or(&json);
                builder.tool_call_json(handle, arguments);
                self.finish_tool(builder, handle, item);
            }
            (Some(Slot::Custom { handle, mut grammar }), Some("custom_tool_call")) => {
                if let Some(text) = grammar.close(item["input"].as_str())? {
                    builder.tool_call_delta(handle, &text);
                }
                builder.tool_call_arguments(handle, grammar.arguments());
                self.finish_tool(builder, handle, item);
            }
            (Some(slot), _) => {
                self.slots.insert(output_index, slot);
            }
            (None, Some(kind)) if is_timing_item(kind) => {
                // Persistent reasoning asks for its timing items back in order; a signed thinking
                // block replays them and other models drop them.
                builder.close_open_block();
                builder.thinking_delta(&timing_item_text(item));
                builder.thinking_signature(item.to_string(), false);
                builder.close_open_block();
            }
            (None, _) => {}
        }
        Ok(())
    }

    fn finish_tool(&mut self, builder: &mut MessageBuilder, handle: usize, item: &Value) {
        if let (Some(call), Some(namespace)) = (builder.tool_call_mut(handle), item["namespace"].as_str()) {
            call.namespace = Some(namespace.to_string());
        }
        self.unfinished_tools.remove(&handle);
    }

    fn finalize(&mut self, builder: &mut MessageBuilder, response: &Value) {
        for item in response["output"].as_array().into_iter().flatten() {
            let (Some(id), Some(encrypted)) = (item["id"].as_str(), item.get("encrypted_content")) else { continue };
            let Some(&index) = self.reasoning_blocks.get(id) else { continue };
            if let Some(ContentBlock::Thinking { thinking_signature: Some(signature), .. }) =
                builder.message_mut().content.get_mut(index)
                && let Ok(mut stored) = serde_json::from_str::<Value>(signature)
                && stored.get("encrypted_content").is_none_or(Value::is_null)
                && !encrypted.is_null()
            {
                stored["encrypted_content"] = encrypted.clone();
                *signature = stored.to_string();
            }
        }
        let message = builder.message_mut();
        if let Some(id) = response["id"].as_str() {
            message.response_id = Some(id.to_string());
        }
        if let Some(raw) = response.get("usage").filter(|usage| usage.is_object()) {
            let cache_read = as_u64(raw.pointer("/input_tokens_details/cached_tokens"));
            let cache_write = as_u64(raw.pointer("/input_tokens_details/cache_write_tokens"));
            message.usage = Usage {
                input: as_u64(raw.get("input_tokens")).saturating_sub(cache_read + cache_write),
                output: as_u64(raw.get("output_tokens")),
                cache_read,
                cache_write,
                reasoning: Some(as_u64(raw.pointer("/output_tokens_details/reasoning_tokens"))),
                total_tokens: as_u64(raw.get("total_tokens")),
                ..Usage::default()
            };
        }
        message.usage.apply_cost(&self.cost);
        if let Some((model_id, requested)) = &self.service_tier_pricing {
            let tier = response["service_tier"].as_str().or(requested.as_deref());
            let multiplier = service_tier_multiplier(model_id, tier);
            if multiplier != 1.0 {
                let cost = &mut message.usage.cost;
                for part in [&mut cost.input, &mut cost.output, &mut cost.cache_read, &mut cost.cache_write] {
                    *part *= multiplier;
                }
                cost.total = cost.input + cost.output + cost.cache_read + cost.cache_write;
            }
        }
        let status = response["status"].as_str();
        let reason = response.pointer("/incomplete_details/reason").and_then(Value::as_str);
        message.raw_stop_reason = match (status, reason) {
            (Some(status), Some(reason)) => Some(format!("{status}.{reason}")),
            (status, _) => status.map(str::to_string),
        };
        self.terminal = Some(match (status, reason) {
            (None | Some("completed" | "in_progress" | "queued"), _) => Ok(StopReason::Stop),
            (Some("incomplete"), Some("max_output_tokens")) => Ok(StopReason::Length),
            (Some("incomplete"), Some("reasoning_deadline_exceeded")) => Err(
                "Persistent reasoning reached its 24-hour deadline (reasoning_deadline_exceeded). Send a message to continue with a new deadline.".into(),
            ),
            (Some("incomplete"), Some(reason)) => Err(format!("Response incomplete: {reason}")),
            (Some("incomplete"), None) => Err("Response incomplete without a provider reason".into()),
            (Some("failed" | "cancelled"), _) => Err("An unknown error occurred".into()),
            (Some(other), _) => Err(format!("Unhandled stop reason: {other}")),
        });
    }
}

fn replace_last_text(builder: &mut MessageBuilder, replacement: String) {
    let last = builder.message_mut().content.iter_mut().rev().find_map(|block| match block {
        ContentBlock::Text { text, .. } => Some(text),
        _ => None,
    });
    if let Some(text) = last {
        *text = replacement;
    }
}

fn failure_message(response: &Value) -> String {
    if let Some(error) = response.get("error").filter(|error| error.is_object()) {
        let code = error["code"].as_str().unwrap_or("unknown");
        return format!("{code}: {}", error["message"].as_str().unwrap_or("no message"));
    }
    match response.pointer("/incomplete_details/reason").and_then(Value::as_str) {
        Some(reason) => format!("incomplete: {reason}"),
        None => "Unknown error (no error details in response)".into(),
    }
}
