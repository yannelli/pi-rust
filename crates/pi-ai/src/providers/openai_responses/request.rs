//! Request body for `openai-responses`, ported from upstream `api/openai-responses.ts`
//! (`buildParams`) with the `streamSimple` option mapping.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::convert::{ConvertOptions, convert_messages, responses_tool_support};
use super::persistent::{DISABLED_EFFORT, PersistentWire, add_clock_tool, hosted_reasoning};
use crate::identity::matches_host;
use crate::provider_options::ReasoningSummary;
use crate::providers::common::{compat_bool, compat_str};
use crate::providers::constrained_sampling::{
    ResponsesToolOptions, convert_responses_tools, grammar_tool_input_properties,
};
use crate::registry::{CacheRetention, StreamOptions};
use crate::simple_options::{
    MappedLevel, clamp_max_tokens_to_context, clamp_openai_prompt_cache_key, clamp_thinking_level,
    mapped_thinking_level, provider_thinking_value, resolve_cache_retention, resolve_sampling_params, supports_fast,
};
use crate::transcript::{declared_tools, resolve_transcript_tools};
use crate::types::{Message, Model, ThinkingLevel};

/// OpenAI rejects `max_output_tokens` below 16.
const MIN_OUTPUT_TOKENS: u64 = 16;
/// Fixed `reasoning.effort` while `configuration_update` items carry the thinking level.
const CONFIGURATION_UPDATE_REQUEST_EFFORT: &str = "medium";

/// The requested service tier, else `priority` in fast mode on a model that has it.
pub(crate) fn service_tier(model: &Model, options: &StreamOptions) -> Option<String> {
    options.service_tier.clone().or_else(|| (options.fast && supports_fast(model)).then(|| "priority".into()))
}

/// Resolved `OpenAIResponsesCompat` flags with upstream defaults.
pub(crate) struct Compat {
    pub supports_mid_convo_system_messages: bool,
    pub session_affinity_format: String,
    pub supports_long_cache_retention: bool,
    pub supports_strict_mode: bool,
    pub supports_openai_grammar_tools: bool,
    pub supports_additional_tools: bool,
    pub supports_tool_search: bool,
    pub supports_explicit_prompt_cache_mode: bool,
    pub supports_max_output_tokens: bool,
    pub supports_mid_convo_effort: bool,
}

impl Compat {
    pub fn resolve(model: &Model) -> Self {
        let flag = |key: &str, default: bool| compat_bool(model, key).unwrap_or(default);
        let openrouter = model.provider == "openrouter" || model.base_url.contains("openrouter.ai");
        let detected = if openrouter { "openrouter" } else { "openai" };
        Self {
            supports_mid_convo_system_messages: flag("supportsMidConvoSystemMessages", false),
            session_affinity_format: compat_str(model, "sessionAffinityFormat").unwrap_or(detected).to_string(),
            supports_long_cache_retention: flag("supportsLongCacheRetention", true),
            supports_strict_mode: flag("supportsStrictMode", false),
            supports_openai_grammar_tools: flag("supportsOpenAIGrammarTools", false),
            supports_additional_tools: flag("supportsAdditionalTools", false),
            supports_tool_search: flag("supportsToolSearch", false),
            supports_explicit_prompt_cache_mode: flag("supportsExplicitPromptCacheMode", false),
            supports_max_output_tokens: flag("supportsMaxOutputTokens", true),
            supports_mid_convo_effort: flag("supportsMidConvoEffort", false),
        }
    }
}

/// OpenAI API keys start with `sk-`; another credential sent to OpenAI is a Sign in with ChatGPT token.
fn chatgpt_sign_in(model: &Model, options: &StreamOptions) -> bool {
    model.provider == "openai"
        && model.base_url == "https://api.openai.com/v1"
        && options.api_key.as_deref().is_some_and(|key| !key.starts_with("sk-"))
}

/// Effort to send in `configuration_update` items, or `None` to send it as `reasoning.effort`.
/// Sign in with ChatGPT rejects the items.
/// Hosted persistent reasoning has no effort to carry.
pub(crate) fn configuration_update_effort(model: &Model, options: &StreamOptions, compat: &Compat) -> Option<String> {
    if !compat.supports_mid_convo_effort || chatgpt_sign_in(model, options) {
        return None;
    }
    let level = reasoning_effort(model, options).filter(|level| *level != ThinkingLevel::Persistent)?;
    Some(effort_value(model, level))
}

