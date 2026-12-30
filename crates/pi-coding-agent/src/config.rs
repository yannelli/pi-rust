//! Agent directory, settings, and context files. Paths and file names match the
//! TypeScript pi, so both implementations share `~/.pi/agent`.

use std::path::{Path, PathBuf};

use crate::resources::brand::{agent_dir_env_var, default_agent_dir};

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Expand a leading `~` to the home directory.
pub fn expand_tilde(path: &str) -> PathBuf {
    match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\') => {
            home_dir().join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(path),
    }
}

/// `$PI_CODING_AGENT_DIR` or `~/.pi/agent`, with the brand's variable and directory names.
/// `--agent-dir` sets the variable in the child process overlay, so this reads the overlay too.
pub fn agent_dir() -> PathBuf {
    match pi_ai::env::process_env_value(&agent_dir_env_var()) {
        Some(dir) if !dir.is_empty() => expand_tilde(&dir),
        _ => default_agent_dir(&home_dir()),
    }
}

/// Whether `agent_dir` is `~/.pi/agent`, compared as absolute paths (case-folded on Windows),
/// like upstream `usesDefaultAgentDir`.
pub fn uses_default_agent_dir(agent_dir: &Path) -> bool {
    let key = |path: &Path| {
        let path = crate::resources::paths::absolute(path).display().to_string();
        if cfg!(windows) { path.to_lowercase() } else { path }
    };
    key(agent_dir) == key(&default_agent_dir(&home_dir()))
}

/// `args` without `--agent-dir <dir>` and the directory it named (the last one wins). Arguments
/// after `--` are messages. Upstream `applyAgentDirArg` without setting the variable.
pub fn take_agent_dir_arg(args: &[String]) -> Result<(Vec<String>, Option<String>), String> {
    let mut rest = Vec::with_capacity(args.len());
    let mut agent_dir = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--" {
            rest.push(arg.clone());
            rest.extend(iter.cloned());
            break;
        }
        if arg != "--agent-dir" {
            rest.push(arg.clone());
            continue;
        }
        match iter.next() {
            Some(dir) if !dir.is_empty() => agent_dir = Some(dir.clone()),
            _ => return Err("--agent-dir requires a directory".into()),
        }
    }
    Ok((rest, agent_dir))
}

/// Take `--agent-dir <dir>` out of `args` and set `PI_CODING_AGENT_DIR` to its absolute path for
/// this process (see [`agent_dir`]), extensions and child processes. Run it before anything reads
/// the agent directory.
pub fn apply_agent_dir_arg(args: &[String]) -> Result<Vec<String>, String> {
    let (rest, agent_dir) = take_agent_dir_arg(args)?;
    if let Some(dir) = agent_dir {
        let dir = crate::resources::paths::absolute(&expand_tilde(&dir));
        pi_ai::env::set_child_process_env(agent_dir_env_var(), dir.display().to_string());
    }
    Ok(rest)
}

pub fn models_path(agent_dir: &Path) -> PathBuf {
    agent_dir.join("models.json")
}

pub fn settings_path(agent_dir: &Path) -> PathBuf {
    agent_dir.join("settings.json")
}

/// User appearance settings for the logo, wordmark, and startup header.
pub fn appearance_path(agent_dir: &Path) -> PathBuf {
    agent_dir.join("appearance.json")
}

pub fn auth_path(agent_dir: &Path) -> PathBuf {
    agent_dir.join("auth.json")
}

/// Whether an environment flag is set to `1`, `true`, or `yes`.
pub fn env_flag(name: &str) -> bool {
    pi_ai::env::process_env_value(name)
        .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("yes"))
}

/// Offline mode (`--offline` or `PI_OFFLINE`): no startup network operations.
pub fn offline() -> bool {
    env_flag("PI_OFFLINE")
}

/// `PI_EXPERIMENTAL=1` enables experimental features (upstream `areExperimentalFeaturesEnabled`).
pub fn experimental_features_enabled() -> bool {
    pi_ai::env::process_env_value("PI_EXPERIMENTAL").as_deref() == Some("1")
}

pub use crate::resources::ContextFile;

/// The global context file, then one per directory from the filesystem root down to `cwd`.
pub fn load_context_files(cwd: &Path, agent_dir: &Path) -> Vec<ContextFile> {
    crate::resources::load_project_context_files(cwd, agent_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn agent_dir_arg_is_taken_out_in_any_position_and_the_last_one_wins() {
        let take = |args: &[&str]| take_agent_dir_arg(&strings(args));
        assert_eq!(take(&["--session", "abc"]), Ok((strings(&["--session", "abc"]), None)));
        assert_eq!(
            take(&["--agent-dir", "/tmp/agent", "install", "npm:foo"]),
            Ok((strings(&["install", "npm:foo"]), Some("/tmp/agent".into())))
        );
        assert_eq!(
            take(&["--session", "abc", "--agent-dir", "/a", "--agent-dir", "/b"]),
            Ok((strings(&["--session", "abc"]), Some("/b".into())))
        );
        assert_eq!(take(&["-p", "--", "--agent-dir", "/a"]), Ok((strings(&["-p", "--", "--agent-dir", "/a"]), None)));
        assert_eq!(take(&["--agent-dir"]), Err("--agent-dir requires a directory".to_string()));
        assert_eq!(take(&["--agent-dir", ""]), Err("--agent-dir requires a directory".to_string()));
    }

    #[test]
    fn only_the_home_agent_dir_counts_as_default() {
        let home = default_agent_dir(&home_dir());
        assert!(uses_default_agent_dir(&home));
        assert!(uses_default_agent_dir(&home.join("sub").join("..")));
        assert!(!uses_default_agent_dir(&home.join("other")));
        assert!(!uses_default_agent_dir(Path::new("relative-agent")));
    }

    #[test]
    fn context_files_load_global_then_root_to_cwd() {
        let root = tempfile::tempdir().unwrap();
        let agent = root.path().join("agent");
        let nested = root.path().join("repo").join("sub");
        std::fs::create_dir_all(&agent).unwrap();
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(agent.join("AGENTS.md"), "global").unwrap();
        std::fs::write(root.path().join("repo").join("CLAUDE.md"), "\u{feff}repo").unwrap();
        std::fs::write(nested.join("AGENTS.md"), "sub").unwrap();
        std::fs::write(nested.join("CLAUDE.md"), "ignored").unwrap();
        let files = load_context_files(&nested, &agent).into_iter();
        // A machine can keep its own context files above the temp folder, such as `/AGENTS.md`.
        let contents: Vec<String> =
            files.filter(|file| file.path.starts_with(root.path())).map(|file| file.content).collect();
        assert_eq!(contents, ["global", "repo", "sub"]);
    }
}
