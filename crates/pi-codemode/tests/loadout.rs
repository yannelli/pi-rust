//! Modes `on` and `only`, the inline budget, and the discovery globals scripts use to find tools.

use crate::support;

use std::collections::HashSet;
use std::sync::Arc;

use pi_codemode::{
    CodemodeMode, CodemodeTool, CodemodeToolInfo, CodemodeToolOptions, ToolExposure, ToolLoadout, ToolNamespace,
    describe_script_call, prepare_codemode_loadout,
};
use serde_json::{Value, json};
use support::*;

fn read_tool() -> CodemodeToolInfo {
    CodemodeToolInfo {
        prompt_guidelines: vec!["Use read to examine files instead of cat or sed.".into()],
        ..CodemodeToolInfo::new(
            "read",
            "Read a file.",
            json!({ "type": "object", "properties": { "path": { "type": "string" } }, "required": ["path"] }),
        )
    }
}

fn echo_tool() -> CodemodeToolInfo {
    CodemodeToolInfo::new("echo", "Echo text back.\n\nSecond paragraph.", json!({ "type": "object" }))
}

fn loadout() -> ToolLoadout {
    let codemode = InfoTool::shared(CodemodeToolInfo::new("codemode", "", json!({})), ToolExposure::ModelOnly);
    let tools = vec![
        InfoTool::shared(read_tool(), ToolExposure::Direct),
        InfoTool::shared(echo_tool(), ToolExposure::Direct),
        codemode,
    ];
    ToolLoadout { declared: tools.clone(), callable: tools.clone(), registered: tools, ..ToolLoadout::default() }
}

#[test]
fn presents_callable_tools_per_mode() {
    let mut loadout = loadout();
    let mut stats = CodemodeToolInfo::new("stats", "Stats.", json!({}));
    stats.output_schema = Some(json!({ "type": "object", "properties": { "n": { "type": "number" } } }));
    let stats = InfoTool::shared(stats, ToolExposure::Direct);
    for list in [&mut loadout.declared, &mut loadout.callable, &mut loadout.registered] {
        list.push(stats.clone());
    }
    let on = prepare_codemode_loadout(&loadout, &CodemodeToolOptions::default(), None);
    // Only tools that resolve to a value say so; text is the default the codemode description states.
    assert_eq!(on.descriptions.keys().collect::<Vec<_>>(), ["stats"]);
    assert_eq!(on.descriptions["stats"], "Stats.\n\nCodemode: `tools.stats(args)` resolves to `{ n? }`.");
    assert!(on.hidden_declarations.is_empty());

    let options = CodemodeToolOptions { mode: CodemodeMode::Only, ..CodemodeToolOptions::default() };
    let only = prepare_codemode_loadout(&loadout, &options, None);
    assert!(only.descriptions.is_empty());
    assert_eq!(only.hidden_declarations, ["read", "echo", "stats"]);
    // Once a section was written, only the direct tools it listed are hidden.
    let listed = HashSet::from(["read".to_string()]);
    assert_eq!(prepare_codemode_loadout(&loadout, &options, Some(&listed)).hidden_declarations, ["read"]);
}

#[test]
fn only_hides_direct_tools_that_are_registered_but_not_active() {
    // A direct tool deactivated mid-run must stay hidden, or the first request regains its declaration.
    let mut loadout = loadout();
    let probe = CodemodeToolInfo::new("probe", "Probe.", json!({ "type": "object" }));
    loadout.registered.push(InfoTool::shared(probe, ToolExposure::Direct));
    let options = CodemodeToolOptions { mode: CodemodeMode::Only, ..CodemodeToolOptions::default() };
    let only = prepare_codemode_loadout(&loadout, &options, None);
    assert_eq!(only.hidden_declarations, ["read", "echo", "probe"]);
    assert!(prepare_codemode_loadout(&loadout, &CodemodeToolOptions::default(), None).hidden_declarations.is_empty());
}

