//! Persistent ACP sessions and advertised capabilities.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pi_ai::providers::acp::{AgentCommand, Choice, DEFAULT_MODEL, Selector, SessionInfo};
use serde::{Deserialize, Serialize};

/// `<agent_dir>/acp/state.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostState {
    /// `"<provider> <pi session>"` to the ACP session ID.
    #[serde(default)]
    pub sessions: BTreeMap<String, String>,
    /// The models each provider advertised in its last session.
    #[serde(default)]
    pub models: BTreeMap<String, Vec<Choice>>,
    /// Whether the agent default has a `thought_level` selector.
    #[serde(default)]
    pub thinking: BTreeMap<String, bool>,
    /// The agent default's choices, including caches written before per-model discovery.
    #[serde(default)]
    pub thought_levels: BTreeMap<String, Vec<Choice>>,
    /// Choices reported for individual models, keyed by provider and model ID.
    #[serde(default)]
    pub model_thought_levels: BTreeMap<String, BTreeMap<String, Vec<Choice>>>,
    /// The slash commands each provider advertised in its last session.
    #[serde(default)]
    pub commands: BTreeMap<String, Vec<AgentCommand>>,
    /// The context window per provider and model ID, from `usage_update`.
    #[serde(default)]
    pub context: BTreeMap<String, BTreeMap<String, u64>>,
    /// Whether each provider accepts images.
    #[serde(default)]
    pub images: BTreeMap<String, bool>,
}

pub fn state_path(agent_dir: &Path) -> PathBuf {
    agent_dir.join("acp").join("state.json")
}

pub fn read_state(agent_dir: &Path) -> HostState {
    let text = std::fs::read_to_string(state_path(agent_dir)).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

pub(super) fn write_state(agent_dir: &Path, state: &HostState) {
    let path = state_path(agent_dir);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(state) {
        let _ = std::fs::write(path, text);
    }
}

impl HostState {
    pub(super) fn update_thinking(&mut self, info: &SessionInfo, current: Option<&str>) -> bool {
        let provider = &info.provider;
        let thought = info.selectors.iter().find(|selector| selector.category == "thought_level");
        let mut changed = false;
        if info.pi_model.is_empty() || info.pi_model == DEFAULT_MODEL {
            changed = self.thinking.insert(provider.clone(), thought.is_some()) != Some(thought.is_some());
            changed |= set_choices(&mut self.thought_levels, provider, thought);
        }
        // During a switch pi_model still names the last turn. The selector describes the new model.
        let model = current.unwrap_or(&info.pi_model);
        if !model.is_empty() && model != DEFAULT_MODEL {
            let levels = self.model_thought_levels.entry(provider.clone()).or_default();
            changed |= set_choices(levels, model, thought);
        }
        changed
    }
}

fn set_choices(cache: &mut BTreeMap<String, Vec<Choice>>, key: &str, thought: Option<&Selector>) -> bool {
    match thought {
        Some(selector) if cache.get(key) != Some(&selector.choices) => {
            cache.insert(key.to_string(), selector.choices.clone());
            true
        }
        None => cache.remove(key).is_some(),
        _ => false,
    }
}
