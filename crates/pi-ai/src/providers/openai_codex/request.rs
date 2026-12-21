//! Codex request pieces: URLs, ChatGPT account headers, the request body, and zstd bodies.

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde_json::{Map, Value, json};

use crate::identity::identity_headers;
use crate::provider_options::ReasoningSummary;
use crate::providers::common::compat_bool;
use crate::providers::constrained_sampling::{ResponsesToolOptions, convert_responses_tools};
use crate::providers::openai_responses::{
    ConvertOptions, ConvertedInput, DISABLED_EFFORT, PersistentWire, convert_input, responses_tool_support,
};
use crate::registry::{CacheRetention, StreamOptions};
use crate::simple_options::{
    clamp_max_tokens_to_context, clamp_openai_prompt_cache_key, clamp_thinking_level, supports_fast,
};
use crate::transcript::resolve_transcript_tools;
use crate::types::{Message, Model, ThinkingLevel};

pub(crate) const DEFAULT_CODEX_BASE_URL: &str = "https://chatgpt.com/backend-api";
const JWT_CLAIM_PATH: &str = "https://api.openai.com/auth";
pub(super) const OPENAI_BETA_RESPONSES_WEBSOCKETS: &str = "responses_websockets=2026-02-06";
/// The Responses API rejects `max_output_tokens` below 16.
const MIN_OUTPUT_TOKENS: u64 = 16;

/// `{base}/codex/responses`, accepting bases that already end in `/codex` or the full path.
pub(super) fn resolve_codex_url(base_url: &str) -> String {
    let raw = if base_url.trim().is_empty() { DEFAULT_CODEX_BASE_URL } else { base_url };
    let normalized = raw.trim_end_matches('/');
    if normalized.ends_with("/codex/responses") {
        normalized.to_string()
    } else if normalized.ends_with("/codex") {
        format!("{normalized}/responses")
    } else {
        format!("{normalized}/codex/responses")
    }
}

pub(super) fn resolve_codex_websocket_url(base_url: &str) -> String {
    let url = resolve_codex_url(base_url);
    match url.split_once("://") {
        Some(("https", rest)) => format!("wss://{rest}"),
        Some(("http", rest)) => format!("ws://{rest}"),
        _ => url,
    }
}

