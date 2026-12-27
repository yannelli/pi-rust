use super::{LoadEntry, activation};
use crate::agent_session::{CreateServicesOptions, create_agent_session_services, lock};
use crate::extensions::{LoadOptions, load_extensions, load_extensions_after, load_extensions_unfinished};
use crate::resources::{PathMetadata, SourceOrigin, SourceScope, source_info::create_source_info};
use serde_json::json;

fn marker(scope: SourceScope) -> LoadEntry {
    let mut entry = LoadEntry::file("activate.js");
    let metadata = PathMetadata::new("git:yannelli/pi-rust-compile", scope, SourceOrigin::Package);
    entry.source_info = Some(create_source_info(&entry.path, &metadata));
    entry
}

#[test]
fn activation_requires_a_user_package() {
    assert!(activation(&marker(SourceScope::User)));
    assert!(!activation(&marker(SourceScope::Project)));
    assert!(!activation(&LoadEntry::file("activate.js")));
}

#[tokio::test(flavor = "multi_thread")]
async fn native_and_fallback_entries_keep_order_across_trust_and_reload() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let make = |name: &str, source: &str| {
        let path = root.join(name);
        std::fs::write(&path, source).unwrap();
        LoadEntry::file(path)
    };
    let native = make(
        "input.ts",
        r#"export default function(pi: any) {
        pi.on("input", event => ({action:"transform", text:`${event.text}:first`}));
        pi.registerCommand("greet",{handler: (args,ctx) => ctx.ui.notify(args)});
    }"#,
    );
    let fallback = make(
        "other.js",
        r#"export default function(pi) {
        const suffix = ":second";
        pi.on("input", event => ({action:"transform", text:event.text + suffix}));
    }"#,
    );
    let extra = make(
        "tool.js",
        r#"export default function(pi) {
        pi.registerTool({ name:"demo", description:"Demo", parameters:{type:"object",properties:{}},
            async execute() { return {content:[{type:"text",text:"ok"}], details:{}}; } });
    }"#,
    );
    let services = create_agent_session_services(CreateServicesOptions::new(root, root)).await;
    let mut options = LoadOptions {
        entries: Some(vec![native.clone(), marker(SourceScope::User)]),
        flag_values: [("compile".into(), json!("on")), ("compile-bypass".into(), json!(""))].into(),
        ..Default::default()
    };
    let first = load_extensions_unfinished(&services, &options).await;
    options.entries.as_mut().unwrap().extend([fallback, extra]);
    let loaded = load_extensions_after(&services, &options, first).await;
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let runner = loaded.runner.unwrap();
    assert_eq!(lock(runner.compiler.get().unwrap()).session.menu()["title"], "Compile · 2/3 native");
    assert!(runner.registry().command("compile").is_some());
    assert!(runner.registry().command("greet").is_some());
    assert!(runner.registry().flag("compile-bypass").is_some());
    let args = vec![json!("x"), json!(null), json!("interactive"), json!(null)];
    let original = runner.call_json("emitInput", args.clone()).await.unwrap();
    assert_eq!(original["text"], "x:first:second");
    let tool = runner
        .call_json("executeTool", vec![json!("demo"), json!("1"), json!({}), json!(null), json!(null)])
        .await
        .unwrap();
    assert_eq!(tool["content"][0]["text"], "ok");
    runner.shutdown();

    options.flag_values.insert("compile-bypass".into(), json!("input.ts"));
    let runner = load_extensions(&services, &options).await.runner.unwrap();
    assert_eq!(lock(runner.compiler.get().unwrap()).session.menu()["title"], "Compile · 1/3 native");
    assert_eq!(original, runner.call_json("emitInput", args).await.unwrap());
    runner.shutdown();
}
