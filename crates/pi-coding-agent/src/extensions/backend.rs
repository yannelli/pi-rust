//! The engine that runs extensions: `--extension-runtime`, then `PI_EXTENSION_RUNTIME`, then the
//! `extensionRuntime` setting. Node falls back to QuickJS with one warning per load.

mod engines;

pub(crate) use engines::report_engine;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pi_js::node_backend::{MIN_NODE_MAJOR, NODE_PATH_ENV, NodeVersion, find_executable, probe, probe_tracked};
use pi_js::{JsBackend, NodeChildTracker};
use serde_json::Value;

use super::loader::LoadEntry;
use super::runner::ExtensionRunner;
use crate::agent_session::{AgentSessionServices, RuntimeDiagnostic};
pub use crate::settings::schema::ExtensionRuntime;

/// Environment variable that selects the extension runtime when no CLI flag does.
pub const RUNTIME_ENV: &str = "PI_EXTENSION_RUNTIME";

/// Directory levels under a package root searched for `.node` addons.
const ADDON_SCAN_DEPTH: usize = 4;
/// Directory levels above an entry file searched for its `package.json`.
const MANIFEST_SEARCH_DEPTH: usize = 8;
/// Directory entries and dependency lookups inspected per loaded package.
const ADDON_SCAN_BUDGET: usize = 20_000;

/// The requested runtime: `cli`, then `env`, then `settings`. An invalid `env` value is skipped
/// with a warning.
pub fn resolve_runtime(
    cli: Option<ExtensionRuntime>,
    env: Option<&str>,
    settings: ExtensionRuntime,
) -> (ExtensionRuntime, Option<String>) {
    if let Some(runtime) = cli {
        return (runtime, None);
    }
    let Some(value) = env.map(str::trim).filter(|value| !value.is_empty()) else { return (settings, None) };
    match ExtensionRuntime::parse(value) {
        Some(runtime) => (runtime, None),
        None => {
            let names = ExtensionRuntime::NAMES.join(", ");
            (settings, Some(format!("Ignoring {RUNTIME_ENV}=\"{value}\". Valid values: {names}")))
        }
    }
}

/// Why the loaded packages want Node, weakest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum NodeNeed {
    None,
    /// Only `engines.node` ranges above the Node version QuickJS reports.
    Engine,
    /// `pi.runtime: "node"` or a native addon.
    Required,
}

/// Whether a loaded package needs newer Node, requests Node, or ships a native addon.
pub fn wants_node(entries: &[LoadEntry]) -> bool {
    node_need(entries) != NodeNeed::None
}

fn node_need(entries: &[LoadEntry]) -> NodeNeed {
    let mut need = NodeNeed::None;
    for (root, javascript) in package_roots(entries) {
        need = need.max(package_node_need(&root, javascript));
        if need == NodeNeed::Required {
            break;
        }
    }
    need
}

/// Deduplicate manifests and distinguish native-only packages from JavaScript entries.
fn package_roots(entries: &[LoadEntry]) -> BTreeMap<PathBuf, bool> {
    let mut roots = BTreeMap::new();
    for entry in entries {
        if let Some(root) = package_root(entry) {
            *roots.entry(root).or_default() |= entry.native.is_none();
        }
    }
    roots
}

fn package_root(entry: &LoadEntry) -> Option<PathBuf> {
    let start =
        if entry.resolved_path.is_dir() { entry.resolved_path.as_path() } else { entry.resolved_path.parent()? };
    for (depth, dir) in start.ancestors().take(MANIFEST_SEARCH_DEPTH).enumerate() {
        let name = dir.file_name();
        if name.is_some_and(|name| name == "node_modules") {
            break;
        }
        if dir.join("package.json").is_file() {
            // Beyond the original three levels, never scan an unrelated project's addons.
            return (depth < 3 || owns_entry(dir, entry)).then(|| dir.to_path_buf());
        }
        if name.is_some_and(|name| name == ".pi") {
            break;
        }
    }
    None
}

fn owns_entry(root: &Path, entry: &LoadEntry) -> bool {
    if entry.source_info.as_ref().is_some_and(|info| {
        info.origin == crate::resources::SourceOrigin::Package && info.base_dir.as_deref().map(Path::new) == Some(root)
    }) {
        return true;
    }
    package_manifest(root)["pi"]["extensions"]
        .as_array()
        .is_some_and(|paths| paths.iter().filter_map(Value::as_str).any(|path| root.join(path) == entry.resolved_path))
}