/// The ChatGPT account id claim of an OAuth access token.
pub(super) fn extract_account_id(token: &str) -> Result<String, String> {
    let failure = || "Failed to extract accountId from token".to_string();
    let parts: Vec<&str> = token.split('.').collect();
    let [_, payload, _] = parts.as_slice() else { return Err(failure()) };
    let trimmed = payload.trim_end_matches('=');
    let bytes = URL_SAFE_NO_PAD
        .decode(trimmed)
        .or_else(|_| STANDARD.decode(format!("{trimmed}{}", "=".repeat((4 - trimmed.len() % 4) % 4))))
        .map_err(|_| failure())?;
    let claims: Value = serde_json::from_slice(&bytes).map_err(|_| failure())?;
    claims[JWT_CLAIM_PATH]["chatgpt_account_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .ok_or_else(failure)
}

/// An ordered header list with case-insensitive replacement, like a fetch `Headers` object.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct HeaderList(pub Vec<(String, String)>);

impl HeaderList {
    pub fn set(&mut self, name: &str, value: impl Into<String>) {
        self.delete(name);
        self.0.push((name.to_string(), value.into()));
    }

    pub fn delete(&mut self, name: &str) {
        self.0.retain(|(key, _)| !key.eq_ignore_ascii_case(name));
    }
}

fn base_headers(model: &Model, options: &StreamOptions, account_id: &str, token: &str) -> HeaderList {
    let mut headers = HeaderList::default();
    // Codex expects an originator on every request; it is not attribution.
    headers.set("originator", "pi");
    for (name, value) in identity_headers(model, options.identity.as_ref()) {
        headers.set(name, value);
    }
    for (name, value) in model.headers.iter().chain(options.headers.iter()) {
        headers.set(name, value.clone());
    }
    for name in &options.suppressed_headers {
        headers.delete(name);
    }
    headers.set("Authorization", format!("Bearer {token}"));
    headers.set("chatgpt-account-id", account_id);
    headers
}

pub(super) fn sse_headers(
    model: &Model,
    options: &StreamOptions,
    account_id: &str,
    token: &str,
    session_id: Option<&str>,
) -> HeaderList {
    let mut headers = base_headers(model, options, account_id, token);
    headers.set("OpenAI-Beta", "responses=experimental");
    headers.set("accept", "text/event-stream");
    headers.set("content-type", "application/json");
    if let Some(session) = session_id {
        headers.set("session-id", session);
        headers.set("x-client-request-id", session);
    }
    headers
}

pub(super) fn websocket_headers(
    model: &Model,
    options: &StreamOptions,
    account_id: &str,
    token: &str,
    request_id: &str,
) -> HeaderList {
    let mut headers = base_headers(model, options, account_id, token);
    headers.delete("accept");
    headers.delete("content-type");
    headers.set("OpenAI-Beta", OPENAI_BETA_RESPONSES_WEBSOCKETS);
    headers.set("x-client-request-id", request_id);
    headers.set("session-id", request_id);
    headers
}

/// The session id used for prompt caching, clamped to OpenAI's 64-character limit.
pub(super) fn cache_session_id(options: &StreamOptions) -> Option<String> {
    if options.cache_retention == Some(CacheRetention::None) {
        return None;
    }
    options.session_id.as_deref().map(clamp_openai_prompt_cache_key)
}

/// The key of the SSE fallback state. It ignores cache retention, so a retry of an uncached
/// request (such as a summary) skips the WebSocket that failed.
pub(super) fn fallback_session_id(options: &StreamOptions) -> Option<String> {
    options.session_id.as_deref().map(clamp_openai_prompt_cache_key)
}

/// Codex compat flags that shape the input and tools.
#[derive(Clone, Copy, Debug)]
pub(super) struct Compat {
    pub supports_strict_mode: bool,
    pub supports_grammar_tools: bool,
    pub supports_additional_tools: bool,
    pub supports_tool_search: bool,
    pub supports_mid_convo_system_messages: bool,
    pub supports_max_output_tokens: bool,
    pub supports_mid_convo_effort: bool,
}

impl Compat {
    pub fn resolve(model: &Model) -> Self {
        let flag = |key: &str, default: bool| compat_bool(model, key).unwrap_or(default);
        Self {
            supports_strict_mode: flag("supportsStrictMode", true),
            supports_grammar_tools: flag("supportsOpenAIGrammarTools", false),
            supports_additional_tools: flag("supportsAdditionalTools", false),
            supports_tool_search: flag("supportsToolSearch", false),
            supports_mid_convo_system_messages: flag("supportsMidConvoSystemMessages", false),
            supports_max_output_tokens: flag("supportsMaxOutputTokens", true),
            supports_mid_convo_effort: flag("supportsMidConvoEffort", false),
        }
    }

    fn tool_options(self) -> ResponsesToolOptions {
        ResponsesToolOptions {
            strict: None,
            supports_strict_mode: self.supports_strict_mode,
            supports_openai_grammar_tools: self.supports_grammar_tools,
            tool_search_result: false,
        }
    }
}

/// The requested effort: the clamped level, or `Off` (sent as effort `none`) for off on a reasoning
/// model. Off is sent as effort none, so with `configuration_update` items switching to it keeps the cache.
fn requested_effort(model: &Model, options: &StreamOptions) -> Option<ThinkingLevel> {
    let level = options.reasoning.map_or(ThinkingLevel::Off, |level| clamp_thinking_level(model, level));
    (level != ThinkingLevel::Off || model.reasoning).then_some(level)
}

/// Provider-native effort for a requested level; `None` when the model takes no reasoning field for it.
fn resolve_reasoning_effort(model: &Model, level: ThinkingLevel) -> Option<String> {
    let mapped = model.thinking_level_map.as_ref().and_then(|map| map.get(level.as_str()));
    match (level, mapped) {
        (ThinkingLevel::Off, None) => Some("none".into()),
        (ThinkingLevel::Off, Some(value)) => value.clone(),
        // Codex sends persistent reasoning as the effort `disabled` with a deadline in the input.
        (ThinkingLevel::Persistent, mapped) => Some(
            mapped.cloned().flatten().filter(|value| value != level.as_str()).unwrap_or_else(|| DISABLED_EFFORT.into()),
        ),
        (_, mapped) => Some(mapped.cloned().flatten().unwrap_or_else(|| level.as_str().to_string())),
    }
}

/// Effort to send in `configuration_update` items, or `None` to send it as `reasoning.effort`.
pub(super) fn configuration_update_effort(model: &Model, options: &StreamOptions) -> Option<String> {
    if !Compat::resolve(model).supports_mid_convo_effort {
        return None;
    }
    resolve_reasoning_effort(model, requested_effort(model, options)?)
}

/// Responses input items for a resolved transcript, the leading system prompt included, and the
/// request-level effort when `configuration_update` items carry the thinking level.
pub(super) fn codex_input(
    model: &Model,
    messages: &[Message],
    compat: Compat,
    grammar: &BTreeMap<String, String>,
    configuration_update_effort: Option<String>,
    persistent: Option<PersistentWire>,
) -> Result<ConvertedInput, String> {
    let options = ConvertOptions {
        supports_mid_convo_system_messages: compat.supports_mid_convo_system_messages,
        supports_additional_tools: compat.supports_additional_tools,
        supports_tool_search: compat.supports_tool_search,
        grammar_tool_input_properties: grammar.clone(),
        tool_options: compat.tool_options(),
        configuration_update_effort,
        // On the Codex backend, medium plus a high update can reason less than request-level high
        // (upstream #12361), so the request pins the initial effort and items carry later changes.
        effort_baseline_initial: true,
        persistent,
        harness_deadlines: true,
        ..ConvertOptions::default()
    };
    convert_input(model, messages, &options)
}

/// The Codex body for a resolved transcript (leading system message first, sent as the first input item).
pub(super) fn build_body(
    model: &Model,
    messages: &[Message],
    options: &StreamOptions,
    cache_session_id: Option<&str>,
    grammar: &BTreeMap<String, String>,
) -> Result<Value, String> {
    let compat = Compat::resolve(model);
    let update_effort = configuration_update_effort(model, options);
    let persistent =
        (requested_effort(model, options) == Some(ThinkingLevel::Persistent)).then_some(PersistentWire::Harness);
    let ConvertedInput { items: input, request_effort_baseline } =
        codex_input(model, messages, compat, grammar, update_effort.clone(), persistent)?;
    let mut body = Map::new();
    body.insert("model".into(), json!(model.id));
    body.insert("store".into(), json!(false));
    body.insert("stream".into(), json!(true));
    // No top-level `instructions`: GPT-6.2 appends them after `input`, which defeats the prompt cache.
    body.insert("input".into(), Value::Array(input));
    body.insert("text".into(), json!({"verbosity": "low"}));
    body.insert("include".into(), json!(["reasoning.encrypted_content"]));
    if let Some(session) = cache_session_id {
        body.insert("prompt_cache_key".into(), json!(session));
    }
    body.insert("tool_choice".into(), json!(options.tool_choice.as_deref().unwrap_or("auto")));
    body.insert("parallel_tool_calls".into(), json!(true));
    let max_tokens = clamp_max_tokens_to_context(model, messages, options.max_tokens.unwrap_or(model.max_tokens));
    if max_tokens > 0 && compat.supports_max_output_tokens {
        body.insert("max_output_tokens".into(), json!(max_tokens.max(MIN_OUTPUT_TOKENS)));
    }
    if let Some(temperature) = options.temperature {
        body.insert("temperature".into(), json!(temperature));
    }
    let fast = options.fast && supports_fast(model);
    if let Some(tier) = options.service_tier.as_deref().or(fast.then_some("priority")) {
        body.insert("service_tier".into(), json!(tier));
    }
    let support = responses_tool_support(
        compat.supports_mid_convo_system_messages,
        compat.supports_additional_tools,
        compat.supports_tool_search,
    );
    let tools = resolve_transcript_tools(messages, support).request_tools;
    if !tools.is_empty() {
        body.insert("tools".into(), Value::Array(convert_responses_tools(&tools, compat.tool_options())?));
    }
    let effort = requested_effort(model, options).and_then(|level| match update_effort {
        Some(effort) => Some(request_effort_baseline.unwrap_or(effort)),
        None => resolve_reasoning_effort(model, level),
    });
    if let Some(effort) = effort {
        let summary = options.reasoning_summary.map_or("auto", ReasoningSummary::as_str);
        body.insert("reasoning".into(), json!({"effort": effort, "summary": summary}));
    }
    Ok(Value::Object(body))
}

/// Codex accepts zstd request bodies on the SSE endpoint, as the official client sends.
pub(super) fn compress_zstd(body: &[u8]) -> Vec<u8> {
    ruzstd::encoding::compress_to_vec(body, ruzstd::encoding::CompressionLevel::Fastest)
}

/// A random version 7 UUID for one-shot WebSocket request ids.
pub(super) fn uuid_v7() -> String {
    let mut bytes = [0u8; 16];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes);
    let millis = crate::types::now_ms().max(0) as u64;
    bytes[..6].copy_from_slice(&millis.to_be_bytes()[2..]);
    bytes[6] = (bytes[6] & 0x0f) | 0x70;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = crate::providers::aws::sigv4::hex(&bytes);
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

#[cfg(test)]
mod summary_tests {
    use super::*;
    use crate::provider_options::ReasoningSummary;
    use crate::providers::mock_server::test_model;

    #[test]
    fn reasoning_summary_applies_to_off_sent_as_effort_none() {
        let mut model = test_model("openai-codex-responses", "openai-codex", "https://chatgpt.com/backend-api");
        model.reasoning = true;
        let messages = [Message::user("hi")];
        let body = |options: &StreamOptions| build_body(&model, &messages, options, None, &BTreeMap::new()).unwrap();
        let options = StreamOptions {
            reasoning: Some(ThinkingLevel::Medium),
            reasoning_summary: Some(ReasoningSummary::Off),
            ..Default::default()
        };
        assert_eq!(body(&options)["reasoning"], json!({"effort": "medium", "summary": "off"}));
        let summary_only = StreamOptions { reasoning_summary: Some(ReasoningSummary::On), ..Default::default() };
        assert_eq!(body(&summary_only)["reasoning"], json!({"effort": "none", "summary": "on"}));
    }

    fn catalog_model(id: &str) -> &'static Model {
        crate::models::builtin_models()
            .iter()
            .find(|model| model.provider == "openai-codex" && model.id == id)
            .unwrap_or_else(|| panic!("openai-codex/{id} is not in the bundled catalog"))
    }

    #[test]
    fn sends_max_as_the_initial_reasoning_effort() {
        let options = StreamOptions { reasoning: Some(ThinkingLevel::Max), ..Default::default() };
        let messages = [Message::user("Hello")];
        let ids = ["gpt-5.6-sol", "gpt-6-astra", "gpt-6-sol", "gpt-6-luna", "gpt-6.1-sol", "gpt-6.1-terra"];
        for id in ids.into_iter().chain(["gpt-6.2-astra", "gpt-6.2-sol", "gpt-6.3-astra"]) {
            let body = build_body(catalog_model(id), &messages, &options, None, &BTreeMap::new()).unwrap();
            assert_eq!(body["reasoning"], json!({"effort": "max", "summary": "auto"}), "{id}");
            assert_eq!(body["input"].as_array().unwrap().len(), 1, "{id}");
        }
    }

    #[test]
    fn fast_mode_requests_the_priority_tier_unless_a_tier_is_set() {
        let mut model = test_model("openai-codex-responses", "openai-codex", "https://chatgpt.com/backend-api");
        let messages = [Message::user("hi")];
        let tier = |model: &Model, options: &StreamOptions| {
            build_body(model, &messages, options, None, &BTreeMap::new()).unwrap().get("service_tier").cloned()
        };
        let fast = StreamOptions { fast: true, ..Default::default() };
        assert_eq!(tier(&model, &fast), None, "no priority tier listed");
        model.compat = Some(json!({"serviceTiers": ["priority"]}));
        assert_eq!(tier(&model, &fast), Some(json!("priority")));
        assert_eq!(tier(&model, &StreamOptions::default()), None);
        let flex = StreamOptions { service_tier: Some("flex".into()), ..fast };
        assert_eq!(tier(&model, &flex), Some(json!("flex")));
    }

    #[test]
    fn additional_tools_models_declare_tools_in_the_input() {
        let mut model = test_model("openai-codex-responses", "openai-codex", "https://chatgpt.com/backend-api");
        model.compat = Some(json!({"supportsMidConvoSystemMessages": true, "supportsAdditionalTools": true}));
        let tool = crate::types::Tool::new("read", "d", json!({"type": "object", "properties": {}}));
        let leading = crate::transcript::create_initial_system_message(Some("prompt"), &[tool]).unwrap();
        let messages = [Message::System(leading), Message::user("hi")];
        let body = build_body(&model, &messages, &StreamOptions::default(), None, &BTreeMap::new()).unwrap();
        assert!(body.get("tools").is_none() && body.get("instructions").is_none());
        assert_eq!(body["input"][0]["type"], "additional_tools");
        assert_eq!(body["input"][0]["tools"][0]["name"], "read");
        assert_eq!(body["input"][1], json!({"role": "developer", "content": "prompt"}));
        assert_eq!(body["input"].as_array().unwrap().len(), 3);
    }
}

