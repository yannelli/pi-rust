//! Request option helpers shared by adapters: output caps, thinking budgets and levels,
//! sampling parameters, and cache retention. Port of upstream `api/simple-options.ts`,
//! `api/openai-prompt-cache.ts`, and the thinking level helpers of `models.ts`.

use std::collections::BTreeMap;

use crate::estimate::estimate_context_tokens;
use crate::identity::matches_host;
use crate::registry::{CacheRetention, ThinkingBudgets};
use crate::thinking_modes;
use crate::types::{JsonObject, Message, Model, ThinkingLevel};

/// Tokens kept free below the context window when capping the output.
pub const CONTEXT_SAFETY_TOKENS: u64 = 4096;
/// Tokens always left for the answer when a thinking budget shares the response ceiling.
pub const MIN_ANSWER_TOKENS: u64 = 1024;
pub const OPENAI_PROMPT_CACHE_KEY_MAX_LENGTH: usize = 64;

pub const DEFAULT_THINKING_BUDGETS: ThinkingBudgets =
    ThinkingBudgets { minimal: Some(1024), low: Some(2048), medium: Some(8192), high: Some(16384) };

/// OpenRouter counts the input with its own tokenizer and rejects input + max_tokens above the
/// window before routing. It counted prose up to 12% above the provider's count (#10497).
const CONTEXT_SAFETY_RATIO: f64 = 0.15;
/// The 15% margin is kept only while it leaves at least this much output. Otherwise (a nearly full
/// large window, or any small window such as a 32k local model) only the fixed margin is kept, and
/// output is capped at this size so an OpenRouter overcount still fits for a while before compaction.
const MIN_OUTPUT_WITH_RATIO_MARGIN: u64 = 32768;

/// Fit `max_tokens` into the context window, leaving room for the input being counted higher
/// than estimated.
pub fn clamp_max_tokens_to_context(model: &Model, messages: &[Message], max_tokens: u64) -> u64 {
    if model.context_window == 0 {
        return max_tokens.max(1);
    }
    let input = estimate_context_tokens(messages).tokens;
    let margin = CONTEXT_SAFETY_TOKENS.max((input as f64 * CONTEXT_SAFETY_RATIO).ceil() as u64);
    let mut room = model.context_window.saturating_sub(input + margin);
    if room < MIN_OUTPUT_WITH_RATIO_MARGIN {
        room = MIN_OUTPUT_WITH_RATIO_MARGIN.min(model.context_window.saturating_sub(input + CONTEXT_SAFETY_TOKENS));
    }
    max_tokens.min(room.max(1))
}

/// How `model.thinking_level_map` treats a level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MappedLevel<'a> {
    /// No entry: the provider default applies.
    Default,
    /// `null`: the level is unsupported.
    Unsupported,
    /// A provider-native value.
    Value(&'a str),
}

pub fn mapped_thinking_level(model: &Model, level: ThinkingLevel) -> MappedLevel<'_> {
    match model.thinking_level_map.as_ref().and_then(|map| map.get(level.as_str())) {
        None => MappedLevel::Default,
        Some(None) => MappedLevel::Unsupported,
        Some(Some(value)) => MappedLevel::Value(value),
    }
}

/// The provider value for `level`: the mapped value, or the level name when unmapped.
/// `None` when the map marks the level unsupported.
pub fn provider_thinking_value(model: &Model, level: ThinkingLevel) -> Option<String> {
    match mapped_thinking_level(model, level) {
        MappedLevel::Default => Some(level.as_str().to_string()),
        MappedLevel::Unsupported => None,
        MappedLevel::Value(value) => Some(value.to_string()),
    }
}

/// Levels `model` accepts: `off` only without reasoning; `xhigh` and `max` need a map entry.
/// Modes need a map entry or a model the [`crate::thinking_modes`] tables list.
pub fn supported_thinking_levels(model: &Model) -> Vec<ThinkingLevel> {
    if !model.reasoning {
        return vec![ThinkingLevel::Off];
    }
    let mut levels: Vec<ThinkingLevel> = ThinkingLevel::EFFORTS
        .into_iter()
        .filter(|level| match mapped_thinking_level(model, *level) {
            MappedLevel::Unsupported => false,
            MappedLevel::Default => !matches!(level, ThinkingLevel::Xhigh | ThinkingLevel::Max),
            MappedLevel::Value(_) => true,
        })
        .collect();
    let modes = ThinkingLevel::ALL.into_iter().filter(|level| level.is_mode());
    let offered: Vec<ThinkingLevel> = modes
        .filter(|mode| match mapped_thinking_level(model, *mode) {
            MappedLevel::Unsupported => false,
            MappedLevel::Default => thinking_modes::offers_mode(model, *mode, &levels),
            // Only the Responses APIs can send persistent reasoning.
            MappedLevel::Value(_) => *mode != ThinkingLevel::Persistent || thinking_modes::persistent_api(model),
        })
        .collect();
    levels.extend(offered);
    levels
}

