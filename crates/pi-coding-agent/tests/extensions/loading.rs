//! Loading: order, failures, async factories, directories and manifests, settings entries,
//! flags, and the `project_trust` pass.

use std::sync::Arc;

use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::agent_session::{AgentSessionServices, CreateServicesOptions, create_agent_session_services};
use pi_coding_agent::app::{AppOptions, TrustPassSlot, extension_trust_decision, extension_trust_pass};
use pi_coding_agent::extension_ui::ExtensionMode;
use pi_coding_agent::extensions::{
    LoadEntry, LoadOptions, LoadedExtensions, discover_extensions_in_dir, load_extensions, load_extensions_after,
    load_extensions_unfinished, resolve_extension_entries,
};
use pi_coding_agent::session::SessionManager;
use pi_coding_agent::settings::SettingsManager;
use serde_json::{Value, json};

use crate::extensions::harness::{RecordingUi, Setup, harness};

fn transform(suffix: &str) -> String {
    format!(
        "export default function (pi) {{\n\tpi.on(\"input\", (event) => ({{ action: \"transform\", text: event.text + \" {suffix}\" }}));\n}}\n"
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn handlers_run_in_load_order_and_failures_stay_with_their_extension() {
    let failing =
        "export default function (pi) {\n\tpi.on(\"before_agent_start\", () => { throw new Error(\"nope\"); });\n}\n";
    let h = harness(Setup {
        files: vec![
            ("a.ts", transform("A")),
            ("broken.ts", "export default function () { throw new Error(\"load failure\"); }\n".into()),
            ("b.ts", transform("B")),
            ("failing.ts", failing.into()),
        ],
        load: vec!["a.ts", "broken.ts", "b.ts", "failing.ts"],
        responses: vec![FauxResponse::text("ok")],
        ..Setup::default()
    })
    .await;
    h.session.prompt("x", Vec::new()).await.unwrap();
    assert_eq!(h.last_prompt(), "x A B");
    let errors = h.errors();
    assert!(errors.iter().any(|error| error.starts_with("load: ") && error.contains("load failure")), "{errors:?}");
    assert!(errors.iter().any(|error| error == "before_agent_start: nope"), "{errors:?}");
    assert_eq!(h.runner.extension_paths().len(), 3, "{:?}", h.runner.extension_paths());
}

#[tokio::test(flavor = "multi_thread")]
async fn async_factories_finish_before_the_session_and_handlers_unsubscribe() {
    let source = r#"export default async function (pi) {
	await new Promise((resolve) => setTimeout(resolve, 20));
	const off = pi.on("input", () => ({ action: "transform", text: "removed" }));
	off();
	pi.on("input", (event) => ({ action: "transform", text: event.text + "!" }));
}
"#;
    let h = harness(Setup {
        files: vec![("async.ts", source.into())],
        load: vec!["async.ts"],
        responses: vec![FauxResponse::text("ok")],
        ..Setup::default()
    })
    .await;
    h.session.prompt("hi", Vec::new()).await.unwrap();
    assert_eq!(h.last_prompt(), "hi!");
    assert_eq!(h.errors(), Vec::<String>::new());
}

#[test]
fn directories_resolve_through_manifests_and_index_files() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    std::fs::create_dir_all(dir.join("pkg/src")).unwrap();
    std::fs::write(dir.join("pkg/package.json"), json!({"pi": {"extensions": ["./src/main.ts"]}}).to_string()).unwrap();
    std::fs::write(dir.join("pkg/src/main.ts"), "export default function () {}\n").unwrap();
    std::fs::create_dir_all(dir.join("plain")).unwrap();
    std::fs::write(dir.join("plain/index.ts"), "export default function () {}\n").unwrap();
    std::fs::write(dir.join("single.js"), "export default function () {}\n").unwrap();
    std::fs::write(dir.join("notes.md"), "not an extension\n").unwrap();
    assert_eq!(resolve_extension_entries(&dir.join("pkg")), Some(vec![dir.join("pkg/src/main.ts")]));
    assert_eq!(resolve_extension_entries(&dir.join("plain")), Some(vec![dir.join("plain/index.ts")]));
    let mut found = discover_extensions_in_dir(dir);
    found.sort();
    assert_eq!(found, vec![dir.join("pkg/src/main.ts"), dir.join("plain/index.ts"), dir.join("single.js")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_entries_load_and_builtin_entries_are_left_to_the_host() {
    let root = tempfile::tempdir().unwrap();
    let (cwd, agent_dir) = (root.path().join("work"), root.path().join("agent"));
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::create_dir_all(&agent_dir).unwrap();
    let file = root.path().join("tool.ts");
    let source = r#"import { Type } from "typebox";
export default function (pi) {
	pi.registerTool({ name: "from_settings", label: "x", description: "x", parameters: Type.Object({}),
		async execute() { return { content: [{ type: "text", text: "ok" }] }; } });
}
"#;
    std::fs::write(&file, source).unwrap();
    let settings = json!({"extensions": [file.display().to_string(), "builtin:mcp"]});
    let services = create_agent_session_services(CreateServicesOptions {
        settings: Some(Arc::new(SettingsManager::in_memory(settings))),
        ..CreateServicesOptions::new(&cwd, &agent_dir)
    })
    .await;
    let loaded = load_extensions(&services, &LoadOptions::default()).await;
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let runner = loaded.runner.expect("runner");
    assert_eq!(runner.extension_paths(), vec![file.display().to_string()]);
    assert!(runner.registry().tools.iter().any(|tool| tool.name == "from_settings"));
    runner.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
async fn flags_and_the_session_start_event_reach_extensions() {
    let source = r#"export default function (pi) {
	pi.registerFlag("plan", { description: "Plan first", type: "boolean", default: false });
	pi.registerFlag("level", { type: "string", default: "low" });
	pi.on("session_start", (_event, ctx) => ctx.ui.notify(`plan=${pi.getFlag("plan")} level=${pi.getFlag("level")}`));
}
"#;
    let h = harness(Setup {
        files: vec![("flags.ts", source.into())],
        load: vec!["flags.ts"],
        flags: vec![("plan", json!(true))],
        ..Setup::default()
    })
    .await;
    assert_eq!(h.ui.calls(), vec!["notify(info): plan=true level=low"]);
    let start = json!({"type": "session_start", "reason": "resume", "previousSessionFile": "/old.jsonl"});
    let source = "export default function (pi) {\n\tpi.on(\"session_start\", (event, ctx) => ctx.ui.notify(`${event.reason} ${event.previousSessionFile}`));\n}\n";
    let resumed = harness(Setup {
        files: vec![("start.ts", source.into())],
        load: vec!["start.ts"],
        start_event: Some(start),
        ..Setup::default()
    })
    .await;
    assert_eq!(resumed.ui.calls(), vec!["notify(info): resume /old.jsonl"]);
    let registry = h.runner.registry();
    let flag = registry.flag("plan").expect("plan flag");
    assert_eq!((flag.kind.as_str(), flag.description.as_deref()), ("boolean", Some("Plan first")));
}

#[tokio::test(flavor = "multi_thread")]
async fn pi_ai_models_entry_point_loads_under_both_scopes() {
    let source = r#"import { clampThinkingLevel, getSupportedThinkingLevels, hasApi, modelsAreEqual } from "@earendil-works/pi-ai/models";
import * as legacy from "@mariozechner/pi-ai/models";
export default function (pi) {
	pi.on("session_start", (_event, ctx) => {
		const model = { provider: "p", id: "m", api: "openai-completions", reasoning: true, thinkingLevelMap: { xhigh: "max", minimal: null } };
		ctx.ui.notify(`levels ${getSupportedThinkingLevels(model).join(",")}`);
		ctx.ui.notify(`clamp ${clampThinkingLevel(model, "minimal")} ${clampThinkingLevel(model, "max")} ${clampThinkingLevel({ reasoning: false }, "high")}`);
		ctx.ui.notify(`api ${hasApi(model, "openai-completions")} ${hasApi({ ...model, type: "image" }, "openai-completions")}`);
		ctx.ui.notify(`equal ${modelsAreEqual(model, { ...model })} ${modelsAreEqual(model, null)} ${legacy.clampThinkingLevel === clampThinkingLevel}`);
	});
}
"#;
    let h =
        harness(Setup { files: vec![("models.ts", source.into())], load: vec!["models.ts"], ..Setup::default() }).await;
    assert_eq!(h.errors(), Vec::<String>::new());
    assert_eq!(
        h.ui.calls(),
        [
            "notify(info): levels off,low,medium,high,xhigh",
            "notify(info): clamp low xhigh off",
            "notify(info): api true false",
            "notify(info): equal true false true",
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn pi_ai_compat_prices_usage_like_upstream() {
    let source = r#"import { calculateCost, modelsAreEqual } from "@earendil-works/pi-ai";
export default function (pi) {
	pi.on("session_start", (_event, ctx) => {
		const cost = { input: 1, output: 2, cacheRead: 0.5, cacheWrite: 1.25, tiers: [{ inputTokensAbove: 1000, input: 3, output: 4, cacheRead: 1, cacheWrite: 2 }] };
		const model = { provider: "p", id: "m", cost };
		const usage = (input) => ({ input, output: 1000, cacheRead: 0, cacheWrite: 100, cacheWrite1h: 40, totalTokens: 0,
			cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0 } });
		const small = usage(500);
		const large = usage(2000);
		calculateCost(model, small);
		const returned = calculateCost(model, large);
		ctx.ui.notify(`small ${small.cost.input} ${small.cost.output} ${small.cost.cacheWrite} ${small.cost.total.toFixed(6)}`);
		ctx.ui.notify(`large ${large.cost.input} ${large.cost.output} ${large.cost.cacheWrite} ${returned === large.cost}`);
		const image = { ...model, type: "image" };
		ctx.ui.notify(`equal ${modelsAreEqual(model, { ...model })} ${modelsAreEqual(model, image)} ${modelsAreEqual(null, model)}`);
	});
}
"#;
    let h = harness(Setup { files: vec![("cost.ts", source.into())], load: vec!["cost.ts"], ..Setup::default() }).await;
    assert_eq!(h.errors(), Vec::<String>::new());
    assert_eq!(
        h.ui.calls(),
        [
            "notify(info): small 0.0005 0.002 0.000155 0.002655",
            "notify(info): large 0.006 0.004 0.00036 true",
            "notify(info): equal true false false",
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn project_trust_handlers_decide_with_the_startup_ui() {
    let root = tempfile::tempdir().unwrap();
    let (cwd, agent_dir) = (root.path().join("work"), root.path().join("agent"));
    std::fs::create_dir_all(cwd.join(".pi/extensions")).unwrap();
    std::fs::write(cwd.join(".pi/extensions/project.ts"), "export default function () {}\n").unwrap();
    std::fs::create_dir_all(agent_dir.join("extensions")).unwrap();
    let source = r#"export default function (pi) {
	pi.on("project_trust", async (event, ctx) => {
		const choice = await ctx.ui.select(`Trust ${event.cwd}? (${ctx.mode}, ${ctx.hasUI})`, ["Trust", "Skip"]);
		return choice === "Trust" ? { trusted: "yes", remember: true } : undefined;
	});
}
"#;
    std::fs::write(agent_dir.join("extensions/trust.ts"), source).unwrap();
    let ui = Arc::new(RecordingUi::default());
    ui.answers.lock().unwrap().push("Trust".into());
    let options = AppOptions {
        agent_dir: agent_dir.clone(),
        project_trust_ui: Some((ui.clone(), ExtensionMode::Tui)),
        ..AppOptions::default()
    };
    let (decision, diagnostics) = extension_trust_decision(&options, &cwd).await;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let decision = decision.expect("a decision");
    assert!(decision.trusted && decision.remember);
    assert_eq!(ui.calls(), vec![format!("select: Trust {}? (tui, true) [Trust, Skip]", cwd.display())]);
    let skipped = AppOptions { project_trust_override: Some(false), ..options };
    assert!(extension_trust_decision(&skipped, &cwd).await.0.is_none());
}

/// An extension whose factory appends `name` to `log`, then runs `body`.
fn logged(log: &std::path::Path, name: &str, body: &str) -> String {
    let log = serde_json::to_string(&log.display().to_string()).unwrap();
    format!(
        "import {{ appendFileSync }} from \"node:fs\";\nconst log = {log};\nexport default function (pi) {{\n\tappendFileSync(log, \"{name}\\n\");\n{body}}}\n"
    )
}

fn read_log(log: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(log).unwrap_or_default().lines().map(str::to_string).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_load_continues_an_unfinished_load_of_some_of_its_files() {
    let root = tempfile::tempdir().unwrap();
    let (cwd, agent_dir, log) = (root.path().join("work"), root.path().join("agent"), root.path().join("log"));
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::create_dir_all(&agent_dir).unwrap();
    let entry = |name: &str| {
        let path = root.path().join(format!("{name}.ts"));
        std::fs::write(&path, logged(&log, name, "")).unwrap();
        LoadEntry::file(path)
    };
    let (a, b, c) = (entry("a"), entry("b"), entry("c"));
    let load = |entries: &[&LoadEntry]| LoadOptions {
        entries: Some(entries.iter().map(|entry| (*entry).clone()).collect()),
        ..LoadOptions::default()
    };
    let services = create_agent_session_services(CreateServicesOptions::new(&cwd, &agent_dir)).await;
    let first = load_extensions_unfinished(&services, &load(&[&a, &b])).await;
    let runner = first.runner.clone().expect("runner");
    let kept = load_extensions_after(&services, &load(&[&a, &b, &c]), first).await;
    assert!(kept.diagnostics.is_empty(), "{:?}", kept.diagnostics);
    assert!(Arc::ptr_eq(kept.runner.as_ref().unwrap(), &runner), "the runner takes the rest");
    assert_eq!(runner.extension_paths(), [a.path.clone(), b.path.clone(), c.path.clone()]);
    assert_eq!(read_log(&log), ["a", "b", "c"]);
    runner.shutdown();
    std::fs::remove_file(&log).unwrap();

    let first = load_extensions_unfinished(&services, &load(&[&a])).await;
    let reordered = load_extensions_after(&services, &load(&[&c, &a]), first).await.runner.expect("runner");
    assert_eq!(reordered.extension_paths(), [c.path.clone(), a.path.clone()]);
    assert_eq!(read_log(&log), ["a", "c"], "a file before the loaded ones loads after them");
    reordered.shutdown();
    std::fs::remove_file(&log).unwrap();

    let first = load_extensions_unfinished(&services, &load(&[&a, &b])).await;
    let dropped = load_extensions_after(&services, &load(&[&b, &c]), first).await.runner.expect("runner");
    assert_eq!(dropped.extension_paths(), [b.path.clone(), c.path.clone()]);
    assert_eq!(read_log(&log), ["a", "b", "b", "c"], "a list without a loaded file loads again");
    dropped.shutdown();
    std::fs::remove_file(&log).unwrap();

    let first = load_extensions_unfinished(&services, &load(&[&a])).await;
    let twice = LoadEntry { path: b.path.clone(), ..c.clone() };
    let twice = load_extensions_after(&services, &load(&[&a, &b, &twice]), first).await.runner.expect("runner");
    assert_eq!(read_log(&log), ["a", "a", "b", "c"], "a list with one path twice loads again");
    twice.shutdown();
    std::fs::remove_file(&log).unwrap();

    let first = load_extensions_unfinished(&services, &load(&[&a, &a])).await;
    let once = load_extensions_after(&services, &load(&[&a]), first).await.runner.expect("runner");
    assert_eq!(once.extension_paths(), vec![a.path.clone()]);
    assert_eq!(read_log(&log), ["a", "a", "a"], "so does a first list with one path twice");
    once.shutdown();
    std::fs::remove_file(&log).unwrap();

    let first = load_extensions_unfinished(&services, &load(&[&a])).await;
    let runtime = Some(pi_coding_agent::settings::schema::ExtensionRuntime::QuickJs);
    let requested = LoadOptions { runtime, ..load(&[&a]) };
    let requested = load_extensions_after(&services, &requested, first).await.runner.expect("runner");
    assert_eq!(read_log(&log), ["a", "a"], "another requested runtime loads again");
    requested.shutdown();
    std::fs::remove_file(&log).unwrap();

    let finished = load_extensions(&services, &load(&[&b])).await;
    let again = load_extensions_after(&services, &load(&[&b, &c]), finished).await.runner.expect("runner");
    assert_eq!(read_log(&log), ["b", "b", "c"], "a finished load registered its providers already");
    again.shutdown();
}

/// What a load leaves: extensions in order of path, errors, the models of provider `dup`, the
/// default of flag `level`, and the MCP servers.
fn outcome(loaded: &LoadedExtensions, services: &AgentSessionServices) -> Value {
    let runner = loaded.runner.as_ref().expect("runner");
    let all = services.model_runtime.all_models();
    let models: Vec<String> = all.into_iter().filter(|model| model.provider == "dup").map(|model| model.id).collect();
    // Every file registers `level`; which one the conflict names follows the list.
    let errors: Vec<&str> = loaded
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .filter(|message| !message.contains("Flag \"--level\" conflicts with"))
        .collect();
    let level = runner.registry().flag("level").map(|flag| flag.default.clone());
    let mut extensions = runner.extension_paths();
    extensions.sort();
    let servers: Vec<String> = runner.mcp_registry().list().iter().map(|server| format!("{server:?}")).collect();
    json!({"extensions": extensions, "errors": errors, "models": models, "level": level, "servers": servers})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_continued_load_registers_in_the_order_the_files_loaded() {
    let root = tempfile::tempdir().unwrap();
    let (cwd, agent_dir) = (root.path().join("work"), root.path().join("agent"));
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::create_dir_all(&agent_dir).unwrap();
    let model = |id: &str| {
        format!(
            "{{ id: \"{id}\", name: \"{id}\", api: \"dup-api\", provider: \"dup\", baseUrl: \"http://127.0.0.1:9/v1\", \
             reasoning: false, input: [\"text\"], cost: {{ input: 0, output: 0, cacheRead: 0, cacheWrite: 0 }}, \
             contextWindow: 4096, maxTokens: 256 }}"
        )
    };
    // Each file claims the same provider and flag, and `same-server` the MCP server of `one`.
    let entry = |name: &str, server: &str, provider: String| {
        let source = format!(
            "export default function (pi) {{\n\tpi.registerProvider({provider});\n\
             \tpi.registerFlag(\"level\", {{ type: \"string\", default: \"{name}\" }});\n\
             \tpi.registerMcpServer(\"{server}\", {{ command: \"{name}\" }});\n}}\n"
        );
        let path = root.path().join(format!("{name}.ts"));
        std::fs::write(&path, source).unwrap();
        LoadEntry::file(path)
    };
    let config = |name: &str| {
        let model = model(name);
        format!(
            "\"dup\", {{ baseUrl: \"http://127.0.0.1:9/v1\", api: \"openai-completions\", apiKey: \"k\", models: [{model}] }}"
        )
    };
    let unused = "() => { throw new Error(\"unused\"); }";
    let native = format!(
        "{{ id: \"dup\", name: \"Dup\", baseUrl: \"http://127.0.0.1:9/v1\", getModels: () => [{}], stream: {unused}, \
         streamSimple: {unused} }}",
        model("native")
    );
    let files = [
        entry("native", "a", native),
        entry("one", "b", config("one")),
        entry("two", "c", config("two")),
        entry("same-server", "b", config("same-server")),
    ];
    let load = |entries: &[usize]| LoadOptions {
        entries: Some(entries.iter().map(|index| files[*index].clone()).collect()),
        ..LoadOptions::default()
    };
    // The file of the first load, the final list, the model of `dup` (provider objects win, then
    // the last config), and the default of `level`, which the first file sets.
    let cases = [
        (0, vec![0, 1], "native", "native"),
        (1, vec![0, 1], "native", "one"),
        (1, vec![1, 2], "two", "one"),
        (2, vec![1, 2], "one", "two"),
        (1, vec![2, 1], "two", "one"),
        (1, vec![1, 3], "one", "one"),
        (1, vec![3, 1], "one", "one"),
        (3, vec![2, 1, 3], "two", "same-server"),
    ];
    for (first, last, model, level) in cases {
        let loaded: Vec<usize> =
            std::iter::once(first).chain(last.iter().copied().filter(|file| *file != first)).collect();
        let services = create_agent_session_services(CreateServicesOptions::new(&cwd, &agent_dir)).await;
        let single = load_extensions(&services, &load(&loaded)).await;
        let expected = outcome(&single, &services);
        assert_eq!((&expected["models"], &expected["level"]), (&json!([model]), &json!(level)), "{last:?}: {expected}");
        assert_eq!(expected["errors"].as_array().unwrap().len(), usize::from(last.contains(&3)), "{expected}");
        single.runner.unwrap().shutdown();

        let services = create_agent_session_services(CreateServicesOptions::new(&cwd, &agent_dir)).await;
        let pass = load_extensions_unfinished(&services, &load(&[first])).await;
        let runner = pass.runner.clone().unwrap();
        assert_eq!(outcome(&pass, &services)["models"], json!([]), "an unfinished load registers no provider");
        let continued = load_extensions_after(&services, &load(&last), pass).await;
        assert!(Arc::ptr_eq(continued.runner.as_ref().unwrap(), &runner));
        assert_eq!(outcome(&continued, &services), expected, "{first} then {last:?}");
        let loaded = runner.extension_paths();
        let in_list = last.iter().map(|file| files[*file].path.clone()).filter(|path| loaded.contains(path));
        assert_eq!(loaded, in_list.collect::<Vec<_>>(), "handlers run in the order of the list");
        runner.shutdown();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_extension_that_fails_to_load_does_not_decide_project_trust() {
    let root = tempfile::tempdir().unwrap();
    let (cwd, options) = trust_fixture(root.path(), "undefined", true);
    let server = "export default function (pi) {\n\tpi.registerMcpServer(\"docs\", { command: \"docs\" });\n";
    let extensions = options.agent_dir.join("extensions");
    std::fs::write(extensions.join("a.ts"), format!("{server}}}\n")).unwrap();
    let handler = "\tpi.on(\"project_trust\", () => ({ trusted: \"yes\" }));\n";
    std::fs::write(extensions.join("b.ts"), format!("{server}{handler}}}\n")).unwrap();
    let (pass, _) = extension_trust_pass(&options, &cwd).await;
    assert!(pass.expect("a pass").decision().is_none(), "the second claim of a server name fails the extension");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_or_flag_of_two_extensions_is_a_load_error() {
    let root = tempfile::tempdir().unwrap();
    let agent_dir = root.path().join("agent");
    std::fs::create_dir_all(&agent_dir).unwrap();
    let entries: Vec<LoadEntry> = ["a", "b", "c"]
        .into_iter()
        .map(|name| {
            let tool = if name == "c" { "own" } else { "shared" };
            let source = format!(
                "import {{ Type }} from \"typebox\";\nexport default function (pi) {{\n\
                 \tpi.registerTool({{ name: \"{tool}\", label: \"x\", description: \"x\", parameters: Type.Object({{}}),\n\
                 \t\tasync execute() {{ return {{ content: [{{ type: \"text\", text: \"{name}\" }}] }}; }} }});\n\
                 \tpi.registerFlag(\"mode\", {{ type: \"string\", default: \"{name}\" }});\n}}\n"
            );
            let path = root.path().join(format!("{name}.ts"));
            std::fs::write(&path, source).unwrap();
            LoadEntry::file(path)
        })
        .collect();
    let services = create_agent_session_services(CreateServicesOptions::new(root.path(), &agent_dir)).await;
    let options = LoadOptions { entries: Some(entries.clone()), ..LoadOptions::default() };
    let loaded = load_extensions(&services, &options).await;
    let errors: Vec<&str> = loaded.diagnostics.iter().map(|diagnostic| diagnostic.message.as_str()).collect();
    let [a, b, c] = [0, 1, 2].map(|index| entries[index].path.as_str());
    assert_eq!(
        errors,
        [
            format!("Failed to load extension \"{b}\": Tool \"shared\" conflicts with {a}"),
            format!("Failed to load extension \"{b}\": Flag \"--mode\" conflicts with {a}"),
            format!("Failed to load extension \"{c}\": Flag \"--mode\" conflicts with {a}"),
        ]
    );
    let runner = loaded.runner.expect("runner");
    assert_eq!(runner.extension_paths().len(), 3, "the extensions stay loaded, as upstream");
    runner.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_name_that_shares_a_namespace_fails_the_extension() {
    let root = tempfile::tempdir().unwrap();
    let agent_dir = root.path().join("agent");
    std::fs::create_dir_all(&agent_dir).unwrap();
    let entries: Vec<LoadEntry> = [("a", "my-server"), ("b", "my_server")]
        .into_iter()
        .map(|(name, server)| {
            let path = root.path().join(format!("{name}.ts"));
            let source = format!(
                "export default function (pi) {{\n\tpi.registerMcpServer(\"{server}\", {{ command: \"{name}\" }});\n}}\n"
            );
            std::fs::write(&path, source).unwrap();
            LoadEntry::file(path)
        })
        .collect();
    let services = create_agent_session_services(CreateServicesOptions::new(root.path(), &agent_dir)).await;
    let options = LoadOptions { entries: Some(entries.clone()), ..LoadOptions::default() };
    let loaded = load_extensions(&services, &options).await;
    let runner = loaded.runner.clone().expect("runner");
    assert_eq!(runner.extension_paths(), [entries[0].path.clone()], "b.ts fails to load");
    let errors: Vec<&str> = loaded.diagnostics.iter().map(|diagnostic| diagnostic.message.as_str()).collect();
    assert!(
        errors
            .iter()
            .any(|error| error.contains("MCP server \"my_server\" conflicts with registered server \"my-server\"")),
        "{errors:?}"
    );
    let servers: Vec<String> = runner.mcp_registry().list().into_iter().map(|server| server.name).collect();
    assert_eq!(servers, ["my-server"]);
    runner.shutdown();
}

/// A cwd whose `.pi/settings.json` needs a trust decision, and a user extension whose
/// `project_trust` handler logs `trust` and returns `answer`; with `project_extension`, the
/// project also has an extension. Every factory logs its name.
fn trust_fixture(root: &std::path::Path, answer: &str, project_extension: bool) -> (std::path::PathBuf, AppOptions) {
    let (cwd, agent_dir, log) = (root.join("work"), root.join("agent"), root.join("log"));
    std::fs::create_dir_all(cwd.join(".pi/extensions")).unwrap();
    std::fs::write(cwd.join(".pi/settings.json"), "{}").unwrap();
    if project_extension {
        std::fs::write(cwd.join(".pi/extensions/project.ts"), logged(&log, "project", "")).unwrap();
    }
    std::fs::create_dir_all(agent_dir.join("extensions")).unwrap();
    let handler =
        format!("\tpi.on(\"project_trust\", () => {{ appendFileSync(log, \"trust\\n\"); return {answer}; }});\n");
    std::fs::write(agent_dir.join("extensions/user.ts"), logged(&log, "user", &handler)).unwrap();
    let mut options = AppOptions {
        agent_dir: agent_dir.clone(),
        credential_env: Some(crate::offline_guard::credential_free_env()),
        ..AppOptions::default()
    };
    options.resources.home = Some(agent_dir.join("home"));
    (cwd, options)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_project_trust_pass_loads_user_extensions_once() {
    for answer in ["{ trusted: \"yes\" }", "{ trusted: \"no\" }"] {
        let root = tempfile::tempdir().unwrap();
        let (cwd, options) = trust_fixture(root.path(), answer, false);
        let user = options.agent_dir.join("extensions").join("user.ts").display().to_string();
        let log = root.path().join("log");
        let runtime = crate::offline_guard::app_runtime(options, SessionManager::in_memory(&cwd)).await;
        assert_eq!(runtime.session().extension_runner().expect("runner").extension_paths(), [user]);
        runtime.dispose().await;
        assert_eq!(read_log(&log), ["user", "trust"], "{answer}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn project_extensions_come_first_and_each_factory_runs_once() {
    let root = tempfile::tempdir().unwrap();
    let (cwd, options) = trust_fixture(root.path(), "{ trusted: \"yes\" }", true);
    let log = root.path().join("log");
    let runtime = crate::offline_guard::app_runtime(options.clone(), SessionManager::in_memory(&cwd)).await;
    let paths = runtime.session().extension_runner().expect("runner").extension_paths();
    runtime.dispose().await;
    assert_eq!(read_log(&log), ["user", "trust", "project"], "each factory runs once");
    std::fs::remove_file(&log).unwrap();
    let decided = AppOptions { project_trust_override: Some(true), ..options };
    let runtime = crate::offline_guard::app_runtime(decided, SessionManager::in_memory(&cwd)).await;
    assert_eq!(runtime.session().extension_runner().expect("runner").extension_paths(), paths);
    runtime.dispose().await;
    assert_eq!(read_log(&log), ["project", "user"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn trusted_node_fallback_keeps_the_user_factory() {
    for required in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (cwd, mut options) = trust_fixture(root.path(), "{ trusted: \"yes\" }", true);
        options.extension_runtime = Some(pi_coding_agent::settings::schema::ExtensionRuntime::Auto);
        let mut manifest = json!({
            "name":"project", "pi":{"extensions":["extensions/project.ts"]}, "engines":{"node":">=999"}
        });
        if required {
            manifest["pi"]["runtime"] = json!("node");
            // Fail the handshake setup even when Node is available.
            let cache = options.agent_dir.join("cache");
            std::fs::create_dir_all(&cache).unwrap();
            std::fs::write(cache.join("pi-js-node"), []).unwrap();
        }
        std::fs::write(cwd.join(".pi/package.json"), manifest.to_string()).unwrap();
        let runtime = crate::offline_guard::app_runtime(options, SessionManager::in_memory(&cwd)).await;
        let diagnostics = runtime.diagnostics();
        let warnings: Vec<_> = diagnostics.iter().filter(|d| d.message.contains("Using QuickJS.")).collect();
        assert_eq!(warnings.len(), 1, "{diagnostics:?}");
        assert_eq!(warnings[0].message.matches("project (>=999)").count(), 1);
        assert_eq!(runtime.session().extension_runner().unwrap().backend(), &pi_js::JsBackend::QuickJs);
        runtime.dispose().await;
        assert_eq!(read_log(&root.path().join("log")), ["user", "trust", "project"]);
    }
}

#[test]
fn a_fallback_from_node_to_quickjs_loads_extensions_once() {
    let root = tempfile::tempdir().unwrap();
    let (cwd, options) = trust_fixture(root.path(), "{ trusted: \"yes\" }", true);
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_pi"))
        .args(["--extension-runtime", "node", "--help"])
        .current_dir(&cwd)
        .env("PI_CODING_AGENT_DIR", &options.agent_dir)
        .env("HOME", root.path())
        .env("USERPROFILE", root.path())
        .env("PI_OFFLINE", "1")
        .env("PI_NODE_PATH", root.path().join("no-node"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(read_log(&root.path().join("log")), ["user", "trust", "project"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_runtime_keeps_the_startup_trust_pass() {
    let root = tempfile::tempdir().unwrap();
    let (cwd, options) = trust_fixture(root.path(), "undefined", false);
    let store = pi_coding_agent::resources::trust::ProjectTrustStore::new(&options.agent_dir);
    store.set(&cwd, Some(true)).unwrap();
    let (pass, diagnostics) = extension_trust_pass(&options, &cwd).await;
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert!(pass.as_ref().expect("a pass").decision().is_none(), "the handler abstains");
    let options = AppOptions { startup_trust_pass: TrustPassSlot::new(pass), ..options };
    let runtime = crate::offline_guard::app_runtime(options, SessionManager::in_memory(&cwd)).await;
    assert!(runtime.session().settings().is_project_trusted(), "the saved decision applies");
    runtime.dispose().await;
    assert_eq!(read_log(&root.path().join("log")), ["user", "trust"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn extensions_see_the_child_process_environment_overlay() {
    pi_ai::env::set_child_process_env("PI_EXTENSION_OVERLAY_TEST", "proxy-from-settings");
    let source = "export default function (pi) {\n\tpi.on(\"input\", (event) => ({ action: \"transform\", text: event.text + \" \" + process.env.PI_EXTENSION_OVERLAY_TEST }));\n}\n";
    let h = harness(Setup {
        files: vec![("env.ts", source.into())],
        load: vec!["env.ts"],
        responses: vec![FauxResponse::text("ok")],
        ..Setup::default()
    })
    .await;
    h.session.prompt("x", Vec::new()).await.unwrap();
    assert_eq!(h.last_prompt(), "x proxy-from-settings");
}

#[tokio::test(flavor = "multi_thread")]
async fn queued_input_runs_input_handlers_and_refuses_extension_commands() {
    use pi_coding_agent::agent_session::{PromptDisposition, StreamingBehavior};
    let source = r#"export default function (pi) {
	pi.on("input", (event) => {
		if (event.text === "drop") return { action: "handled" };
		return { action: "transform", text: `${event.text} (${event.source}/${event.streamingBehavior})` };
	});
	pi.registerCommand("cmd", { handler: async () => {} });
}
"#;
    let h = harness(Setup {
        files: vec![("input.ts", source.into())],
        load: vec!["input.ts"],
        responses: vec![FauxResponse::Hang],
        ..Setup::default()
    })
    .await;
    let session = h.session.clone();
    let running = tokio::spawn(async move { session.prompt("start", Vec::new()).await });
    crate::extensions::harness::eventually(|| h.session.is_streaming()).await;
    let queue = |text: &'static str, behavior| {
        let session = h.session.clone();
        async move { session.queue_user_input(text, Vec::new(), behavior, "rpc").await }
    };
    assert_eq!(queue("drop", StreamingBehavior::Steer).await.unwrap(), PromptDisposition::Handled);
    assert_eq!(queue("go", StreamingBehavior::FollowUp).await.unwrap(), PromptDisposition::Queued);
    assert_eq!(h.session.follow_up_messages(), ["go (rpc/followUp)"]);
    assert_eq!(h.session.steer("turn", Vec::new()).await.unwrap(), PromptDisposition::Queued);
    assert_eq!(h.session.steering_messages(), ["turn (interactive/steer)"]);
    let error = queue("/cmd now", StreamingBehavior::Steer).await.unwrap_err().to_string();
    assert_eq!(
        error,
        "Extension command \"/cmd\" cannot be queued. Use prompt() or execute the command when not streaming."
    );
    h.session.abort().await;
    let _ = running.await;
}