#[cfg(test)]
mod persistent_tests {
    use super::*;
    use crate::types::{
        AssistantMessage, ContentBlock, StopReason, ToolCall, ToolResultMessage, UserContent, UserMessage,
    };
    use crate::usage::iso_from_unix;

    const HOUR_MS: i64 = 3_600_000;
    const START_MS: i64 = 1_798_000_000_000;

    fn iso(ms: i64) -> String {
        iso_from_unix(ms / 1000)
    }

    fn transcript(model: &Model, tool_finished_at: i64) -> Vec<Message> {
        let call = ToolCall { id: "call_1|fc_1".into(), name: "bash".into(), ..ToolCall::default() };
        vec![
            Message::User(UserMessage { content: UserContent::Text("Fix the build".into()), timestamp: START_MS }),
            Message::Assistant(AssistantMessage {
                content: vec![ContentBlock::ToolCall(call)],
                api: model.api.clone(),
                provider: model.provider.clone(),
                model: model.id.clone(),
                stop_reason: StopReason::ToolUse,
                ..AssistantMessage::default()
            }),
            Message::ToolResult(ToolResultMessage {
                tool_call_id: "call_1|fc_1".into(),
                tool_name: "bash".into(),
                content: vec![ContentBlock::text("ok")],
                details: None,
                usage: None,
                nested_calls: None,
                is_error: false,
                timestamp: tool_finished_at,
                duration_ms: None,
            }),
        ]
    }

