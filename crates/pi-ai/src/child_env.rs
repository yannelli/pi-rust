//! The environment overlay applied to child processes, standing in for upstream's mutations of
//! `process.env`: the workspace forbids `unsafe`, so `std::env::set_var` and `remove_var` are out.

use std::collections::BTreeMap;
use std::sync::{LazyLock, RwLock};

/// Variable name to its value, or `None` when pi took it out of its environment.
static CHILD_PROCESS_ENV: LazyLock<RwLock<BTreeMap<String, Option<String>>>> = LazyLock::new(Default::default);

fn overlay() -> BTreeMap<String, Option<String>> {
    CHILD_PROCESS_ENV.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

fn update(name: String, value: Option<String>) {
    CHILD_PROCESS_ENV.write().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(name, value);
}

/// Set a variable passed to every child process this program starts (bash commands,
/// `!command` config values). Used for process markers such as `AI_AGENT=pi`.
pub fn set_child_process_env(name: impl Into<String>, value: impl Into<String>) {
    update(name.into(), Some(value.into()));
}

/// Keep `name` out of every child process and out of [`process_env`], as upstream's
/// `delete process.env[name]`.
pub fn remove_child_process_env(name: impl Into<String>) {
    update(name.into(), None);
}

/// Variables set with [`set_child_process_env`].
pub fn child_process_env() -> BTreeMap<String, String> {
    overlay().into_iter().filter_map(|(name, value)| Some((name, value?))).collect()
}

/// Variables removed with [`remove_child_process_env`].
pub fn removed_child_process_env() -> Vec<String> {
    overlay().into_iter().filter_map(|(name, value)| value.is_none().then_some(name)).collect()
}

/// The whole environment as seen by this process: the real environment with the child overlay
/// on top, as upstream's mutated `process.env`. Variables that are not UTF-8 are left out.
pub fn process_env() -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect();
    for (name, value) in overlay() {
        match value {
            Some(value) => env.insert(name, value),
            None => env.remove(&name),
        };
    }
    env
}

/// Value of `name` as seen by this process: the child overlay first, then the real environment.
pub fn process_env_value(name: &str) -> Option<String> {
    match CHILD_PROCESS_ENV.read().unwrap_or_else(|poisoned| poisoned.into_inner()).get(name) {
        Some(value) => value.clone(),
        None => std::env::var(name).ok(),
    }
}

/// Gives a command the child overlay: the variables set with [`set_child_process_env`], without
/// the ones removed with [`remove_child_process_env`]. Apply it before the command's own `env`
/// calls so those win.
pub trait ChildProcessEnv {
    fn child_process_env(&mut self) -> &mut Self;
}

impl ChildProcessEnv for std::process::Command {
    fn child_process_env(&mut self) -> &mut Self {
        for (name, value) in overlay() {
            match value {
                Some(value) => self.env(name, value),
                None => self.env_remove(name),
            };
        }
        self
    }
}

impl ChildProcessEnv for tokio::process::Command {
    fn child_process_env(&mut self) -> &mut Self {
        for (name, value) in overlay() {
            match value {
                Some(value) => self.env(name, value),
                None => self.env_remove(name),
            };
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removed_variables_leave_the_process_env_and_child_commands() {
        let name = "PI_CHILD_ENV_REMOVAL_TEST";
        set_child_process_env(name, "set");
        assert_eq!(process_env_value(name).as_deref(), Some("set"));
        remove_child_process_env(name);
        assert_eq!(process_env_value(name), None);
        assert!(!process_env().contains_key(name));
        assert!(!child_process_env().contains_key(name));
        assert!(removed_child_process_env().iter().any(|removed| removed == name));

        let mut command = std::process::Command::new("true");
        command.env(name, "inherited").child_process_env();
        let removed = command.get_envs().find(|(key, _)| *key == name).map(|(_, value)| value);
        assert_eq!(removed, Some(None));
    }
}
