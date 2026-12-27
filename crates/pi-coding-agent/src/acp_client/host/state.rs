//! Persistent remote session bindings and the selectors reported by ACP agents.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pi_ai::auth::store_lock::FileLock;
use pi_ai::providers::acp::{AgentCommand, Choice};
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
    /// Providers whose agent has a `thought_level` selector.
    #[serde(default)]
    pub thinking: BTreeMap<String, bool>,
    /// The values of each provider's `thought_level` selector, for the pi thinking levels.
    #[serde(default)]
    pub thought_levels: BTreeMap<String, Vec<Choice>>,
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
) -> anyhow::Result<()> {
    let path = state_path(agent_dir);
    std::fs::create_dir_all(agent_dir.join("acp"))?;
    let _lock = FileLock::acquire_blocking(&path)?;
    let mut state = load(agent_dir)?;
    if change(&mut state)? {
        crate::acp::store::write_atomically(&path, &serde_json::to_string_pretty(&state)?)?;
    }
    Ok(())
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
