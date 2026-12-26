//! Transcript and tool conversion for the Responses API, ported from upstream
//! `api/openai-responses-shared.ts` (`convertResponsesMessages`, `convertResponsesTools`).

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::providers::common::{
    compat_bool, data_url, has_images, sanitize_id, short_hash, take_chars, tool_result_text, transformed_messages,
};
use crate::providers::constrained_sampling::{ResponsesToolOptions, convert_responses_tools, grammar_tool_input};
use crate::transcript::{
    TranscriptToolSupport, render_system_message_update, resolve_transcript_tools, resolve_transcript_view,
    system_message_text,
};
use crate::types::{AssistantMessage, ContentBlock, Message, Model, SystemMessage, UserContent};

use super::persistent::{DeadlineItems, PersistentWire, is_timing_item};

/// Providers whose `call_id|item_id` tool call ids are replayed with their item id.
const TOOL_CALL_PROVIDERS: &[&str] = &["openai", "openai-codex", "opencode"];

/// How [`convert_messages`] renders a transcript.
#[derive(Clone, Debug)]
pub(crate) struct ConvertOptions {
    /// Send later system messages in place; otherwise fold them into the leading one.
    pub supports_mid_convo_system_messages: bool,
    /// Declare every tool in `additional_tools` items.
    pub supports_additional_tools: bool,
    /// Anchor tool additions as synthetic client tool search results.
    pub supports_tool_search: bool,
    pub tool_call_providers: &'static [&'static str],
    /// Grammar tools by name, with the argument property that holds their raw input.
    pub grammar_tool_input_properties: BTreeMap<String, String>,
    /// How tools inside tool additions are declared.
    pub tool_options: ResponsesToolOptions,
    /// Effort of the reply being generated, sent as `configuration_update` items instead of a changing
    /// `reasoning.effort` so the prompt cache survives a change. One item goes before every earlier
    /// same-model reply with its recorded level and one with this effort goes last, so earlier input
    /// never changes.
    pub configuration_update_effort: Option<String>,
    /// Send the first effort as the request-level `reasoning.effort` instead of an item: the level of
    /// the earliest retained same-model reply, or this request's effort when there is none. Items are
    /// added only where the level changes. The baseline is in [`ConvertedInput::request_effort_baseline`].
    pub effort_baseline_initial: bool,
    /// How persistent reasoning travels, when the request uses it.
    pub persistent: Option<PersistentWire>,
    /// The wire carries deadlines in developer messages (Codex, Sign in with ChatGPT), so earlier
    /// persistent turns keep theirs whatever this request uses.
    pub harness_deadlines: bool,
}

/// Input items plus the request-level effort chosen by [`ConvertOptions::effort_baseline_initial`].
pub(crate) struct ConvertedInput {
    pub items: Vec<Value>,
    pub request_effort_baseline: Option<String>,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self {
            supports_mid_convo_system_messages: false,
            supports_additional_tools: false,
            supports_tool_search: false,
            tool_call_providers: TOOL_CALL_PROVIDERS,
            grammar_tool_input_properties: BTreeMap::new(),
            tool_options: ResponsesToolOptions::default(),
            configuration_update_effort: None,
            effort_baseline_initial: false,
            persistent: None,
            harness_deadlines: false,
        }
    }
}

impl ConvertOptions {
    fn tool_support(&self) -> TranscriptToolSupport {
        responses_tool_support(
            self.supports_mid_convo_system_messages,
            self.supports_additional_tools,
            self.supports_tool_search,
        )
    }
}

/// How a Responses transport expresses tool changes.
///
/// `additional_tools` items accumulate: a later item adds tools and replaces same-name
/// definitions from earlier items, but it cannot replace a top-level tool and cannot remove any
/// tool. Like Codex, every tool is therefore declared in `additional_tools` items, starting with
/// one at the head of the input, and removals are announced as text. Synthetic tool search can
/// only add tools. Without mid-conversation system messages there is nothing to anchor.
pub(crate) fn responses_tool_support(
    supports_mid_convo_system_messages: bool,
    supports_additional_tools: bool,
    supports_tool_search: bool,
) -> TranscriptToolSupport {
    if supports_mid_convo_system_messages && supports_additional_tools {
        TranscriptToolSupport::Changes
    } else if supports_tool_search {
        TranscriptToolSupport::Additions
    } else {
        TranscriptToolSupport::None
    }
}

/// Precedes every `additional_tools` item after the first. Without it, models read the latest item
/// as the complete tool set once a removal was announced; restating the tools that are still
/// unavailable keeps smaller models from calling them again after later loads.
fn incremental_tools_notice(unavailable: &[String]) -> String {
    let notice = "This is an incremental tools update. Previously declared tools remain available unless explicitly marked unavailable. A tool declared again here is available again, and its latest definition replaces the earlier one.";
    if unavailable.is_empty() {
        return notice.to_string();
    }
    format!("{notice}\nStill unavailable: {}.", unavailable.join(", "))
}