fn package_manifest(package: &Path) -> Value {
    crate::packages::manifest::read_package_json(&package.join("package.json")).unwrap_or_default()
}

fn package_node_need(root: &Path, javascript: bool) -> NodeNeed {
    let root = pi_js::resolve::canonical(root);
    let mut pending = VecDeque::from([root.clone()]);
    let mut seen = BTreeSet::from([root.clone()]);
    let mut budget = ADDON_SCAN_BUDGET;
    let mut need = NodeNeed::None;
    while let Some(package) = pending.pop_front() {
        let manifest = package_manifest(&package);
        let extension = package == root;
        if extension {
            if manifest["pi"]["runtime"].as_str().is_some_and(|runtime| runtime.eq_ignore_ascii_case("node")) {
                return NodeNeed::Required;
            }
            if javascript && engines::newer_engine(&manifest).is_some() {
                need = NodeNeed::Engine;
            }
        }
        if scan_for_addon(&package, ADDON_SCAN_DEPTH, &mut budget, extension) {
            return NodeNeed::Required;
        }
        for field in ["dependencies", "optionalDependencies"] {
            let Some(deps) = manifest[field].as_object() else { continue };
            for name in deps.keys() {
                if budget == 0 {
                    return need;
                }
                budget -= 1;
                if let Some(dir) = installed_dependency(&package, name, &mut budget)
                    && seen.insert(dir.clone())
                {
                    pending.push_back(dir);
                }
            }
        }
        if budget == 0 {
            break;
        }
    }
    need
}

/// Resolve only a bare npm name, using the nearest installed package as Node does.
fn installed_dependency(package: &Path, name: &str, budget: &mut usize) -> Option<PathBuf> {
    let valid_part = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && part != "node_modules"
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b))
    };
    let valid = match name.strip_prefix('@') {
        Some(scoped) => scoped.split_once('/').is_some_and(|(scope, name)| valid_part(scope) && valid_part(name)),
        None => valid_part(name),
    };
    if !valid {
        return None;
    }
    for ancestor in package.ancestors().filter(|dir| dir.file_name().is_none_or(|last| last != "node_modules")) {
        *budget = budget.checked_sub(1)?;
        let dir = ancestor.join("node_modules").join(name);
        if dir.is_dir() {
            return dir.join("package.json").is_file().then(|| pi_js::resolve::canonical(&dir));
        }
    }
    None
}

fn scan_for_addon(dir: &Path, depth_left: usize, budget: &mut usize, include_node_modules: bool) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        if kind.is_file() && path.extension().is_some_and(|extension| extension == "node") {
            return true;
        }
        if kind.is_dir() && depth_left > 0 && !skip_dir(dir, &entry.file_name(), include_node_modules) {
            subdirs.push(path);
        }
    }
    subdirs.iter().any(|subdir| scan_for_addon(subdir, depth_left - 1, budget, include_node_modules))
}

fn skip_dir(parent: &Path, name: &std::ffi::OsStr, include_node_modules: bool) -> bool {
    name == ".git"
        || (!include_node_modules && name == "node_modules")
        || (name == ".bin" && parent.file_name().is_some_and(|parent| parent == "node_modules"))
}

/// Whether `runtime` runs `entries` on Node, before Node is looked for.
pub fn wants_node_backend(runtime: ExtensionRuntime, entries: &[LoadEntry]) -> bool {
    runtime_need(runtime, entries) != NodeNeed::None
}

fn runtime_need(runtime: ExtensionRuntime, entries: &[LoadEntry]) -> NodeNeed {
    match runtime {
        ExtensionRuntime::QuickJs => NodeNeed::None,
        ExtensionRuntime::Auto => node_need(entries),
        ExtensionRuntime::Node => NodeNeed::Required,
    }
}

