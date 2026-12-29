//! Node engine ranges of loaded extension packages, not their transitive dependencies.

use std::sync::LazyLock;

use nodejs_semver::{Range, Version};
use pi_js::QUICKJS_NODE_VERSION;
use pi_js::node_backend::NodeVersion;
use serde_json::Value;

use super::{LoadEntry, RuntimeDiagnostic, package_manifest, package_roots};

static QUICKJS: LazyLock<Version> =
    LazyLock::new(|| Version::parse(QUICKJS_NODE_VERSION).expect("pi-js reports a Node version"));

pub(super) fn newer_engine(manifest: &Value) -> Option<(Range, &str)> {
    // A loose extension can have an unrelated project's package.json above it.
    let extensions = manifest["pi"]["extensions"].as_array()?;
    if extensions.is_empty() || !extensions.iter().all(Value::is_string) {
        return None;
    }
    let raw = manifest["engines"]["node"].as_str()?;
    let range = Range::parse(raw).ok()?;
    // A newer minor often reflects upstream pi's minimum rather than a runtime dependency.
    (range.min_version()?.major() > QUICKJS.major()).then_some((range, raw))
}

/// Whether `version` meets the range of a loaded JavaScript package that asks for a newer Node.
pub(super) fn meets_an_engine(version: NodeVersion, entries: &[LoadEntry]) -> bool {
    let version = Version::from((version.major, version.minor, version.patch));
    package_roots(entries)
        .into_iter()
        .filter(|&(_, javascript)| javascript)
        .any(|(root, _)| newer_engine(&package_manifest(&root)).is_some_and(|(range, _)| range.satisfies(&version)))
}

fn label(text: &str) -> String {
    let mut escaped = text.escape_debug();
    let mut label: String = escaped.by_ref().take(64).collect();
    if escaped.next().is_some() {
        label.push('…');
    }
    label
}

