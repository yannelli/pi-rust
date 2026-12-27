//! Persistent remote session bindings and the selectors reported by ACP agents.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pi_ai::auth::store_lock::FileLock;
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
    load(agent_dir).unwrap_or_else(|error| {
        eprintln!("Cannot read ACP state: {error}");
        HostState::default()
    })
}

fn load(agent_dir: &Path) -> anyhow::Result<HostState> {
    match std::fs::read(state_path(agent_dir)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(HostState::default()),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn update(
    agent_dir: &Path,
    change: impl FnOnce(&mut HostState) -> anyhow::Result<bool>,
) -> anyhow::Result<HostState> {
    let path = state_path(agent_dir);
    std::fs::create_dir_all(agent_dir.join("acp"))?;
    let _lock = FileLock::acquire_blocking(&path)?;
    let mut state = load(agent_dir)?;
    if change(&mut state)? {
        crate::acp::store::write_atomically(&path, &serde_json::to_string_pretty(&state)?)?;
    }
    Ok(state)
}

pub(super) fn session_key(provider: &str, pi: &str) -> String {
    format!("{provider} {pi}")
}

impl HostState {
    fn ensure_unlinked(&self, provider: &str, id: &str) -> anyhow::Result<()> {
        let prefix = format!("{provider} ");
        if self.sessions.iter().any(|(key, known)| known == id && key.starts_with(&prefix)) {
            anyhow::bail!("This agent session is linked to a pi session.");
        }
        Ok(())
    }
}

pub(crate) fn ensure_unlinked(agent_dir: &Path, provider: &str, id: &str) -> anyhow::Result<()> {
    load(agent_dir)?.ensure_unlinked(provider, id)
}

/// Repeat the import check while holding the same lock as other pi processes.
pub(crate) fn bind_session(agent_dir: &Path, provider: &str, pi: &str, remote: Option<String>) -> anyhow::Result<()> {
    update(agent_dir, |state| {
        let key = session_key(provider, pi);
        if let Some(id) = remote {
            state.ensure_unlinked(provider, &id)?;
            state.sessions.insert(key, id);
            Ok(true)
        } else {
            Ok(state.sessions.remove(&key).is_some())
        }
    })
    .map(|_| ())
}

impl HostState {
    pub(super) fn update_thinking(&mut self, info: &SessionInfo, selected: &str, current: Option<&str>) -> bool {
        let provider = &info.provider;
        let thought = info.selectors.iter().find(|selector| selector.category == "thought_level");
        let mut changed = false;
        if selected.is_empty() || selected == DEFAULT_MODEL {
            changed = self.thinking.insert(provider.clone(), thought.is_some()) != Some(thought.is_some());
            changed |= set_choices(&mut self.thought_levels, provider, thought);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acp_bindings_reject_duplicate_imports_per_provider() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        bind_session(root, "a", "first", Some("remote".into())).unwrap();
        assert!(ensure_unlinked(root, "a", "remote").is_err());
        assert!(bind_session(root, "a", "second", Some("remote".into())).is_err());
        bind_session(root, "b", "second", Some("remote".into())).unwrap();
        let state = read_state(root);
        assert_eq!(state.sessions.len(), 2);
        assert_eq!(state.sessions["a first"], "remote");
        bind_session(root, "a", "first", None).unwrap();
        ensure_unlinked(root, "a", "remote").unwrap();
    }
}