#[test]
fn the_description_is_fixed_and_points_to_api_and_the_reference() {
    let host = Arc::new(FakeHost::default().tool(read_tool(), |_| text_outcome("hello")));
    let tool =
        CodemodeTool::new(host, CodemodeToolOptions { docs_path: "/docs/codemode.md".into(), ..Default::default() });
    let description = pi_agent::AgentTool::description(&tool);
    assert!(description.starts_with(pi_codemode::CODEMODE_DESCRIPTION));
    assert!(description.ends_with("\nWhen a script does not work as described: /docs/codemode.md."));
    assert!(description.contains("`return await api(...)` shows APIs"));
    assert!(description.contains("without Node or browser APIs"));
    assert!(!description.contains("### `read`"));
    assert_eq!(
        pi_codemode::describe_scripts(true, "/d.md"),
        format!(
            "{}\n`models`: classifiers and image generation, described in the same file. When a script does not work as described: /d.md.",
            pi_codemode::CODEMODE_DESCRIPTION
        )
    );
}

#[test]
fn the_tool_writes_the_section_and_remembers_the_direct_tools_it_listed() {
    let host = Arc::new(FakeHost::default().tool(read_tool(), |_| text_outcome("hello")));
    let options = CodemodeToolOptions { mode: CodemodeMode::Only, ..CodemodeToolOptions::default() };
    let tool = CodemodeTool::new(host, options.clone());
    let mut search = CodemodeToolInfo::new("mcp__docs__search", "Search docs.", json!({}));
    search.namespace = Some(ToolNamespace { description: Some("Docs".into()), ..ToolNamespace::new("mcp__docs") });
    let tools = vec![
        (read_tool(), ToolExposure::Direct),
        (echo_tool(), ToolExposure::Direct),
        (search, ToolExposure::Deferred),
    ];
    let active = HashSet::from(["read".to_string(), "codemode".to_string()]);
    let section = tool.section(&tools, &[], &active, &options).unwrap();
    assert!(section.contains("### `read`") && !section.contains("### `echo`"));
    assert!(section.ends_with("- mcp__docs: Docs"));
    assert_eq!(tool.loadout_changes(&loadout(), &options).hidden_declarations, ["read"]);

    // A prompt that starts while codemode is inactive gets no section, and still sets the tools mode `only` hides
    // once codemode is active.
    let active = HashSet::from(["echo".to_string()]);
    assert_eq!(tool.section(&tools, &[], &active, &options), None);
    assert_eq!(tool.loadout_changes(&loadout(), &options).hidden_declarations, ["echo"]);
}

#[test]
fn direct_calls_of_script_only_tools_say_to_call_them_from_codemode() {
    let declared = ["read".to_string()];
    let callable = ["read".to_string(), "mcp__dev-radius__search".to_string()];
    assert_eq!(
        pi_codemode::direct_call_error("mcp__dev-radius__search", &declared, &callable).as_deref(),
        Some(
            "Tool mcp__dev-radius__search is not available as a direct tool call: call it from a codemode script, as `await tools.mcp__dev_radius__search(args)`"
        )
    );
    assert_eq!(pi_codemode::direct_call_error("read", &declared, &callable), None);
    assert_eq!(pi_codemode::direct_call_error("nope", &declared, &callable), None);
}

