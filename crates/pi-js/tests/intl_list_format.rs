//! Intl.ListFormat matches Node 22.22.2 (ICU 78.2) in every locale. `fixtures/intl_list_format/cases.cjs`
//! holds the cases; running it with that Node writes `fixtures/intl_list_format/node.json`. The last test
//! runs `scripts/check-intl-list-format.mjs`, which compares pi's implementation with the Node on PATH
//! over every available locale.

use crate::common;
use crate::node_common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::*;
use pi_js::JsRuntime;
use serde_json::Value;

fn golden() -> Value {
    serde_json::from_str(include_str!("fixtures/intl_list_format/node.json")).unwrap()
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/intl_list_format/cases.cjs")
}

/// A runtime whose whole environment is `env`, as a Node started with only those variables.
fn runtime_with_env(root: &Path, env: &[(&str, &str)]) -> JsRuntime {
    let capture = Arc::new(Capture::default());
    let mut options = options(root, &capture);
    options.env = Some(env.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect::<BTreeMap<_, _>>());
    JsRuntime::new(options).unwrap()
}

/// Runs the case function `name` of the fixture.
async fn case(runtime: &JsRuntime, root: &Path, name: &str) -> Value {
    let path = serde_json::to_string(&fixture().display().to_string()).unwrap();
    run_cjs_within(runtime, root, &format!("return require({path}).{name}();"), 60).await
}

/// Each differing entry of two objects or arrays, so one run reports them all.
fn differences(actual: &Value, expected: &Value) -> Vec<String> {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => {
            let mut found: Vec<String> = expected
                .iter()
                .filter(|(key, value)| actual.get(*key) != Some(*value))
                .map(|(key, value)| format!("{key}: got {}, Node {value}", actual.get(key).unwrap_or(&Value::Null)))
                .collect();
            found.extend(
                actual.keys().filter(|key| !expected.contains_key(*key)).map(|key| format!("{key}: not in Node")),
            );
            found
        }
        (Value::Array(actual), Value::Array(expected)) => {
            let mut found: Vec<String> = expected
                .iter()
                .enumerate()
                .filter(|(index, value)| actual.get(*index) != Some(*value))
                .map(|(index, value)| {
                    format!("{index}: got {}, Node {value}", actual.get(index).unwrap_or(&Value::Null))
                })
                .collect();
            if actual.len() != expected.len() {
                found.push(format!("{} entries, Node {}", actual.len(), expected.len()));
            }
            found
        }
        _ if actual == expected => Vec::new(),
        _ => vec![format!("got {actual}, Node {expected}")],
    }
}

async fn assert_case(name: &str) {
    let (_dir, root) = tempdir();
    let runtime = runtime_with_env(&root, &[("LANG", "en_US.UTF-8")]);
    let actual = case(&runtime, &root, name).await;
    let found = differences(&actual, &golden()[name]);
    assert!(found.is_empty(), "{name} differs from Node:\n{}", found.join("\n"));
}

#[tokio::test]
async fn list_patterns_match_node_in_every_style() {
    assert_case("patterns").await;
}

#[tokio::test]
async fn spanish_and_hebrew_contextual_forms_match_node() {
    assert_case("contextual").await;
}

#[tokio::test]
async fn locale_resolution_matches_node_for_both_matchers() {
    assert_case("resolution").await;
}

#[tokio::test]
async fn errors_and_properties_match_node() {
    assert_case("errors").await;
}

#[cfg(windows)]
#[tokio::test]
async fn default_locale_follows_windows_like_node() {
    let Some(node) = node_common::node() else { return };
    let output = std::process::Command::new(node)
        .arg(fixture())
        .arg("--default-locale")
        .env("LC_ALL", "de_DE.UTF-8")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let (_dir, root) = tempdir();
    let runtime = runtime_with_env(&root, &[("LC_ALL", "de_DE.UTF-8")]);
    let expected: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(case(&runtime, &root, "defaultLocale").await, expected);
}

// Windows ICU ignores the POSIX environment in favor of the user's regional format.
#[cfg(not(windows))]
#[tokio::test]
async fn default_locale_follows_the_locale_environment_like_node() {
    let golden = golden();
    let mut found = Vec::new();
    for entry in golden["defaultLocale"].as_array().unwrap() {
        let env: Vec<(&str, &str)> =
            entry[0].as_object().unwrap().iter().map(|(key, value)| (key.as_str(), value.as_str().unwrap())).collect();
        let (_dir, root) = tempdir();
        let runtime = runtime_with_env(&root, &env);
        let actual = case(&runtime, &root, "defaultLocale").await;
        if actual != entry[1] {
            found.push(format!("{}: got {actual}, Node {}", entry[0], entry[1]));
        }
    }
    assert!(found.is_empty(), "default locale differs from Node:\n{}", found.join("\n"));
}

#[test]
fn every_available_locale_matches_real_node() {
    let Some(node) = node_common::node() else { return };
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/check-intl-list-format.mjs");
    let output = std::process::Command::new(node).arg(script).arg("--no-spawn").output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Some(reason) = stdout.lines().find(|line| line.starts_with("skip:")) {
        eprintln!("skipping: {}", reason.trim_start_matches("skip: "));
        return;
    }
    assert!(output.status.success(), "{stdout}{}", String::from_utf8_lossy(&output.stderr));
}