/// The backend for `runtime`, or why Node cannot or should not run when it was asked for.
pub fn select_backend(runtime: ExtensionRuntime, entries: &[LoadEntry]) -> Result<JsBackend, String> {
    let need = runtime_need(runtime, entries);
    if need == NodeNeed::None {
        return Ok(JsBackend::QuickJs);
    }
    let backend = RunnerSelection::default().node_backend(need, entries, None)?;
    if let (NodeNeed::Required, JsBackend::Node { executable }) = (need, &backend) {
        probe(executable).map_err(|error| error.to_string())?;
    }
    Ok(backend)
}

/// Keep the executable check across the trust prompt, not the decision made for the first set.
#[derive(Default)]
pub(super) struct RunnerSelection {
    pub(super) wants_node: bool,
    checked: Option<(PathBuf, Result<NodeVersion, String>)>,
}

impl RunnerSelection {
    fn node_backend(
        &mut self,
        need: NodeNeed,
        entries: &[LoadEntry],
        track: Option<&NodeChildTracker>,
    ) -> Result<JsBackend, String> {
        let executable = node_executable()?;
        let version = match &self.checked {
            Some((path, result)) if *path == executable => Some(result.clone()?),
            _ if need == NodeNeed::Engine => {
                let result = probe_tracked(&executable, track).map_err(|error| error.to_string());
                self.checked = Some((executable.clone(), result.clone()));
                Some(result?)
            }
            // A required Node gets its version check during startup.
            _ => None,
        };
        if let (NodeNeed::Engine, Some(version)) = (need, version)
            && !engines::meets_an_engine(version, entries)
        {
            return Err(format!("Node {version} at {} is outside their engines.node ranges", executable.display()));
        }
        Ok(JsBackend::Node { executable })
    }
}

/// The runtime `requested`, `PI_EXTENSION_RUNTIME`, and the settings of `services` select, with
/// the warning for an invalid environment value.
fn requested_runtime(
    services: &AgentSessionServices,
    requested: Option<ExtensionRuntime>,
) -> (ExtensionRuntime, Option<String>) {
    let env = pi_ai::env::process_env_value(RUNTIME_ENV);
    resolve_runtime(requested, env.as_deref(), services.settings.extension_runtime())
}

fn node_executable() -> Result<PathBuf, String> {
    find_executable()
        .ok_or_else(|| format!("Node {MIN_NODE_MAJOR} or later was not found on PATH or in {NODE_PATH_ENV}"))
}

fn fallback_warning(reason: &str) -> RuntimeDiagnostic {
    RuntimeDiagnostic::warning(format!("Cannot run extensions on Node: {reason}. Using QuickJS."))
}

/// Start the runner on the resolved backend. `requested` is the CLI choice, kept for reloads.
pub(crate) async fn start_runner(
    services: &AgentSessionServices,
    requested: Option<ExtensionRuntime>,
    entries: &[LoadEntry],
) -> (anyhow::Result<Arc<ExtensionRunner>>, Vec<RuntimeDiagnostic>) {
    RunnerSelection::default().start(services, requested, entries, None).await
}