#[test]
fn describes_what_script_calls_resolve_to() {
    let mut stats = CodemodeToolInfo::new("stats", "Stats.", json!({}));
    stats.output_schema = Some(json!({
        "type": "object",
        "properties": { "output": { "type": "string" }, "exit_code": { "type": "number" }, "full_output_path": { "type": "string" } },
        "required": ["output", "exit_code"],
    }));
    assert!(
        describe_script_call(&stats)
            .unwrap()
            .ends_with("`tools.stats(args)` resolves to `{ output, exit_code, full_output_path? }`.")
    );
    // The fields of object-typed fields are named one level deep, as for MCP results.
    stats.output_schema = Some(json!({
        "type": "object",
        "properties": {
            "content": { "type": "array", "items": { "type": "object" } },
            "structuredContent": {
                "type": "object",
                "properties": { "hits": { "type": "array" }, "page": { "type": "object", "properties": { "n": {} } } },
                "required": ["hits"],
            },
            "isError": { "type": "boolean" },
        },
        "required": ["content"],
    }));
    assert!(
        describe_script_call(&stats)
            .unwrap()
            .ends_with("resolves to `{ content, structuredContent?: { hits, page? }, isError? }`.")
    );
    stats.output_schema = Some(json!({
        "type": "object",
        "properties": { "content": { "type": "array" }, "structuredContent": { "type": "object" } },
        "required": ["content"],
    }));
    assert!(describe_script_call(&stats).unwrap().ends_with("resolves to `{ content, structuredContent? }`."));
    stats.output_schema = Some(json!({ "type": "array", "items": { "type": "string" } }));
    assert!(describe_script_call(&stats).unwrap().ends_with("resolves to `Array<string>`."));
    // A tool that resolves to its text says nothing.
    assert_eq!(describe_script_call(&CodemodeToolInfo::new("edit", "Edit.", json!({}))), None);
}

// Upstream #11501: union and multi-line output types are summarized instead of inlined.
#[test]
fn summarizes_union_and_multi_line_output_types() {
    let output_tool = |name: &str, output_schema: Value| CodemodeToolInfo {
        output_schema: Some(output_schema),
        ..CodemodeToolInfo::new(name, format!("{name} tool"), json!({ "type": "object", "properties": {} }))
    };
    let process = output_tool(
        "process",
        json!({ "anyOf": [
            {
                "type": "object",
                "properties": {
                    "action": { "const": "start", "type": "string" },
                    "process": {
                        "type": "object",
                        "properties": { "id": { "type": "string", "description": "Process id" }, "pid": { "type": "integer" } },
                        "required": ["id", "pid"],
                    },
                },
                "required": ["action", "process"],
            },
            {
                "type": "object",
                "properties": {
                    "action": { "const": "list", "type": "string" },
                    "processes": { "type": "array", "items": { "type": "object", "properties": { "id": { "type": "string" } }, "required": ["id"] } },
                    "truncated": { "type": "boolean" },
                },
                "required": ["action", "processes"],
            },
        ] }),
    );
    let entries = output_tool(
        "entries",
        json!({
            "type": "array",
            "items": {
                "type": "object",
                "properties": { "id": { "type": "string" }, "size": { "type": "integer" } },
                "required": ["id", "size"],
            },
        }),
    );
    let count = output_tool("count", json!({ "type": "number" }));
    assert_eq!(
        describe_script_call(&process).unwrap(),
        "process tool\n\nCodemode: `tools.process(args)` resolves to `{ action: \"start\", process } | { action: \"list\", processes, truncated? }`."
    );
    assert_eq!(
        describe_script_call(&entries).unwrap(),
        "entries tool\n\nCodemode: `tools.entries(args)` resolves to a value; `await api(\"entries\")` shows its type."
    );
    assert_eq!(
        describe_script_call(&count).unwrap(),
        "count tool\n\nCodemode: `tools.count(args)` resolves to `number`."
    );
}

#[tokio::test]
async fn shows_guidelines_of_unlisted_tools_through_describe_tool() {
    let host = Arc::new(FakeHost::default().tool(read_tool(), |_| text_outcome("hello")));
    let options = CodemodeToolOptions { inline_budget: 0, ..CodemodeToolOptions::default() };
    let output = run_with(&host, "text(await describeTool(\"read\"))", &options).await;
    let text = result_text(&output);
    assert!(text.contains("- Use read to examine files instead of cat or sed."));
    assert!(text.contains("declare const tools: { read(args: { path: string; }): Promise<string>; };"));
}