    #[test]
    fn codex_sends_disabled_and_renews_the_deadline_every_twelve_hours() {
        let model = crate::models::builtin_models()
            .iter()
            .find(|model| model.provider == "openai-codex" && model.id == "gpt-6.3-astra")
            .unwrap();
        let options = StreamOptions { reasoning: Some(ThinkingLevel::Persistent), ..StreamOptions::default() };
        let body = |at: i64| build_body(model, &transcript(model, at), &options, None, &BTreeMap::new()).unwrap();
        let developer = |body: &Value| -> Vec<String> {
            let input = body["input"].as_array().unwrap();
            input.iter().filter(|item| item["role"] == "developer").map(|item| item["content"].to_string()).collect()
        };

        let early = body(START_MS + 11 * HOUR_MS);
        assert_eq!(early["reasoning"]["effort"], "disabled");
        let budget = developer(&early);
        assert_eq!(budget.len(), 1, "no renewal before 12 hours: {budget:?}");
        assert!(budget[0].contains(&format!("The task deadline is {}.", iso(START_MS + 24 * HOUR_MS))));

        let late = body(START_MS + 13 * HOUR_MS);
        let input = late["input"].as_array().unwrap();
        assert_eq!(
            input.last().unwrap()["content"],
            format!(
                "The task deadline is now {}. Current time: {}.",
                iso(START_MS + 37 * HOUR_MS),
                iso(START_MS + 13 * HOUR_MS)
            )
        );
        // The renewal follows the tool result, so the input before it is unchanged.
        assert_eq!(input[input.len() - 2]["type"], "function_call_output");
        assert_eq!(input[..input.len() - 1], early["input"].as_array().unwrap()[..]);
    }