fn tool_removal_notice(names: &[&str]) -> String {
    let lines: Vec<String> = names.iter().map(|name| format!("- {name}")).collect();
    format!("The following tools are no longer available. Do not call them:\n{}", lines.join("\n"))
}

/// Tool state the conversion tracks across system messages.
#[derive(Default)]
struct ToolNotices {
    declared_additional_tools: bool,
    /// Tools announced as removed and not declared again since, in announcement order.
    unavailable: Vec<String>,
}

fn normalize_part(part: &str) -> String {
    take_chars(&sanitize_id(part), 64).trim_end_matches('_').to_string()
}

fn normalize_tool_call_id(model: &Model, providers: &[&str], id: &str, source: &AssistantMessage) -> String {
    let (Some((call_id, item_id)), true) = (id.split_once('|'), providers.contains(&model.provider.as_str())) else {
        return normalize_part(id);
    };
    let item_id = item_id.split('|').next().unwrap_or_default();
    let foreign = source.provider != model.provider || source.api != model.api;
    let mut item =
        if foreign { take_chars(&format!("fc_{}", short_hash(item_id)), 64) } else { normalize_part(item_id) };
    if !item.starts_with("fc_") {
        item = normalize_part(&format!("fc_{item}"));
    }
    format!("{}|{item}", normalize_part(call_id))
}

/// `(id, phase)` from a stored text signature: `{"v":1,"id":...}` or a legacy plain id.
fn parse_text_signature(signature: Option<&str>) -> Option<(String, Option<String>)> {
    let signature = signature.filter(|signature| !signature.is_empty())?;
    if signature.starts_with('{')
        && let Ok(parsed) = serde_json::from_str::<Value>(signature)
        && parsed["v"] == 1
        && let Some(id) = parsed["id"].as_str()
    {
        let phase = parsed["phase"].as_str().filter(|phase| matches!(*phase, "commentary" | "final_answer"));
        return Some((id.to_string(), phase.map(str::to_string)));
    }
    Some((signature.to_string(), None))
}

/// Input items for a normalized transcript (leading system message first). Fails when a tool
/// cannot be declared with its required constrained sampling.
pub(crate) fn convert_messages(
    model: &Model,
    messages: &[Message],
    options: &ConvertOptions,
) -> Result<Vec<Value>, String> {
    convert_input(model, messages, options).map(|input| input.items)
}