/// How persistent reasoning travels when the request uses it: Sign in with ChatGPT rejects the
/// hosted clock, so it takes the harness wire; an API key takes the hosted deadline. Any provider
/// id on the OpenAI API host counts, as persistent support does.
pub(crate) fn persistent_wire(model: &Model, options: &StreamOptions) -> Option<PersistentWire> {
    (reasoning_effort(model, options)? == ThinkingLevel::Persistent).then(|| {
        let first_party = model.provider == "openai" || matches_host(&model.base_url, "api.openai.com");
        let api_key = options.api_key.as_deref().is_some_and(|key| key.starts_with("sk-"));
        if first_party && !api_key { PersistentWire::Harness } else { PersistentWire::Hosted }
    })
}

/// The `reasoning.effort` value of `level`. Persistent reasoning on the harness wire is
/// `disabled` unless the map names another wire value.
fn effort_value(model: &Model, level: ThinkingLevel) -> String {
    match (level, mapped_thinking_level(model, level)) {
        (ThinkingLevel::Persistent, MappedLevel::Value(value)) if value != level.as_str() => value.to_string(),
        (ThinkingLevel::Persistent, _) => DISABLED_EFFORT.to_string(),
        _ => provider_thinking_value(model, level).unwrap_or_else(|| level.as_str().to_string()),
    }
}

/// The effort to request: the clamped level, `None` when off.
pub(crate) fn reasoning_effort(model: &Model, options: &StreamOptions) -> Option<ThinkingLevel> {
    let level = clamp_thinking_level(model, options.reasoning?);
    (level != ThinkingLevel::Off).then_some(level)
}

/// Grammar tools by name with their input property, for the request and its stream.
pub(crate) fn grammar_properties(messages: &[Message], compat: &Compat) -> Result<BTreeMap<String, String>, String> {
    let properties = grammar_tool_input_properties(&declared_tools(messages), compat.supports_openai_grammar_tools)?;
    Ok(properties.into_iter().collect())
}

/// Build the body from a resolved transcript (`messages` starts with the leading system message).
pub(crate) fn build_body(
    model: &Model,
    messages: &[Message],
    options: &StreamOptions,
    compat: &Compat,
    grammar: &BTreeMap<String, String>,
) -> Result<Value, String> {
    let support = responses_tool_support(
        compat.supports_mid_convo_system_messages,
        compat.supports_additional_tools,
        compat.supports_tool_search,
    );
    let tools = resolve_transcript_tools(messages, support);
    let tool_options = ResponsesToolOptions {
        supports_strict_mode: compat.supports_strict_mode,
        supports_openai_grammar_tools: compat.supports_openai_grammar_tools,
        ..ResponsesToolOptions::default()
    };
    let convert = ConvertOptions {
        supports_mid_convo_system_messages: compat.supports_mid_convo_system_messages,
        supports_additional_tools: compat.supports_additional_tools,
        supports_tool_search: compat.supports_tool_search,
        grammar_tool_input_properties: grammar.clone(),
        tool_options,
        configuration_update_effort: configuration_update_effort(model, options, compat),
        persistent: persistent_wire(model, options),
        harness_deadlines: persistent_wire(model, options) == Some(PersistentWire::Harness)
            || chatgpt_sign_in(model, options),
        ..ConvertOptions::default()
    };
    let retention = resolve_cache_retention(options.cache_retention, &options.env);
    let omit_unsupported = chatgpt_sign_in(model, options);
    let mut body = Map::new();
    body.insert("model".into(), json!(model.id));
    body.insert("input".into(), Value::Array(convert_messages(model, messages, &convert)?));
    body.insert("stream".into(), json!(true));
    if let (Some(session), false) = (&options.session_id, retention == CacheRetention::None) {
        body.insert("prompt_cache_key".into(), json!(clamp_openai_prompt_cache_key(session)));
    }
    let long = retention == CacheRetention::Long && compat.supports_long_cache_retention;
    if !omit_unsupported && long && !compat.supports_explicit_prompt_cache_mode {
        body.insert("prompt_cache_retention".into(), json!("24h"));
    }
    if !omit_unsupported && compat.supports_explicit_prompt_cache_mode {
        if retention == CacheRetention::None {
            body.insert("prompt_cache_options".into(), json!({"mode": "explicit"}));
        } else if long {
            body.insert("prompt_cache_options".into(), json!({"ttl": "30m"}));
        }
    }
    body.insert("store".into(), json!(false));
    let max_tokens = clamp_max_tokens_to_context(model, messages, options.max_tokens.unwrap_or(model.max_tokens));
    if max_tokens > 0 && compat.supports_max_output_tokens && !omit_unsupported {
        body.insert("max_output_tokens".into(), json!(max_tokens.max(MIN_OUTPUT_TOKENS)));
    }
    if let (Some(temperature), false) = (options.temperature, omit_unsupported) {
        body.insert("temperature".into(), json!(temperature));
    }
    if let Some(tier) = service_tier(model, options) {
        body.insert("service_tier".into(), json!(tier));
    }
    if !tools.request_tools.is_empty() {
        body.insert("tools".into(), Value::Array(convert_responses_tools(&tools.request_tools, tool_options)?));
    }
    if let Some(choice) = &options.tool_choice {
        body.insert("tool_choice".into(), json!(choice));
    }
    let effort = reasoning_effort(model, options);
    let summary = options.reasoning_summary.map_or("auto", ReasoningSummary::as_str);
    let summary_only = effort.is_none() && options.reasoning_summary.is_some();
    if model.reasoning {
        match effort {
            Some(_) if convert.persistent == Some(PersistentWire::Hosted) => {
                body.insert("reasoning".into(), hosted_reasoning(summary));
                body.insert("include".into(), json!(["reasoning.encrypted_content"]));
                add_clock_tool(&mut body);
                // A background response streams keepalives and resumes after a dropped connection.
                body.insert("background".into(), json!(true));
            }
            Some(level) => {
                let effort = match convert.configuration_update_effort {
                    Some(_) => CONFIGURATION_UPDATE_REQUEST_EFFORT.to_string(),
                    None => effort_value(model, level),
                };
                body.insert("reasoning".into(), json!({"effort": effort, "summary": summary}));
                body.insert("include".into(), json!(["reasoning.encrypted_content"]));
            }
            None if summary_only => {
                body.insert("reasoning".into(), json!({"effort": "medium", "summary": summary}));
                body.insert("include".into(), json!(["reasoning.encrypted_content"]));
            }
            None if model.provider != "github-copilot" => match mapped_thinking_level(model, ThinkingLevel::Off) {
                MappedLevel::Unsupported => {}
                MappedLevel::Default => {
                    body.insert("reasoning".into(), json!({"effort": "none"}));
                }
                MappedLevel::Value(value) => {
                    body.insert("reasoning".into(), json!({"effort": value}));
                }
            },
            None => {}
        }
        if model.provider == "xai" {
            body.insert("include".into(), json!(["reasoning.encrypted_content"]));
        }
    }
    let level = effort.or(summary_only.then_some(ThinkingLevel::Medium)).unwrap_or(ThinkingLevel::Off);
    if let Some(sampling) = resolve_sampling_params(model, level, options.sampling_params.as_ref()) {
        body.extend(sampling);
    }
    Ok(Value::Object(body))
}