    #[test]
    fn ultra_reaches_codex_as_its_agent_effort() {
        let model = crate::models::builtin_models()
            .iter()
            .find(|model| model.provider == "openai-codex" && model.id == "gpt-6.3-astra")
            .unwrap();
        let level = crate::simple_options::request_thinking_level(model, ThinkingLevel::Ultra);
        let options = StreamOptions { reasoning: Some(level), ..StreamOptions::default() };
        let body = build_body(model, &[Message::user("hi")], &options, None, &BTreeMap::new()).unwrap();
        assert_eq!(body["reasoning"]["effort"], "xhigh");
    }
}

#[cfg(test)]
mod persistent_turn_tests {
    use super::*;
    use crate::types::{AssistantMessage, ContentBlock, StopReason, UserContent, UserMessage};

    const START_MS: i64 = 1_798_000_000_000;

    fn user(text: &str, at: i64) -> Message {
        Message::User(UserMessage { content: UserContent::Text(text.into()), timestamp: at })
    }

    fn reply(model: &Model, text: &str, stop_reason: StopReason) -> Message {
        Message::Assistant(AssistantMessage {
            content: vec![ContentBlock::text(text)],
            api: model.api.clone(),
            provider: model.provider.clone(),
            model: model.id.clone(),
            thinking_level: Some(ThinkingLevel::Persistent),
            stop_reason,
            ..AssistantMessage::default()
        })
    }

