//! Extension packages that check the running Node version before opening SQLite.

use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::agent_session::{CreateServicesOptions, create_agent_session_services};
use pi_coding_agent::extensions::backend::{ExtensionRuntime, RUNTIME_ENV};
use pi_coding_agent::extensions::{LoadEntry, LoadOptions, load_extensions_after, load_extensions_unfinished};
use pi_js::JsBackend;
use pi_js::node_backend::{NodeVersion, find_executable, probe};
use serde_json::json;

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