/// [`convert_messages`] plus the request-level effort baseline.
pub(crate) fn convert_input(
    model: &Model,
    messages: &[Message],
    options: &ConvertOptions,
) -> Result<ConvertedInput, String> {
    let messages = resolve_transcript_view(messages.into(), options.supports_mid_convo_system_messages);
    let providers = options.tool_call_providers;
    let normalize = |id: &str, source: &AssistantMessage| normalize_tool_call_id(model, providers, id, source);
    let transformed = transformed_messages(&messages, model, &normalize);
    let support = options.tool_support();
    let folded = resolve_transcript_tools(&messages, support).folded_system_messages;
    let mut notices = ToolNotices::default();
    let mut system_index = 0;
    let developer = model.reasoning && compat_bool(model, "supportsDeveloperRole") != Some(false);
    let instruction_role = if developer { "developer" } else { "system" };
    let wire = match options.persistent {
        Some(PersistentWire::Hosted) => Some(PersistentWire::Hosted),
        _ if options.harness_deadlines => Some(PersistentWire::Harness),
        wire => wire,
    };
    let active = options.persistent.is_some();
    let mut deadlines = wire.map(|wire| DeadlineItems::new(wire, &messages, &transformed, instruction_role, active));
    let mut items = Vec::new();
    let mut efforts = EffortUpdates { baseline_initial: options.effort_baseline_initial, ..EffortUpdates::default() };
    let mut message_index = 0;
    for (source_index, message) in transformed.iter().enumerate() {
        let leading = source_index == 0 && matches!(message, Message::System(_));
        match message {
            Message::System(system) => {
                let anchors = system_index >= folded;
                system_index += 1;
                if anchors {
                    let seed = format!("system:{message_index}");
                    items.extend(tool_additions(system, &seed, support, instruction_role, options, &mut notices)?);
                }
                let mut parts =
                    vec![if leading { system_message_text(system) } else { render_system_message_update(system) }];
                if anchors {
                    // A redefinition is a removal plus an addition of the same name; only true removals are announced.
                    let added = system.tools_added.iter().flatten();
                    let added: Vec<&str> = added.map(|tool| tool.name.as_str()).collect();
                    let removed = system.tools_removed.iter().flatten().map(|tool| tool.name.as_str());
                    let removed: Vec<&str> = removed.filter(|name| !added.contains(name)).collect();
                    if !removed.is_empty() {
                        parts.push(tool_removal_notice(&removed));
                    }
                    // Recorded after this message's additions, whose notice precedes this removal notice.
                    for name in removed {
                        if !notices.unavailable.iter().any(|known| known == name) {
                            notices.unavailable.push(name.to_string());
                        }
                    }
                }
                parts.retain(|part| !part.is_empty());
                let text = parts.join("\n\n");
                if !text.is_empty() {
                    items.push(json!({"role": instruction_role, "content": text}));
                }
            }
            Message::User(user) => {
                let content: Vec<Value> = match &user.content {
                    UserContent::Text(text) => vec![json!({"type": "input_text", "text": text})],
                    UserContent::Blocks(blocks) => blocks.iter().filter_map(input_part).collect(),
                };
                if content.is_empty() {
                    // The turn's deadline still belongs after it.
                    let next = transformed.get(source_index + 1);
                    items.extend(deadlines.as_mut().and_then(|deadlines| deadlines.after(source_index, message, next)));
                    continue;
                }
                items.push(json!({"role": "user", "content": content}));
            }
            Message::Assistant(assistant) => {
                let output = convert_assistant(model, assistant, message_index, options)?;
                if output.is_empty() {
                    continue;
                }
                let same_model =
                    assistant.provider == model.provider && assistant.api == model.api && assistant.model == model.id;
                if let (Some(_), true, Some(level)) =
                    (&options.configuration_update_effort, same_model, &assistant.provider_thinking_level)
                {
                    efforts.push(&mut items, level);
                }
                items.extend(output);
            }
            Message::ToolResult(result) => {
                let call_id = result.tool_call_id.split('|').next().unwrap_or_default();
                let kind = if options.grammar_tool_input_properties.contains_key(&result.tool_name) {
                    "custom_tool_call_output"
                } else {
                    "function_call_output"
                };
                items.push(
                    json!({"type": kind, "call_id": call_id, "output": tool_result_output(model, &result.content)}),
                );
            }
            Message::Custom(_) => continue,
        }
        if let Some(item) = deadlines
            .as_mut()
            .and_then(|deadlines| deadlines.after(source_index, message, transformed.get(source_index + 1)))
        {
            items.push(item);
        }
        if !leading {
            message_index += 1;
        }
    }
    if let Some(effort) = &options.configuration_update_effort {
        efforts.push(&mut items, effort);
    }
    Ok(ConvertedInput { items, request_effort_baseline: efforts.baseline })
}

/// Places `configuration_update` items, as upstream `pushConfigurationUpdate`.
#[derive(Default)]
struct EffortUpdates {
    baseline_initial: bool,
    baseline: Option<String>,
    previous: Option<String>,
}

impl EffortUpdates {
    fn push(&mut self, items: &mut Vec<Value>, effort: &str) {
        if self.baseline_initial {
            if self.previous.as_deref() == Some(effort) {
                return;
            }
            self.previous = Some(effort.to_string());
            if self.baseline.is_none() {
                self.baseline = Some(effort.to_string());
                return;
            }
        }
        items.push(json!({"type": "configuration_update", "reasoning": {"effort": effort}}));
    }
}

/// Items that declare the tools a system message adds, per the transport's `support`.
fn tool_additions(
    system: &SystemMessage,
    seed: &str,
    support: TranscriptToolSupport,
    instruction_role: &str,
    options: &ConvertOptions,
    notices: &mut ToolNotices,
) -> Result<Vec<Value>, String> {
    let tools = system.tools_added.as_deref().unwrap_or_default();
    notices.unavailable.retain(|name| !tools.iter().any(|tool| tool.name == *name));
    if tools.is_empty() {
        return Ok(Vec::new());
    }
    match support {
        TranscriptToolSupport::Changes => {
            let mut items = Vec::new();
            if notices.declared_additional_tools {
                items
                    .push(json!({"role": instruction_role, "content": incremental_tools_notice(&notices.unavailable)}));
            }
            notices.declared_additional_tools = true;
            let tools = convert_responses_tools(tools, options.tool_options)?;
            items.push(json!({"type": "additional_tools", "role": "developer", "tools": tools}));
            Ok(items)
        }
        TranscriptToolSupport::Additions => {
            let search_options = ResponsesToolOptions { tool_search_result: true, ..options.tool_options };
            let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
            let call_id = format!("pi_tool_load_{}", short_hash(&format!("{seed}:{}", names.join(","))));
            Ok(vec![
                json!({
                    "type": "tool_search_call", "call_id": call_id, "execution": "client", "status": "completed",
                    "arguments": {"query": names.join(" "), "limit": names.len()},
                }),
                json!({
                    "type": "tool_search_output", "call_id": call_id, "execution": "client", "status": "completed",
                    "tools": convert_responses_tools(tools, search_options)?,
                }),
            ])
        }
        TranscriptToolSupport::None => Ok(Vec::new()),
    }
}