/// Called only when Node was requested, once the trusted extension set is known.
pub(crate) fn report_engine(
    node: Option<NodeVersion>,
    entries: &[LoadEntry],
    diagnostics: &mut Vec<RuntimeDiagnostic>,
) {
    let version = node.map(|v| Version::from((v.major, v.minor, v.patch)));
    let mut unmet = Vec::new();
    for (root, javascript) in package_roots(entries) {
        if !javascript {
            continue;
        }
        let manifest = package_manifest(&root);
        let Some((range, raw)) = newer_engine(&manifest) else { continue };
        if version.as_ref().is_some_and(|version| range.satisfies(version)) {
            continue;
        }
        if unmet.len() == 3 {
            unmet.push("…".to_owned());
            break;
        }
        let name = manifest["name"].as_str().or_else(|| root.file_name()?.to_str()).unwrap_or("extension");
        unmet.push(format!("{} ({})", label(name), label(raw)));
    }
    if unmet.is_empty() {
        return;
    }
    let unmet = unmet.join(", ");
    let advice = "Set PI_NODE_PATH to a compatible Node executable.";
    if let Some(version) = node {
        diagnostics.push(RuntimeDiagnostic::warning(format!(
            "Node {version} does not meet extension requirements: {unmet}. {advice}"
        )));
    } else if let Some(fallback) = diagnostics.last_mut() {
        // If Node failed to start, start_runner's last diagnostic is the fallback warning.
        fallback.message.push_str(&format!(" Node requirements: {unmet}. {advice}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
    fn only_higher_node_majors_select_node() {
        for (raw, expected) in [
            (">=24.15.0", true),
            (">=24", true),
            ("24.x", true),
            (">=24.22.3 <25 || >=26.13.1", true),
            (">=23", true),
            (">=22.19.0", false),
            ("^22.19.0 || >=23.6.0", false),
            (">22.12.0", false),
            ("^20 || >=24", false),
            ("<22", false),
            ("*", false),
            ("not-an-engine", false),
            ("", false),
        ] {
            let manifest = json!({"pi":{"extensions":["index.js"]}, "engines":{"node":raw}});
            assert_eq!(newer_engine(&manifest).is_some(), expected, "{raw}");
        }
        assert!(newer_engine(&json!({"engines":{"node":">=24.15.0"}})).is_none());
    }

    #[test]
    fn only_a_node_inside_a_javascript_package_range_meets_an_engine() {
        let tmp = tempfile::tempdir().unwrap();
        let manifest = r#"{"pi":{"extensions":["index.js"]},"engines":{"node":">=24.15.0 <26"}}"#;
        std::fs::write(tmp.path().join("package.json"), manifest).unwrap();
        let entry = LoadEntry::file(tmp.path().join("index.js"));
        let meets =
            |version: &str, entries: &[LoadEntry]| meets_an_engine(NodeVersion::parse(version).unwrap(), entries);
        assert!(!meets("22.22.2", std::slice::from_ref(&entry)));
        assert!(meets("24.15.0", std::slice::from_ref(&entry)));
        assert!(!meets("26.1.0", std::slice::from_ref(&entry)));
        let native = LoadEntry { native: Some(json!({})), ..entry };
        assert!(!meets("24.15.0", &[native]));
    }

    #[test]
    fn engine_diagnostics_use_bounded_raw_ranges_and_share_the_fallback() {
        let tmp = tempfile::tempdir().unwrap();
        let mut entries = Vec::new();
        for (dir, name, raw) in [
            ("a", "same-major", ">=22.19.0"),
            ("b", "example", "24.x"),
            ("c", "@scope/deep", ">=24.22.3 <25 || >=26.13.1"),
        ] {
            let root = tmp.path().join(dir);
            std::fs::create_dir_all(root.join("dist/extensions/x")).unwrap();
            let entry = "dist/extensions/x/index.js";
            let manifest = json!({"name":name,"pi":{"extensions":[entry]}, "engines":{"node":raw}});
            std::fs::write(root.join("package.json"), manifest.to_string()).unwrap();
            entries.push(LoadEntry::file(root.join(entry)));
        }
        assert!(!super::super::wants_node(&entries[..1]));
        assert!(super::super::wants_node(&entries[2..]));
        let mut warnings = Vec::new();
        report_engine(NodeVersion::parse("24.22.3"), &entries, &mut warnings);
        assert!(warnings.is_empty());
        report_engine(NodeVersion::parse("24.21.0"), &entries, &mut warnings);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].message.contains("@scope/deep (>=24.22.3 <25 || >=26.13.1)"));
        assert!(!warnings[0].message.contains("example"));
        let mut fallback = vec![super::super::fallback_warning("missing")];
        report_engine(None, &entries, &mut fallback);
        assert_eq!(fallback.len(), 1);
        let message = &fallback[0].message;
        assert!(message.contains("Using QuickJS.") && message.contains("PI_NODE_PATH"));
        assert!(message.contains("example (24.x), @scope/deep (>=24.22.3 <25 || >=26.13.1)"));
        assert!(!message.contains("same-major"));

        for dir in ["d", "e"] {
            let root = tmp.path().join(dir);
            std::fs::create_dir_all(&root).unwrap();
            let name = format!("bad\n\u{1b}[31m{}", "a".repeat(200));
            let manifest = json!({"name":name,"pi":{"extensions":["index.js"]},"engines":{"node":"24.x"}});
            std::fs::write(root.join("package.json"), manifest.to_string()).unwrap();
            entries.push(LoadEntry::file(root.join("index.js")));
        }
        let mut warnings = Vec::new();
        report_engine(NodeVersion::parse("22.23.5"), &entries, &mut warnings);
        let message = &warnings[0].message;
        assert!(!message.contains(char::is_control));
        assert_eq!(message.matches("bad").count(), 1);
        assert!(message.contains("…,") || message.contains(", …"));
        assert!(message.len() < 300);
    }
}