/// The nearest supported level: the requested one, else the next higher effort, else the next
/// lower. A mode the model lacks becomes its sibling mode, else the effort it reasons at; an
/// effort never becomes a mode.
pub fn clamp_thinking_level(model: &Model, level: ThinkingLevel) -> ThinkingLevel {
    let available = supported_thinking_levels(model);
    if available.contains(&level) {
        return level;
    }
    let effort = if level.is_mode() {
        if let Some(sibling) = thinking_modes::sibling_mode(level).filter(|sibling| available.contains(sibling)) {
            return sibling;
        }
        thinking_modes::mode_effort(model, level)
    } else {
        level
    };
    nearest_effort(&available, effort)
}

fn nearest_effort(available: &[ThinkingLevel], level: ThinkingLevel) -> ThinkingLevel {
    let all = ThinkingLevel::EFFORTS;
    let index = all.iter().position(|candidate| *candidate == level).unwrap_or_default();
    all[index..]
        .iter()
        .chain(all[..index].iter().rev())
        .find(|candidate| available.contains(candidate))
        .copied()
        .unwrap_or(ThinkingLevel::Off)
}

/// The level a provider receives for `level`: the clamped level, with `ultra` and `ultracode`
/// replaced by the effort they reason at, unless the map gives the mode a native value.
/// `persistent` stays: the Responses APIs send it themselves.
pub fn request_thinking_level(model: &Model, level: ThinkingLevel) -> ThinkingLevel {
    let level = clamp_thinking_level(model, level);
    if !matches!(level, ThinkingLevel::Ultra | ThinkingLevel::Ultracode)
        || thinking_modes::native_mode_value(model, level)
    {
        return level;
    }
    effort_thinking_level(model, level)
}

/// `level` for a one-shot request such as a summary: a mode becomes the effort it reasons at on
/// `model`; an effort level stays as it is.
pub fn effort_thinking_level(model: &Model, level: ThinkingLevel) -> ThinkingLevel {
    if !level.is_mode() {
        return level;
    }
    let level = clamp_thinking_level(model, level);
    if !level.is_mode() {
        return level;
    }
    nearest_effort(&supported_thinking_levels(model), thinking_modes::mode_effort(model, level))
}

/// Anthropic models with fast mode (`speed: "fast"`) on the Claude API.
const ANTHROPIC_FAST_MODELS: [&str; 5] =
    ["claude-fable-5-2", "claude-mythos-5-2", "claude-opus-5-5", "claude-opus-5", "claude-opus-4-8"];

/// OpenAI API models with a Fast price (`service_tier: "priority"`), from the pricing page on
/// 2026-12-12.
const OPENAI_FAST_MODELS: [&str; 24] = [
    "gpt-6.3-astra",
    "gpt-6.2-astra",
    "gpt-6.2-sol",
    "gpt-6.1-sol",
    "gpt-6.1-terra",
    "gpt-6-astra",
    "gpt-6-sol",
    "gpt-6-luna",
    "gpt-5.6-sol",
    "gpt-5.6-terra",
    "gpt-5.6-luna",
    "gpt-5.5",
    "gpt-5.4",
    "gpt-5.4-mini",
    "gpt-5.3-codex",
    "gpt-5.2",
    "gpt-5.1",
    "gpt-5",
    "gpt-5-mini",
    "gpt-4.1",
    "gpt-4.1-mini",
    "gpt-4o",
    "gpt-4o-mini",
    "o3",
];

/// Whether `model` goes to the vendor's own API: the vendor's provider id, or an account under
/// another id (such as `anthropic-2`) with the vendor's API host.
fn first_party(model: &Model, provider: &str, host: &str) -> bool {
    model.provider == provider || matches_host(&model.base_url, host)
}

/// Whether `model` has a fast mode (pi-rust extension). A `compat.fastMode` bool decides;
/// otherwise Anthropic's and OpenAI's fast models, every xAI model, Codex models that offer the
/// `priority` service tier, and Cursor models with fast variants have one.
pub fn supports_fast(model: &Model) -> bool {
    let compat = model.compat.as_ref();
    if let Some(fast) = compat.and_then(|compat| compat.get("fastMode")).and_then(serde_json::Value::as_bool) {
        return fast;
    }
    let id = model.id.as_str();
    match model.api.as_str() {
        "anthropic-messages" => {
            first_party(model, "anthropic", "api.anthropic.com") && ANTHROPIC_FAST_MODELS.contains(&id)
        }
        "openai-responses" => {
            first_party(model, "xai", "api.x.ai")
                || (first_party(model, "openai", "api.openai.com") && OPENAI_FAST_MODELS.contains(&id))
        }
        "openai-codex-responses" => compat
            .and_then(|compat| compat.get("serviceTiers"))
            .and_then(serde_json::Value::as_array)
            .is_some_and(|tiers| tiers.iter().any(|tier| tier == "priority")),
        "cursor-agent" => {
            compat.is_some_and(|compat| compat.get("cursorFast").is_some_and(serde_json::Value::is_object))
        }
        _ => false,
    }
}