fn tool_result_output(model: &Model, content: &[ContentBlock]) -> Value {
    let text = tool_result_text(content);
    if !has_images(content) || !model.supports_images() {
        let fallback = if has_images(content) { "(see attached image)" } else { "(no tool output)" };
        return json!(if text.trim().is_empty() { fallback.to_string() } else { text });
    }
    let mut parts = Vec::new();
    if !text.trim().is_empty() {
        parts.push(json!({"type": "input_text", "text": text}));
    }
    parts.extend(content.iter().filter(|block| block.as_text().is_none()).filter_map(input_part));
    Value::Array(parts)
}

fn input_part(block: &ContentBlock) -> Option<Value> {
    match block {
        ContentBlock::Text { text, .. } => Some(json!({"type": "input_text", "text": text})),
        ContentBlock::Image { data, mime_type } => {
            Some(json!({"type": "input_image", "detail": "auto", "image_url": data_url(mime_type, data)}))
        }
        _ => None,
    }
}

fn convert_assistant(
    model: &Model,
    assistant: &AssistantMessage,
    message_index: usize,
    options: &ConvertOptions,
) -> Result<Vec<Value>, String> {
    let same_provider_and_api = assistant.provider == model.provider && assistant.api == model.api;
    let same_model = same_provider_and_api && assistant.model == model.id;
    let different_model = same_provider_and_api && assistant.model != model.id;
    let mut output = Vec::new();
    let mut text_index = 0;
    for block in &assistant.content {
        match block {
            ContentBlock::Thinking { thinking_signature: Some(signature), .. } if !signature.is_empty() => {
                // Timing items need the hosted clock, which only hosted persistent requests declare.
                if let Ok(item) = serde_json::from_str::<Value>(signature)
                    && (options.persistent == Some(PersistentWire::Hosted)
                        || !item["type"].as_str().is_some_and(is_timing_item))
                {
                    output.push(item);
                }
            }
            ContentBlock::Text { text, text_signature } => {
                let parsed = parse_text_signature(text_signature.as_deref());
                let fallback = match text_index {
                    0 => format!("msg_pi_{message_index}"),
                    index => format!("msg_pi_{message_index}_{index}"),
                };
                text_index += 1;
                let id = match parsed.as_ref().map(|(id, _)| id.as_str()) {
                    None | Some("") => fallback,
                    Some(id) if id.encode_utf16().count() > 64 => format!("msg_{}", short_hash(id)),
                    Some(id) => id.to_string(),
                };
                let mut item = json!({
                    "type": "message", "role": "assistant",
                    "content": [{"type": "output_text", "text": text, "annotations": []}],
                    "status": "completed", "id": id,
                });
                if let Some(phase) = parsed.and_then(|(_, phase)| phase) {
                    item["phase"] = json!(phase);
                }
                output.push(item);
            }
            ContentBlock::ToolCall(call) => {
                let mut parts = call.id.split('|');
                let call_id = parts.next().unwrap_or_default();
                let custom = options.grammar_tool_input_properties.get(&call.name);
                let prefix = if custom.is_some() { "ctc_" } else { "fc_" };
                // OpenAI returns tool calls with status "completed". Without it a full resend after a
                // Codex WebSocket continuation no longer matches, and GPT-6.2 drops the reasoning that
                // follows (`prefix_mismatch`, #12367). Failed messages with unfinished calls are not replayed.
                let mut item = match custom {
                    Some(property) => {
                        let input = grammar_tool_input(&call.name, &call.arguments, property)?;
                        json!({"type": "custom_tool_call", "call_id": call_id, "name": call.name, "status": "completed", "input": input})
                    }
                    None => {
                        json!({"type": "function_call", "call_id": call_id, "name": call.name, "status": "completed"})
                    }
                };
                if let Some(item_id) = parts.next().filter(|id| id.starts_with(prefix) && !different_model) {
                    item["id"] = json!(item_id);
                }
                if custom.is_none() {
                    item["arguments"] = json!(Value::Object(call.arguments.clone()).to_string());
                }
                if let (true, Some(namespace)) = (same_model, &call.namespace) {
                    item["namespace"] = json!(namespace);
                }
                output.push(item);
            }
            _ => {}
        }
    }
    Ok(output)
}
