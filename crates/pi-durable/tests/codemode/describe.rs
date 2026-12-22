//! Port of upstream `test/codemode-describe.test.ts`: the code mode tool's description and the `codemode` section.

use pi_codemode::CODEMODE_SOURCE_GRAMMAR;
use pi_durable::codemode::{codemode_description, codemode_section, create_codemode_extension};

use super::*;

fn described(name: &str, description: &str) -> Arc<ToolRegistration> {
    let parameters = json!({
        "type": "object",
        "properties": { "path": { "type": "string", "description": "File path" } },
        "required": ["path"],
    });
    let tool = define_tool(name, description, parameters, |_, _, _| async {
        Ok(ToolExecutionResult { output: Some(Vec::new()), ..ToolExecutionResult::default() })
    });
    Arc::new(tool)
}

fn github() -> CodemodeNamespace {
    CodemodeNamespace::new("mcp__github", "mcp__github__")
        .with_description("GitHub MCP server")
        .with_instructions("Pass repositories as owner/name.")
}

fn with_output(tool: Arc<ToolRegistration>, schema: Value) -> Arc<ToolRegistration> {
    let mut tool = (*tool).clone();
    tool.structured_output_schema = Some(schema);
    Arc::new(tool)
}

fn bash() -> Arc<ToolRegistration> {
    let schema = json!({
        "type": "object",
        "properties": { "output": { "type": "string" }, "exitCode": { "type": "number" } },
        "required": ["output", "exitCode"],
    });
    with_output(described("bash", "Run a command."), schema)
}

#[test]
fn keeps_the_tool_description_the_same_for_every_conversation() {
    let text = codemode_description(false);
    assert!(text.contains("`await tools.<name>(args)`"));
    assert!(text.contains("`return await api(...)`"));
    assert!(!text.contains("searchTools"));
    assert!(!text.contains("`models`"));
    assert!(codemode_description(true).contains("`models`"));
    assert!(codemode_description(true).starts_with(pi_codemode::CODEMODE_DESCRIPTION));
}

#[test]
fn lists_each_namespace_in_one_line_then_the_names_of_the_other_tools() {
    let tools = [described("read", "Read a file."), described("mcp__github__list_issues", "List issues.")];
    assert_eq!(
        codemode_section(&tools, &[github()], &[], 0, &[]).unwrap(),
        "Tools scripts can call: read\nNamespaces of tools scripts can call; a namespace is not a tool, api(\"<namespace>\") shows its tools:\n- mcp__github: GitHub MCP server"
    );
}

#[test]
fn with_a_budget_lists_ungrouped_tools_first_then_each_namespace_line_then_its_declarations() {
    let tools = [described("read", "Read a file."), described("mcp__github__list_issues", "List issues.")];
    let section = codemode_section(&tools, &[github()], &[], 3000, &[]).unwrap();
    assert!(section.contains("### `read`\nRead a file."), "{section}");
    assert!(section.contains("read(args: {"), "{section}");
    assert!(section.contains("- mcp__github: GitHub MCP server"), "{section}");
    // Instructions only through api() and describeNamespace().
    assert!(!section.contains("owner/name"));
    assert!(!section.contains("Tools scripts can call:"));
    let at = |text: &str| section.find(text).unwrap();
    assert!(at("### `read`") < at("- mcp__github"));
    assert!(at("- mcp__github") < at("### `mcp__github__list_issues`"));
    assert!(section.contains("Promise<string>"), "{section}");
}

#[test]
fn starts_with_what_offered_tools_resolve_to_in_scripts() {
    let read = described("read", "Read a file.");
    assert_eq!(
        codemode_section(&[], &[], &[], 0, &[read.clone(), bash()]).as_deref(),
        Some(
            "In scripts, the tools you are offered resolve to text, except: `tools.bash()` to `{ output, exitCode }`."
        )
    );
    assert_eq!(codemode_section(&[], &[], &[], 0, &[read]), None);
}

#[test]
fn lists_a_namespace_without_tools_and_keeps_the_section_when_its_tools_appear() {
    let read = described("read", "Read a file.");
    let before = codemode_section(std::slice::from_ref(&read), &[github()], &[], 0, &[]).unwrap();
    assert!(before.contains("- mcp__github: GitHub MCP server"));
    // The server connected: its tools are deferred, so the caller leaves them out.
    assert_eq!(codemode_section(&[read], &[github()], &[], 0, &[]).unwrap(), before);
    assert_eq!(codemode_section(&[], &[], &[], 3000, &[]), None);
}

