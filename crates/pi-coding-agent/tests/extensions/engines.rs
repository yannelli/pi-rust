//! Extension packages that check the running Node version before opening SQLite.

use std::path::Path;
use std::sync::Arc;

use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::agent_session::{AgentSessionServices, CreateServicesOptions, create_agent_session_services};
use pi_coding_agent::extensions::backend::{ExtensionRuntime, RUNTIME_ENV};
use pi_coding_agent::extensions::{
    LoadEntry, LoadOptions, load_extensions, load_extensions_after, load_extensions_unfinished,
};
use pi_js::JsBackend;
use pi_js::node_backend::{NodeVersion, find_executable, probe};
use serde_json::{Value, json};

use crate::extensions::harness::{Setup, harness};

const MANIFEST: &str = r#"{
    "name":"example", "type":"module", "pi":{"extensions":["./pi/index.js","./pi/extra.js"]},
    "engines":{"node":">=24.15.0"}
}"#;

const EXTENSION: &str = r#"
export default function (pi) {
  let answer;
  pi.on('tool_call', async () => {
    const [major, minor] = process.version.slice(1).split('.').map(Number);
    if (major < 24 || (major === 24 && minor < 15)) return {block:true, reason:'NODE_TOO_OLD'};
    const {DatabaseSync} = await import('node:sqlite');
    const db = new DatabaseSync(':memory:', {timeout:1000});
    answer = db.prepare('select 42 as answer').get().answer;
    db.close();
  });
  pi.registerTool({
    name:'probe', label:'Probe', description:'Read the result',
    parameters:{type:'object',properties:{}},
    async execute() { return {content:[{type:'text',text:process.version + ':' + answer}],details:{}}; }
  });
}
"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_engine_uses_node_only_when_enabled() {
    let installed = find_executable().and_then(|path| probe(&path).ok());
    let mut runtimes = vec![Some(ExtensionRuntime::QuickJs), Some(ExtensionRuntime::Auto)];
    if std::env::var_os(RUNTIME_ENV).is_none() {
        runtimes.push(None);
    }
    if installed.is_some() {
        runtimes.push(Some(ExtensionRuntime::Node));
    }
    let compatible = installed.is_some_and(|version| version >= NodeVersion::parse("24.15.0").unwrap());
    for runtime in runtimes {
        let h = harness(Setup {
            runtime,
            files: vec![("package.json", MANIFEST.into()), ("pi/index.js", EXTENSION.into())],
            load: vec!["pi/index.js"],
            responses: vec![FauxResponse::tool_call("t1", "probe", json!({})), FauxResponse::text("done")],
            ..Setup::default()
        })
        .await;
        // Auto stays on QuickJS when the installed Node is outside the package's range.
        let node = match runtime {
            Some(ExtensionRuntime::Node) => installed.is_some(),
            Some(ExtensionRuntime::Auto) => compatible,
            _ => false,
        };
        assert_eq!(matches!(h.runner.backend(), JsBackend::Node { .. }), node, "{runtime:?}");
        h.session.prompt("run probe", Vec::new()).await.unwrap();
        assert!(h.errors().is_empty(), "{:?}", h.errors());
        let expected = match installed {
            Some(version) if node && version >= NodeVersion::parse("24.15.0").unwrap() => format!("{version}:42"),
            _ => "NODE_TOO_OLD".into(),
        };
        assert!(
            h.transcript().iter().any(|message| message.starts_with("toolResult: ") && message.contains(&expected)),
            "{runtime:?}: {:?}",
            h.transcript()
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_rechecks_the_trusted_extension_set_and_warns_once() {
    let root = tempfile::tempdir().unwrap();
    let cwd = root.path().join("work");
    let agent = root.path().join("agent");
    let package = cwd.join(".pi/extensions/example");
    std::fs::create_dir_all(package.join("pi")).unwrap();
    std::fs::create_dir_all(agent.join("extensions")).unwrap();
    let user = agent.join("extensions/user.js");
    std::fs::write(&user, "export default () => {};").unwrap();
    std::fs::write(package.join("package.json"), MANIFEST).unwrap();
    let entries: Vec<_> = ["pi/index.js", "pi/extra.js"]
        .iter()
        .map(|path| {
            let path = package.join(path);
            std::fs::write(&path, "export default () => {};").unwrap();
            LoadEntry::file(path)
        })
        .collect();
    let mut options = CreateServicesOptions::new(&cwd, &agent);
    options.credential_env = Some(crate::offline_guard::credential_free_env());
    let services = create_agent_session_services(options).await;
    let installed = find_executable().and_then(|path| probe(&path).ok());
    for runtime in [ExtensionRuntime::QuickJs, ExtensionRuntime::Auto] {
        let mut load = LoadOptions {
            runtime: Some(runtime),
            entries: Some(vec![LoadEntry::file(user.clone())]),
            ..Default::default()
        };
        let first = load_extensions_unfinished(&services, &load).await;
        assert!(first.diagnostics.is_empty());
        assert_eq!(first.runner.as_ref().unwrap().backend(), &JsBackend::QuickJs);
        load.entries.as_mut().unwrap().extend(entries.clone());
        let loaded = load_extensions_after(&services, &load, first).await;
        let runner = loaded.runner.expect("extension host");
        let auto = runtime == ExtensionRuntime::Auto;
        let compatible = installed.is_some_and(|version| version >= NodeVersion::parse("24.15.0").unwrap());
        assert_eq!(matches!(runner.backend(), JsBackend::Node { .. }), auto && compatible);
        let warn = auto && !compatible;
        assert_eq!(loaded.diagnostics.len(), usize::from(warn), "{runtime:?}: {:?}", loaded.diagnostics);
        if warn {
            let message = &loaded.diagnostics[0].message;
            assert_eq!(message.matches("example (>=24.15.0)").count(), 1, "{message}");
            assert!(message.contains("PI_NODE_PATH"), "{message}");
            assert!(message.contains("Using QuickJS."), "{message}");
            assert_eq!(message.contains("outside their engines.node ranges"), installed.is_some(), "{message}");
        }
        runner.shutdown();
    }
}

async fn untrusted_services(cwd: &Path, agent: &Path) -> AgentSessionServices {
    let mut options = CreateServicesOptions::new(cwd, agent);
    options.credential_env = Some(crate::offline_guard::credential_free_env());
    options.project_trusted = Some(false);
    options.resources.home = Some(agent.join("home"));
    create_agent_session_services(options).await
}

fn engine_package(dir: &Path, mut manifest: Value) -> LoadEntry {
    std::fs::create_dir_all(dir).unwrap();
    manifest["type"] = json!("module");
    manifest["pi"]["extensions"] = json!(["index.js"]);
    std::fs::write(dir.join("package.json"), manifest.to_string()).unwrap();
    let entry = dir.join("index.js");
    std::fs::write(&entry, "export default () => {};").unwrap();
    LoadEntry::file(entry)
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_fallback_after_trust_matches_a_fresh_load() {
    let installed = find_executable().and_then(|path| probe(&path).ok());
    for case in ["runtime", "addon", "compatible", "incompatible"] {
        let root = tempfile::tempdir().unwrap();
        let agent = root.path().join("agent");
        let cwd = root.path().join("work");
        let user = engine_package(&agent.join("extensions/user"), json!({"name":"user","engines":{"node":">=999"}}));
        let project = cwd.join(".pi/extensions/trusted");
        let range = if case == "compatible" { ">=24.15.0" } else { ">=998" };
        let mut manifest = json!({"name":"trusted", "engines":{"node":range}});
        if case == "runtime" {
            manifest["pi"]["runtime"] = json!("node");
        }
        let trusted = engine_package(&project, manifest);
        if case == "addon" {
            std::fs::write(project.join("binding.node"), []).unwrap();
        }
        let services = untrusted_services(&cwd, &agent).await;
        let mut load =
            LoadOptions { runtime: Some(ExtensionRuntime::Auto), entries: Some(vec![user]), ..Default::default() };
        let first = load_extensions_unfinished(&services, &load).await;
        let original = first.runner.clone().unwrap();
        assert_eq!(original.backend(), &JsBackend::QuickJs);
        assert_eq!(first.diagnostics.len(), 1);
        services.settings.set_project_trusted(true);
        load.entries.as_mut().unwrap().push(trusted);
        let loaded = load_extensions_after(&services, &load, first).await;
        let runner = loaded.runner.unwrap();
        let matched = case == "compatible" && installed.is_some_and(|v| v >= NodeVersion::parse("24.15.0").unwrap());
        let node = matched || (matches!(case, "runtime" | "addon") && installed.is_some());
        assert_eq!(matches!(runner.backend(), JsBackend::Node { .. }), node, "{case}");
        assert_eq!(Arc::ptr_eq(&original, &runner), !node, "{case}");
        assert_eq!(loaded.diagnostics.len(), 1, "{case}: {:?}", loaded.diagnostics);
        let message = &loaded.diagnostics[0].message;
        assert_eq!(message.matches("user (>=999)").count(), 1, "{case}: {message}");
        assert_eq!(message.contains("trusted ("), !matched, "{case}: {message}");
        assert_eq!(message.contains("Using QuickJS."), !node, "{case}: {message}");
        runner.shutdown();

        let fresh = load_extensions(&services, &load).await;
        let clean = fresh.runner.unwrap();
        assert_eq!(runner.backend(), clean.backend(), "{case}");
        assert_eq!(loaded.diagnostics, fresh.diagnostics, "{case}");
        clean.shutdown();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn trusted_runtime_settings_replace_the_pretrust_decision() {
    if std::env::var_os(RUNTIME_ENV).is_some() {
        return; // The environment overrides both settings.
    }
    let installed = find_executable().and_then(|path| probe(&path).ok()).is_some();
    for (global, project) in [("auto", "node"), ("node", "auto"), ("auto", "quickjs")] {
        let root = tempfile::tempdir().unwrap();
        let agent = root.path().join("agent");
        let cwd = root.path().join("work");
        let user = engine_package(&agent.join("extensions/user"), json!({"name":"user","engines":{"node":">=999"}}));
        let pi = cwd.join(".pi");
        std::fs::create_dir_all(&pi).unwrap();
        for (dir, runtime) in [(&agent, global), (&pi, project)] {
            std::fs::write(dir.join("settings.json"), json!({"extensionRuntime":runtime}).to_string()).unwrap();
        }
        let services = untrusted_services(&cwd, &agent).await;
        let load = LoadOptions { entries: Some(vec![user]), ..Default::default() };
        let first = load_extensions_unfinished(&services, &load).await;
        let original = first.runner.clone().unwrap();
        let was_node = global == "node" && installed;
        assert_eq!(matches!(original.backend(), JsBackend::Node { .. }), was_node);
        services.settings.set_project_trusted(true);
        let loaded = load_extensions_after(&services, &load, first).await;
        let runner = loaded.runner.unwrap();
        let node = project == "node" && installed;
        assert_eq!(matches!(runner.backend(), JsBackend::Node { .. }), node, "{global} -> {project}");
        assert_eq!(Arc::ptr_eq(&original, &runner), was_node == node);
        assert_eq!(loaded.diagnostics.len(), usize::from(project != "quickjs"));
        if let Some(warning) = loaded.diagnostics.first() {
            assert_eq!(warning.message.contains("Using QuickJS."), !node);
            assert!(warning.message.contains("user (>=999)"));
        }
        runner.shutdown();
    }
}