#[cfg(test)]
mod summary_tests {
    use super::*;
    use crate::providers::mock_server::test_model;

    fn body(model: &Model, options: &StreamOptions) -> Value {
        let messages = [Message::user("hi")];
        build_body(model, &messages, options, &Compat::resolve(model), &BTreeMap::new()).unwrap()
    }

    #[test]
    fn reasoning_summary_sets_the_summary_and_defaults_effort_to_medium() {
        let model = test_model("openai-responses", "openai", "https://api.openai.com/v1");
        let summary_only = StreamOptions { reasoning_summary: Some(ReasoningSummary::Concise), ..Default::default() };
        let request = body(&model, &summary_only);
        assert_eq!(request["reasoning"], json!({"effort": "medium", "summary": "concise"}));
        assert_eq!(request["include"], json!(["reasoning.encrypted_content"]));
        let with_effort = StreamOptions {
            reasoning: Some(ThinkingLevel::High),
            reasoning_summary: Some(ReasoningSummary::Detailed),
            ..Default::default()
        };
        assert_eq!(body(&model, &with_effort)["reasoning"], json!({"effort": "high", "summary": "detailed"}));
        let plain = StreamOptions { reasoning: Some(ThinkingLevel::Low), ..Default::default() };
        assert_eq!(body(&model, &plain)["reasoning"], json!({"effort": "low", "summary": "auto"}));
        assert_eq!(body(&model, &StreamOptions::default())["reasoning"], json!({"effort": "none"}));
    }

    #[test]
    fn fast_mode_requests_the_priority_tier_unless_a_tier_is_set() {
        let fast = StreamOptions { fast: true, ..Default::default() };
        let tier = |model: &Model, options: &StreamOptions| body(model, options).get("service_tier").cloned();
        let gpt =
            Model { id: "gpt-6.2-sol".into(), ..test_model("openai-responses", "openai", "https://api.openai.com/v1") };
        assert_eq!(tier(&gpt, &fast), Some(json!("priority")));
        assert_eq!(tier(&gpt, &StreamOptions::default()), None);
        let flex = StreamOptions { service_tier: Some("flex".into()), ..fast.clone() };
        assert_eq!(tier(&gpt, &flex), Some(json!("flex")));
        let nano = Model { id: "gpt-5-nano".into(), ..gpt };
        assert_eq!(tier(&nano, &fast), None, "no Fast tier");
        let grok = Model { id: "grok-4.7".into(), ..test_model("openai-responses", "xai", "https://api.x.ai/v1") };
        assert_eq!(tier(&grok, &fast), Some(json!("priority")));
    }
}
