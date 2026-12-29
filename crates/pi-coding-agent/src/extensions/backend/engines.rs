//! Node engine ranges of loaded extension packages, not their transitive dependencies.

use std::sync::LazyLock;

use nodejs_semver::{OutsideDirection, Range, Version};
use pi_js::QUICKJS_NODE_VERSION;
use serde_json::Value;

use super::{ExtensionRunner, LoadEntry, RuntimeDiagnostic, package_manifest, package_roots};

static QUICKJS: LazyLock<Version> =
    LazyLock::new(|| Version::parse(QUICKJS_NODE_VERSION).expect("pi-js reports a Node version"));

pub(super) fn newer_engine(manifest: &Value) -> Option<Range> {
    // A loose file in .pi/extensions can have an unrelated project's package.json above it.
    let extensions = manifest["pi"]["extensions"].as_array()?;
    if extensions.is_empty() || !extensions.iter().all(Value::is_string) {
        return None;
    }
    let range = Range::parse(manifest["engines"]["node"].as_str()?).ok()?;
    range.outside(&QUICKJS, OutsideDirection::Lower, false).ok()?.then_some(range)
}

/// Warn once for the final extension set, including packages added after project trust.
pub(crate) fn engine_warning(runner: &ExtensionRunner, entries: &[LoadEntry]) -> Option<RuntimeDiagnostic> {
    let node = runner.js().node_version();
    if node.is_none() && runner.wants_node() == Some(true) {
        // The startup failure already explains the fallback.
        return None;
    }
    let version = node.map(|v| Version::from((v.major, v.minor, v.patch)));
    let mut unmet = Vec::new();
    for (root, javascript) in package_roots(entries) {
        if !javascript {
            continue;
        }
        let manifest = package_manifest(&root);
        let Some(range) = newer_engine(&manifest) else { continue };
        if version.as_ref().is_some_and(|version| range.satisfies(version)) {
            continue;
        }
        let name = manifest["name"].as_str().unwrap_or_else(|| root.to_str().unwrap_or("extension"));
        unmet.push(format!("{name:?} ({range})"));
    }
    if unmet.is_empty() {
        return None;
    }
    let unmet = unmet.join(", ");
    Some(RuntimeDiagnostic::warning(match node {
        Some(version) => format!(
            "Node {version} does not meet extension requirements: {unmet}. Set PI_NODE_PATH to a compatible Node executable."
        ),
        None => format!(
            "QuickJS reports Node v{QUICKJS_NODE_VERSION}. Extensions require a newer Node version: {unmet}. Use --extension-runtime auto with a compatible Node on PATH or in PI_NODE_PATH."
        ),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_loaded_javascript_package_can_request_a_newer_node() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dep = root.join("node_modules/dependency");
        std::fs::create_dir_all(&dep).unwrap();
        let newer = r#"{"engines":{"node":">=24.15.0"},"pi":{"extensions":["index.js"]}}"#;
        std::fs::write(dep.join("package.json"), newer).unwrap();
        std::fs::write(root.join("package.json"), r#"{"dependencies":{"dependency":"1"}}"#).unwrap();
        let entry = LoadEntry::file(root.join("index.js"));
        let native = LoadEntry { native: Some(serde_json::json!({})), ..entry.clone() };
        assert!(!super::super::wants_node(std::slice::from_ref(&entry)));
        std::fs::write(root.join("package.json"), newer).unwrap();
        assert!(!super::super::wants_node(std::slice::from_ref(&native)));
        assert!(super::super::wants_node(&[entry, native]));
    }

    #[test]
    fn only_newer_node_ranges_select_node() {
        let needs_node = |range| {
            newer_engine(&serde_json::json!({
                "pi": {"extensions":["index.js"]}, "engines": {"node": range}
            }))
            .is_some()
        };
        for range in [">=24.15.0", "^22.19.0 || >=23.6.0", ">=22.19.0", ">22.12.0", "24.x"] {
            assert!(needs_node(range), "{range}");
        }
        for range in ["*", ">=20", "^22.12.0", "<22", "^20 || >=24", "not-an-engine", ""] {
            assert!(!needs_node(range), "{range}");
        }
        assert!(newer_engine(&serde_json::json!({"engines":{"node":">=24.15.0"}})).is_none());
    }
}