/// Model sampling parameters, then the ones for the effective thinking level, then the request's.
pub fn resolve_sampling_params(
    model: &Model,
    level: ThinkingLevel,
    request: Option<&JsonObject>,
) -> Option<JsonObject> {
    let effective = clamp_thinking_level(model, level);
    let by_level = model.sampling_params_by_thinking_level.as_ref().and_then(|map| map.get(effective.as_str()));
    if model.sampling_params.is_none() && by_level.is_none() && request.is_none() {
        return None;
    }
    let mut merged = JsonObject::new();
    for source in [model.sampling_params.as_ref(), by_level, request].into_iter().flatten() {
        merged.extend(source.iter().map(|(key, value)| (key.clone(), value.clone())));
    }
    Some(merged)
}

/// `xhigh`, `max`, and the modes map to `high` for budget-based thinking.
pub fn clamp_reasoning(level: ThinkingLevel) -> ThinkingLevel {
    match level {
        ThinkingLevel::Xhigh
        | ThinkingLevel::Max
        | ThinkingLevel::Ultra
        | ThinkingLevel::Ultracode
        | ThinkingLevel::Persistent => ThinkingLevel::High,
        level => level,
    }
}

/// Token budget for `level`, from `custom` budgets over the defaults.
pub fn thinking_budget_for_level(level: ThinkingLevel, custom: Option<&ThinkingBudgets>) -> u64 {
    let pick = |budgets: &ThinkingBudgets| match clamp_reasoning(level) {
        ThinkingLevel::Off | ThinkingLevel::Minimal => budgets.minimal,
        ThinkingLevel::Low => budgets.low,
        ThinkingLevel::Medium => budgets.medium,
        _ => budgets.high,
    };
    custom.and_then(pick).or_else(|| pick(&DEFAULT_THINKING_BUDGETS)).unwrap_or(1024)
}

/// Cap a thinking budget so at least [`MIN_ANSWER_TOKENS`] remain under `ceiling`.
pub fn clamp_thinking_budget_to_answer_room(budget: u64, ceiling: u64) -> u64 {
    budget.min(ceiling.saturating_sub(MIN_ANSWER_TOKENS))
}

/// `(max_tokens, thinking_budget)` when thinking shares the output cap. Without a caller cap
/// the model cap applies and thinking fits inside it.
pub fn adjust_max_tokens_for_thinking(
    base_max_tokens: Option<u64>,
    model_max_tokens: u64,
    level: ThinkingLevel,
    custom: Option<&ThinkingBudgets>,
) -> (u64, u64) {
    let mut budget = thinking_budget_for_level(level, custom);
    let max_tokens = match base_max_tokens {
        None => model_max_tokens,
        Some(base) => (base + budget).min(model_max_tokens),
    };
    if max_tokens <= budget {
        budget = clamp_thinking_budget_to_answer_room(budget, max_tokens);
    }
    (max_tokens, budget)
}

/// A provider-scoped value from `env`, else the process environment. Empty values count as unset.
pub fn provider_env_value(name: &str, env: &BTreeMap<String, String>) -> Option<String> {
    env.get(name)
        .filter(|value| !value.is_empty())
        .cloned()
        .or_else(|| std::env::var(name).ok().filter(|value| !value.is_empty()))
}

/// The requested retention, else `long` when `PI_CACHE_RETENTION=long`, else `short`.
pub fn resolve_cache_retention(requested: Option<CacheRetention>, env: &BTreeMap<String, String>) -> CacheRetention {
    requested.unwrap_or_else(|| match provider_env_value("PI_CACHE_RETENTION", env).as_deref() {
        Some("long") => CacheRetention::Long,
        _ => CacheRetention::Short,
    })
}

/// OpenAI rejects prompt cache keys longer than 64 characters.
pub fn clamp_openai_prompt_cache_key(key: &str) -> String {
    key.chars().take(OPENAI_PROMPT_CACHE_KEY_MAX_LENGTH).collect()
}

#[cfg(test)]
#[path = "simple_options_tests.rs"]
mod tests;