    fn input(model: &Model, messages: &[Message]) -> Vec<Value> {
        let options = StreamOptions { reasoning: Some(ThinkingLevel::Persistent), ..StreamOptions::default() };
        let body = build_body(model, messages, &options, None, &BTreeMap::new()).unwrap();
        body["input"].as_array().unwrap().clone()
    }

    fn budgets(items: &[Value]) -> usize {
        let budget = |item: &&Value| item["content"].as_str().is_some_and(|text| text.starts_with("# Instructions"));
        items.iter().filter(budget).count()
    }

    #[test]
    fn each_persistent_turn_keeps_its_budget_so_earlier_input_is_unchanged() {
        let model = crate::models::builtin_models()
            .iter()
            .find(|model| model.provider == "openai-codex" && model.id == "gpt-6.3-astra")
            .unwrap();
        let first = [user("one", START_MS)];
        let second = [user("one", START_MS), reply(model, "done", StopReason::Stop), user("two", START_MS + 60_000)];
        let (before, after) = (input(model, &first), input(model, &second));
        assert_eq!(budgets(&after), 2);
        assert_eq!(after[..before.len()], before[..], "the first turn's input stays the same");

        // A steering message within a turn keeps the turn's deadline.
        let steered =
            [user("one", START_MS), reply(model, "working", StopReason::ToolUse), user("also this", START_MS + 1)];
        assert_eq!(budgets(&input(model, &steered)), 1);

        // A turn that ran at another level gets no budget later.
        let mut earlier = reply(model, "done", StopReason::Stop);
        if let Message::Assistant(assistant) = &mut earlier {
            assistant.thinking_level = Some(ThinkingLevel::High);
        }
        assert_eq!(budgets(&input(model, &[user("one", START_MS), earlier, user("two", START_MS + 1)])), 1);

        // An aborted reply ends its turn, so the next prompt starts a new deadline.
        let aborted = [user("one", START_MS), reply(model, "", StopReason::Aborted), user("two", START_MS + 3_600_000)];
        let items = input(model, &aborted);
        let budget =
            items.iter().filter_map(|item| item["content"].as_str()).rfind(|text| text.starts_with("# Instructions"));
        let deadline = crate::usage::iso_from_unix((START_MS + 3_600_000) / 1000 + 86_400);
        assert!(budget.unwrap().ends_with(&format!("The task deadline is {deadline}.")), "{budget:?}");
        assert_eq!(budgets(&items), 2);

        // Leaving persistent keeps the budget of the persistent turn, so the earlier input stays.
        let options = StreamOptions { reasoning: Some(ThinkingLevel::High), ..StreamOptions::default() };
        let high = build_body(model, &second, &options, None, &BTreeMap::new()).unwrap();
        let high = high["input"].as_array().unwrap();
        assert_eq!(budgets(high), 1);
        let persistent_input = input(model, &second);
        let shared = persistent_input.iter().zip(high.iter()).take_while(|(a, b)| a == b).count();
        assert!(shared >= before.len(), "the first turn's input stays when the level changes");
    }
}