#[test]
fn lists_what_fits_the_budget_every_namespace_before_any_is_complete() {
    let github_tools: Vec<_> =
        (0..30).map(|index| described(&format!("mcp__github__tool{index}"), &"x".repeat(200))).collect();
    let mut tools = vec![described("read", "Read a file.")];
    tools.extend(github_tools.iter().cloned());
    let section = codemode_section(&tools, &[github()], &[], 400, &[]).unwrap();
    assert!(section.contains("### `read`"), "{section}");
    assert!(section.contains("- mcp__github: GitHub MCP server"), "{section}");
    assert!(!section.contains("tool29"), "{section}");
    assert!(!section.contains("not listed)"), "{section}");
}

#[test]
fn lists_a_pending_namespace_an_extension_declares_as_connecting_until_its_tools_are_there() {
    let docs = ToolNamespace { pending: true, ..ToolNamespace::new("docs", "Docs") };
    let extensions = [Arc::new(Extension::new("docs").namespace(docs))];
    let read = described("read", "Read a file.");
    let head = "Tools scripts can call: read\nNamespaces of tools scripts can call; a namespace is not a tool, api(\"<namespace>\") shows its tools:";
    assert_eq!(
        codemode_section(std::slice::from_ref(&read), &[], &extensions, 0, &[]).unwrap(),
        format!("{head}\n- docs (connecting: its tools are not listed yet; a call to one by name waits for it): Docs")
    );
    // Its tools are named `<namespace>__<tool>`, so they are listed under it.
    let tools = [read, described("docs__search", "Search the docs.")];
    assert_eq!(codemode_section(&tools, &[], &extensions, 0, &[]).unwrap(), format!("{head}\n- docs: Docs"));
}

#[test]
fn uses_the_longest_matching_namespace_prefix() {
    let namespaces = [CodemodeNamespace::new("git", "mcp__git"), github()];
    let section = codemode_section(&[described("mcp__github__x", "x")], &namespaces, &[], 3000, &[]).unwrap();
    assert!(section.contains("- mcp__github: GitHub MCP server\n\n### `mcp__github__x`"), "{section}");
}

#[tokio::test]
async fn renders_the_section_from_the_conversation_s_callable_tools_into_the_system_prompt() {
    let setup = chat_setup(Default::default());
    let mut options = CodemodeToolOptions::new(new_sandbox());
    options.namespaces = vec![github()];
    setup.registry.install(create_codemode_extension(options)).unwrap();
    let issues = (*described("mcp__github__list_issues", "List issues.")).clone().with_callers(vec![ToolCaller::Tools]);
    let get_issue = (*described("mcp__github__get_issue", "Get an issue.")).clone().with_deferred();
    let grep = (*described("grep", "Search files.")).clone().with_callers(vec![ToolCaller::Tools]);
    let tools = Extension::new("tools")
        .tool(described("read", "Read a file."))
        .tool(bash())
        .tool(grep)
        .tool(issues)
        .tool(get_issue);
    setup.registry.install(tools).unwrap();
    setup.faux.set_responses([answer("hi")]);
    let (harness, root) = open_chat(Arc::new(MemoryStorage::new()), &setup).await;
    let id = submit(&root, "go").await;
    wait(&harness, id).await;
    let entries = all_entries(&root).await;
    let system = entries.iter().find(|entry| entry.kind == "pi.system").unwrap();
    let Some(Message::System(message)) = system.model.as_ref().and_then(|model| model.first()) else { panic!() };
    let sections = message.sections.clone().unwrap();
    let codemode = sections["codemode"].as_str().unwrap();
    // The model is offered `read` and `bash` already, but not what `bash` resolves to in scripts; deferred tools are
    // found with api(); `list_issues` is in its namespace; the code mode tool itself is not callable from scripts.
    assert_eq!(
        codemode,
        "<codemode>\nIn scripts, the tools you are offered resolve to text, except: `tools.bash()` to `{ output, exitCode }`.\nTools scripts can call: grep\nNamespaces of tools scripts can call; a namespace is not a tool, api(\"<namespace>\") shows its tools:\n- mcp__github: GitHub MCP server\n</codemode>"
    );
    // The tool declaration carries the script grammar; pi-ai applies it only for models that support it.
    let tools = message.tools_added.clone().unwrap();
    let codemode = tools.iter().find(|tool| tool.name == "codemode").unwrap();
    let grammar = json!({ "type": "grammar", "variants": { "openai_lark": CODEMODE_SOURCE_GRAMMAR } });
    assert_eq!(codemode.constrained_sampling, Some(grammar));
    harness.close(&ctx()).await.unwrap();
}