impl RunnerSelection {
    /// Keep a usable QuickJS host until a replacement has actually started.
    pub(super) async fn start(
        &mut self,
        services: &AgentSessionServices,
        requested: Option<ExtensionRuntime>,
        entries: &[LoadEntry],
        current: Option<&Arc<ExtensionRunner>>,
    ) -> (anyhow::Result<Arc<ExtensionRunner>>, Vec<RuntimeDiagnostic>) {
        let (runtime, env_warning) = requested_runtime(services, requested);
        let mut diagnostics: Vec<_> = env_warning.into_iter().map(RuntimeDiagnostic::warning).collect();
        let need = runtime_need(runtime, entries);
        self.wants_node = need != NodeNeed::None;
        let backend = if self.wants_node {
            self.node_backend(need, entries, super::runner::startup_node_tracker().as_ref()).unwrap_or_else(|reason| {
                diagnostics.push(fallback_warning(&reason));
                JsBackend::QuickJs
            })
        } else {
            JsBackend::QuickJs
        };
        let start = |backend| async move {
            if let Some(runner) = current
                && runner.backend() == &backend
            {
                return Ok(runner.clone());
            }
            ExtensionRunner::start(&services.cwd, &services.agent_dir, services.model_runtime.clone(), backend, entries)
                .await
        };
        let started = match (backend.clone(), start(backend).await) {
            (JsBackend::Node { executable }, Err(error)) => {
                let reason = format!("{error:#}");
                diagnostics.push(fallback_warning(&reason));
                self.checked = Some((executable, Err(reason)));
                start(JsBackend::QuickJs).await
            }
            (JsBackend::Node { executable }, Ok(runner)) => {
                self.checked = runner.js().node_version().map(|version| (executable, Ok(version)));
                Ok(runner)
            }
            (_, started) => started,
        };
        if let (Ok(runner), Some(requested)) = (&started, requested) {
            runner.set_requested_runtime(requested);
        }
        (started, diagnostics)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resources::source_info::SourceInfo;
    use ExtensionRuntime::{Auto, Node, QuickJs};

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn precedence_is_cli_then_env_then_settings() {
        assert_eq!(resolve_runtime(Some(QuickJs), Some("node"), Auto), (QuickJs, None));
        assert_eq!(resolve_runtime(None, Some(" Node "), Auto), (Node, None));
        assert_eq!(resolve_runtime(None, Some(""), Auto), (Auto, None));
        assert_eq!(resolve_runtime(None, None, QuickJs), (QuickJs, None));
        let (runtime, warning) = resolve_runtime(None, Some("deno"), Node);
        assert_eq!(runtime, Node);
        assert!(warning.unwrap().contains("PI_EXTENSION_RUNTIME=\"deno\""));
    }

    #[test]
    fn auto_follows_installed_dependencies_to_hoisted_native_addons() {
        let root = tempfile::tempdir().unwrap();
        let modules = root.path().join("node_modules");
        let extension = modules.join("@scope/extension");
        let entry = [LoadEntry::file(extension.join("dist/index.ts"))];
        write(&entry[0].resolved_path, "");
        write(&extension.join("package.json"), r#"{"dependencies":{"bridge":"1"},"devDependencies":{"unused":"1"}}"#);
        let bridge = modules.join("bridge");
        write(
            &bridge.join("package.json"),
            r#"{"dependencies":{"@scope/extension":"1"},"optionalDependencies":{"@native/driver":"1"}}"#,
        );
        write(&modules.join("unused/package.json"), "{}");
        write(&modules.join("unused/unused.node"), "");
        write(&bridge.join("node_modules/unrelated/unrelated.node"), "");
        assert!(!wants_node(&entry), "ignore dev dependencies and unrelated siblings");

        let driver = modules.join("@native/driver");
        write(&driver.join("package.json"), "{}");
        write(&driver.join("prebuilds/platform/native.node"), "");
        assert!(wants_node(&entry), "the optional platform package is installed");

        write(&bridge.join("node_modules/@native/driver/package.json"), "{}");
        assert!(!wants_node(&entry), "the nearer pure JS package shadows the hoisted one");
    }

    #[test]
    fn auto_rejects_dependency_paths_and_bounds_missing_package_lookups() {
        let root = tempfile::tempdir().unwrap();
        let outside = root.path().join("outside");
        write(&outside.join("package.json"), "{}");
        let extension = root.path().join("extension");
        std::fs::create_dir_all(extension.join("node_modules/@scope")).unwrap();
        for name in [outside.to_str().unwrap(), "../../outside", "@scope/../../../outside", r"..\..\outside"] {
            let mut budget = ADDON_SCAN_BUDGET;
            assert!(installed_dependency(&extension, name, &mut budget).is_none());
            assert_eq!(budget, ADDON_SCAN_BUDGET);
        }
        let mut budget = 1;
        assert!(installed_dependency(&extension, "missing", &mut budget).is_none());
        assert_eq!(budget, 0);
    }

    #[test]
    fn engine_ranges_alone_are_a_weaker_need_than_addons() {
        let root = tempfile::tempdir().unwrap();
        let package = root.path().join("package");
        write(&package.join("package.json"), r#"{"pi":{"extensions":["index.js"]},"engines":{"node":">=24.15.0"}}"#);
        write(&package.join("index.js"), "");
        let plain = root.path().join("plain/index.js");
        write(&plain, "");
        let entries = [LoadEntry::file(package.join("index.js")), LoadEntry::file(plain.clone())];
        assert_eq!(node_need(&entries), NodeNeed::Engine);
        assert_eq!(runtime_need(QuickJs, &entries), NodeNeed::None);
        assert_eq!(runtime_need(Node, &[LoadEntry::file(plain)]), NodeNeed::Required);
        write(&package.join("build/binding.node"), "");
        assert_eq!(node_need(&entries), NodeNeed::Required);
    }

    #[test]
    fn package_lookup_includes_pi_but_stops_at_unrelated_projects() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path();
        let pi = project.join(".pi");
        let local = [LoadEntry::file(pi.join("extensions/plugin.ts"))];
        let deep = [LoadEntry::file(project.join("nested/dist/extensions/x/index.js"))];
        write(&local[0].resolved_path, "");
        write(&deep[0].resolved_path, "");
        let wants = r#"{"pi":{"runtime":"node","extensions":["./other.js"]}}"#;
        write(&project.join("package.json"), wants);
        assert!(!wants_node(&local), "stop above .pi");
        assert!(!wants_node(&deep), "a distant unrelated manifest cannot select Node");

        write(&pi.join("package.json"), wants);
        assert!(wants_node(&local), "the .pi package can request Node");
        write(&pi.join("package.json"), "{}");
        write(&pi.join("binding.node"), "");
        assert!(wants_node(&local), "the .pi package can ship addons");
        write(&project.join("package.json"), "{}");
        write(&project.join("binding.node"), "");
        assert!(!wants_node(&deep), "the distant addon must not be scanned");
    }

    #[test]
    fn auto_detects_runtime_field_and_native_addons() {
        let root = tempfile::tempdir().unwrap();
        let plain = root.path().join("plain");
        write(&plain.join("package.json"), r#"{"name": "plain"}"#);
        write(&plain.join("extensions/index.ts"), "export default () => {}");
        write(&plain.join("node_modules/.bin/tool.node"), "");
        let declared = root.path().join("declared");
        write(&declared.join("package.json"), r#"{"pi": {"runtime": "node"}}"#);
        write(&declared.join("index.ts"), "");
        let addon = root.path().join("addon");
        write(&addon.join("package.json"), "{}");
        write(&addon.join("src/ext/index.ts"), "");
        write(&addon.join("node_modules/sqlite/build/Release/sqlite.node"), "");
        let deep = root.path().join("deep");
        write(&deep.join("package.json"), "{}");
        write(&deep.join("index.ts"), "");
        write(&deep.join("a/b/c/d/e/too-deep.node"), "");
        let loose = root.path().join("loose/one.ts");
        write(&loose, "");
        write(&root.path().join("loose/x.node"), "");

        let installed = root.path().join("npm/node_modules/@scope/native");
        write(&installed.join("package.json"), r#"{"name": "@scope/native"}"#);
        write(&installed.join("extensions/index.ts"), "");
        write(&installed.join("prebuilds/darwin-arm64/native.node"), "");
        write(&root.path().join("npm/package.json"), r#"{"pi": {"runtime": "node"}}"#);
        let other = root.path().join("npm/node_modules/plain-ext/index.ts");
        write(&other, "");

        let entry = |path: PathBuf| vec![LoadEntry::file(path)];
        let mut packaged = LoadEntry::file(installed.join("extensions/index.ts"));
        let base_dir = Some(installed.join("extensions").display().to_string());
        let (path, source) = (packaged.path.clone(), "npm:@scope/native".to_string());
        packaged.source_info = Some(SourceInfo {
            path,
            source,
            scope: Default::default(),
            origin: Default::default(),
            base_dir,
            changelog_path: None,
        });
        assert!(wants_node(&[packaged]));
        assert!(!wants_node(&entry(other)), "the walk stops at node_modules");
        assert!(!wants_node(&entry(plain.join("extensions/index.ts"))));
        assert!(wants_node(&entry(declared.join("index.ts"))));
        assert!(wants_node(&entry(addon.join("src/ext/index.ts"))));
        assert!(!wants_node(&entry(deep.join("index.ts"))));
        assert!(!wants_node(&entry(loose)));
        assert!(wants_node(&[LoadEntry::file(plain.join("extensions/index.ts")), LoadEntry::file(declared)]));
        assert_eq!(select_backend(Auto, &entry(plain.join("extensions/index.ts"))), Ok(JsBackend::QuickJs));
        assert_eq!(select_backend(QuickJs, &entry(addon.join("src/ext/index.ts"))), Ok(JsBackend::QuickJs));
    }
}
