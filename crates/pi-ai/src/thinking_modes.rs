//! Thinking modes (pi-rust extension): Codex `ultra`, Claude Code `ultracode`, and GPT-6.3 Astra
//! `persistent`. A mode is a thinking level that changes how the agent works. Providers receive
//! `ultra` and `ultracode` as the effort they reason at; only the Responses APIs receive
//! `persistent`. A `thinkingLevelMap` entry decides support: `null` turns a mode off, and a value
//! naming an effort level (such as `"ultra": "max"`) sets the effort. Without an entry, the tables
//! below decide, so catalog updates that do not know the modes keep them.

use crate::identity::matches_host;
use crate::simple_options::{MappedLevel, mapped_thinking_level};
use crate::types::{Model, ThinkingLevel};

/// Models with Codex Ultra and the effort Ultra requests: the catalog's
/// `multi_agent_reasoning_effort`, else `max` (Codex model catalog, 2026-12-21).
const ULTRA_EFFORTS: [(&str, ThinkingLevel); 9] = [
    ("gpt-6.3-astra", ThinkingLevel::Xhigh),
    ("gpt-6.2-sol", ThinkingLevel::Xhigh),
    ("gpt-6.2-astra", ThinkingLevel::Xhigh),
    ("gpt-6.1-sol", ThinkingLevel::Xhigh),
    ("gpt-6.1-terra", ThinkingLevel::Xhigh),
    ("gpt-6-astra", ThinkingLevel::Xhigh),
    ("gpt-6-sol", ThinkingLevel::Max),
    ("gpt-5.6-sol", ThinkingLevel::Max),
    ("gpt-5.6-terra", ThinkingLevel::Max),
];

/// Models with persistent reasoning (OpenAI persistent reasoning guide, 2026-12-21).
const PERSISTENT_MODELS: [&str; 1] = ["gpt-6.3-astra"];

/// The catalog id without a host prefix or variant suffix: `openai/gpt-6.3-astra:batch` and
/// `us.openai.gpt-6.3-astra` are `gpt-6.3-astra`.
fn base_model_id(id: &str) -> &str {
    let id = id.rsplit('/').next().unwrap_or(id);
    let id = id.split(':').next().unwrap_or(id);
    id.rsplit_once("openai.").map_or(id, |(_, rest)| rest)
}

/// The APIs that send persistent reasoning: the hosted deadline on the OpenAI and Azure Responses
/// APIs, and Codex's `disabled` effort on the ChatGPT backend.
pub fn persistent_api(model: &Model) -> bool {
    matches!(model.api.as_str(), "openai-responses" | "azure-openai-responses" | "openai-codex-responses")
}

/// Whether `model` offers `mode` when its `thinkingLevelMap` has no entry for it. `efforts` are
/// the effort levels the model supports. Agent services (Cursor, Antigravity) offer only their
/// own levels.
pub(crate) fn offers_mode(model: &Model, mode: ThinkingLevel, efforts: &[ThinkingLevel]) -> bool {
    if matches!(model.api.as_str(), "cursor-agent" | "antigravity-acp" | "acp") {
        return false;
    }
    let id = base_model_id(&model.id);
    match mode {
        ThinkingLevel::Ultra => ULTRA_EFFORTS.iter().any(|(known, _)| *known == id),
        // Claude Code offers ultracode on models with `xhigh` effort.
        ThinkingLevel::Ultracode => {
            model.id.to_ascii_lowercase().contains("claude") && efforts.contains(&ThinkingLevel::Xhigh)
        }
        ThinkingLevel::Persistent => PERSISTENT_MODELS.contains(&id) && persistent_host(model),
        _ => false,
    }
}

/// OpenAI's own APIs: other hosts of the Responses API (Copilot, OpenCode, gateways) may not
/// support the hosted clock or background mode.
fn persistent_host(model: &Model) -> bool {
    match model.api.as_str() {
        "openai-codex-responses" | "azure-openai-responses" => true,
        "openai-responses" => model.provider == "openai" || matches_host(&model.base_url, "api.openai.com"),
        _ => false,
    }
}

/// The effort level `mode` reasons at before clamping: the effort its map entry names, else the
/// Ultra table's effort or `max` for `ultra`, `xhigh` for `ultracode`, and `max` for `persistent`.
pub(crate) fn mode_effort(model: &Model, mode: ThinkingLevel) -> ThinkingLevel {
    if let MappedLevel::Value(value) = mapped_thinking_level(model, mode)
        && let Ok(level) = value.parse::<ThinkingLevel>()
        && !level.is_mode()
    {
        return level;
    }
    match mode {
        ThinkingLevel::Ultra => {
            let id = base_model_id(&model.id);
            ULTRA_EFFORTS.iter().find(|(known, _)| *known == id).map_or(ThinkingLevel::Max, |(_, effort)| *effort)
        }
        ThinkingLevel::Ultracode => ThinkingLevel::Xhigh,
        ThinkingLevel::Persistent => ThinkingLevel::Max,
        level => level,
    }
}

/// The mode that stands in for `mode` on a model without it: `ultra` and `ultracode` both
/// orchestrate other agents at a high effort.
pub(crate) fn sibling_mode(mode: ThinkingLevel) -> Option<ThinkingLevel> {
    match mode {
        ThinkingLevel::Ultra => Some(ThinkingLevel::Ultracode),
        ThinkingLevel::Ultracode => Some(ThinkingLevel::Ultra),
        _ => None,
    }
}

/// Whether the provider sends `mode` itself because its map entry is a native value, such as an
/// ACP agent's own `ultra` option.
pub(crate) fn native_mode_value(model: &Model, mode: ThinkingLevel) -> bool {
    matches!(mapped_thinking_level(model, mode), MappedLevel::Value(value)
        if value.parse::<ThinkingLevel>().is_err() || value == mode.as_str())
}

#[cfg(test)]
#[path = "thinking_modes_tests.rs"]
mod tests;