fn mcp_host() -> FakeHost {
    let radius = ToolNamespace {
        aliases: vec!["dev-radius".into()],
        description: Some("Radius server".into()),
        instructions: Some("Use search first.".into()),
        ..ToolNamespace::new("mcp__dev-radius")
    };
    let mut search = CodemodeToolInfo::new("mcp__dev-radius__search", "Search the radius issues.", json!({}));
    search.namespace = Some(radius.clone());
    let mut fetch = CodemodeToolInfo::new("mcp__dev-radius__fetch", "Fetch one radius document.", json!({}));
    fetch.namespace = Some(radius);
    FakeHost::default()
        .tool(search, |args| text_outcome(&format!("found {}", args["q"].as_str().unwrap_or_default())))
        .tool(fetch, |_| text_outcome("doc"))
        .tool(CodemodeToolInfo::new("list_issues", "List issues in the tracker.", json!({})), |_| text_outcome("[]"))
}

#[tokio::test]
async fn finds_tools_with_search_tools_and_describe_namespace() {
    let host = Arc::new(mcp_host());
    let code = r#"
        const found = await searchTools("issues");
        const scoped = await searchTools("issues", { namespace: "dev-radius", limit: 5 });
        const errors = [];
        for (const run of [() => searchTools(1), () => searchTools("x", { limit: 0 }), () => searchTools("x", { namespace: 3 })]) {
            try { await run(); } catch (error) { errors.push(error.message); }
        }
        return {
            found: found.map((tool) => tool.name),
            scoped: scoped.map((tool) => tool.name),
            sample: found[0].description.includes("codemode tool declaration:"),
            namespace: await describeNamespace("dev_radius"),
            missing: (await describeNamespace("nope")) === undefined,
            unknownTool: (await describeTool("nope")) === undefined,
            byId: (await describeTool("mcp__dev_radius__fetch")).startsWith("Fetch one radius document."),
            called: await tools.mcp__dev_radius__search({ q: "x" }),
            errors,
        };
    "#;
    let value: Value = serde_json::from_str(&result_text(&run_script(&host, code).await)).unwrap();
    assert_eq!(value["found"], json!(["list_issues", "mcp__dev_radius__search"]));
    assert_eq!(value["scoped"], json!(["mcp__dev_radius__search"]));
    assert_eq!(value["sample"], json!(true));
    assert_eq!(
        value["namespace"],
        json!({
            "name": "mcp__dev-radius",
            "description": "Radius server",
            "instructions": "Use search first.",
            "tools": ["mcp__dev_radius__search", "mcp__dev_radius__fetch"],
        })
    );
    assert_eq!(
        (value["missing"].clone(), value["unknownTool"].clone(), value["byId"].clone()),
        (json!(true), json!(true), json!(true))
    );
    assert_eq!(value["called"], json!("found x"));
    assert_eq!(
        value["errors"],
        json!([
            "searchTools() expects a query string",
            "searchTools() limit must be a positive integer",
            "searchTools() namespace must be a string",
        ])
    );
}

#[tokio::test]
async fn scripts_look_up_apis_with_api() {
    let host = Arc::new(mcp_host());
    let code = r#"
        return [
            await api("dev-radius"),
            await api("mcp__dev_radius__search"),
            await api({ query: "issues tracker" }),
            await api("Dev_Radius.fetch"),
        ];
    "#;
    let value: Value = serde_json::from_str(&result_text(&run_script(&host, code).await)).unwrap();
    let namespace = value[0].as_str().unwrap();
    assert!(
        namespace.starts_with("// mcp__dev-radius\n// Use search first.\n// Search the radius issues.\n"),
        "{namespace}"
    );
    assert!(namespace.contains("tools.mcp__dev_radius__search(args: unknown): Promise<string>;"));
    assert!(namespace.contains("tools.mcp__dev_radius__fetch(args: unknown): Promise<string>;"));
    assert!(value[1].as_str().unwrap().contains("// Search the radius issues.\ntools.mcp__dev_radius__search("));
    let search = value[2].as_str().unwrap();
    assert!(
        search
            .starts_with("// best matches for \"issues tracker\"\n// List issues in the tracker.\ntools.list_issues("),
        "{search}"
    );
    assert!(value[3].as_str().unwrap().contains("tools.mcp__dev_radius__fetch("));
}
