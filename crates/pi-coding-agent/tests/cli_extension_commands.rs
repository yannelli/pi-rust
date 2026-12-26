//! Shell commands of installed packages (`pi.cli`) through the binary.

#![cfg(unix)]

use crate::cli_support;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use cli_support::{isolate, setup};
use serde_json::json;

fn run_pi(root: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pi"));
    isolate(&mut command, root).args(args).current_dir(root.join("work")).stdin(Stdio::null());
    command.output().unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A home with the package `fleet`, whose program prints each argument on a line and exits with 7.
fn root() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    setup(root.path(), "http://127.0.0.1:9/v1");
    let package = root.path().join("fleet");
    std::fs::create_dir_all(&package).unwrap();
    let program = package.join("fleet.sh");
    std::fs::write(&program, "#!/bin/sh\nprintf '%s\\n' \"$@\" \"mode=$MODE\" \"pi=$PI_CLI_PROGRAM\"\nexit 7\n")
        .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let manifest = json!({"name": "fleet", "pi": {"cli": [
        {"name": "agents", "usage": "[--json]", "description": "Show the fleet", "command": "fleet.sh", "args": ["view"], "env": {"MODE": "x"}},
        {"flags": ["--bg"], "description": "Start in the background", "command": "fleet.sh", "args": ["bg"]},
    ]}});
    std::fs::write(package.join("package.json"), manifest.to_string()).unwrap();
    let settings = json!({"packages": [package.to_string_lossy()]});
    std::fs::write(root.path().join("agent/settings.json"), settings.to_string()).unwrap();
    root
}

#[test]
fn a_command_name_runs_the_program_in_place_of_pi() {
    let root = root();
    let output = run_pi(root.path(), &["agents", "--json", "two words"]);
    assert_eq!(output.status.code(), Some(7), "{}", String::from_utf8_lossy(&output.stderr));
    let text = stdout(&output);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[..4], ["view", "--json", "two words", "mode=x"]);
    assert_eq!(lines[4], format!("pi={}", env!("CARGO_BIN_EXE_pi")));
}

#[test]
fn a_flag_gets_the_options_then_the_messages() {
    let root = root();
    let output = run_pi(root.path(), &["--bg", "fix it", "--model", "fix it", "@notes.md", "--thinking", "low"]);
    let text = stdout(&output);
    let expected = ["bg", "--bg", "--model", "fix it", "--thinking", "low", "--", "fix it", "@notes.md"];
    assert_eq!(text.lines().take(expected.len()).collect::<Vec<_>>(), expected);
}

#[test]
fn version_and_help_stay_with_pi_beside_a_flag() {
    let root = root();
    let version = stdout(&run_pi(root.path(), &["--version"]));
    assert!(!version.trim().is_empty());
    let output = run_pi(root.path(), &["--bg", "--version"]);
    assert_eq!((output.status.code(), stdout(&output)), (Some(0), version));
    let output = run_pi(root.path(), &["--bg", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout(&output).contains("Extension Commands:"));
    let output = run_pi(root.path(), &["--bg", "--", "--help"]);
    assert_eq!(output.status.code(), Some(7), "a message after `--` still reaches the program");
}

#[test]
fn help_and_completion_list_the_commands() {
    let root = root();
    let help = stdout(&run_pi(root.path(), &["--help"]));
    let section = help.split("Extension Commands:").nth(1).unwrap_or_else(|| panic!("{help}"));
    assert!(section.contains("agents [--json]") && section.contains("Show the fleet"), "{section}");
    assert!(section.contains("--bg"), "{section}");
    for shell in ["bash", "zsh", "fish", "powershell"] {
        let script = stdout(&run_pi(root.path(), &["completion", shell]));
        assert!(script.contains("agents") && script.contains("bg"), "{shell}");
    }
}

#[test]
fn without_a_package_the_word_stays_a_prompt() {
    let root = root();
    std::fs::write(root.path().join("agent/settings.json"), "{}").unwrap();
    let output = run_pi(root.path(), &["agents", "-p"]);
    assert_ne!(output.status.code(), Some(7));
    assert!(!stdout(&output).contains("view"));
    let help = stdout(&run_pi(root.path(), &["--help"]));
    assert!(!help.contains("Extension Commands:"));
}

#[test]
fn a_missing_program_is_an_error() {
    let root = root();
    std::fs::remove_file(root.path().join("fleet/fleet.sh")).unwrap();
    let output = run_pi(root.path(), &["agents"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot start"));
}
