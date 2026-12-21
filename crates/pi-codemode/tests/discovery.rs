//! Ported from upstream `codemode/test/discovery.test.ts`: `api()` and the other discovery globals, the `codemode`
//! section, and the offered tools line.

use std::collections::HashSet;

use pi_codemode::{
    DiscoveryCatalog, DiscoveryNamespace, DiscoveryTool, codemode_section, discover, named_namespaces,
    offered_tools_line,
};
use serde_json::{Value, json};

fn namespace(
    name: &str,
    description: Option<&str>,
    instructions: Option<&str>,
    aliases: &[&str],
) -> DiscoveryNamespace {
    DiscoveryNamespace {
        name: name.into(),
        description: description.map(Into::into),
        instructions: instructions.map(Into::into),
        aliases: aliases.iter().map(|alias| alias.to_string()).collect(),
        pending: false,
    }
}

fn tool(
    name: &str,
    namespace: Option<&str>,
    description: &str,
    input: Option<Value>,
    output: Option<Value>,
) -> DiscoveryTool {
    DiscoveryTool {
        name: name.into(),
        description: Some(description.into()),
        input_schema: input,
        output_schema: output,
        namespace: namespace.map(Into::into),
    }
}

fn result(structured: Value) -> Value {
    let content = json!({
        "title": "McpContent",
        "type": "object",
        "properties": { "type": { "enum": ["text", "image"] }, "text": { "type": "string" } },
        "required": ["type"],
    });
    json!({
        "type": "object",
        "properties": { "content": { "type": "array", "items": content }, "structuredContent": structured },
        "required": ["content"],
    })
}

fn catalog() -> DiscoveryCatalog {
    DiscoveryCatalog {
        namespaces: vec![
            namespace("mcp__github", Some("GitHub"), Some("Repositories are owner/name."), &[]),
            namespace("billing", Some("Invoices"), None, &["money"]),
        ],
        tools: vec![
            tool(
                "mcp__github__get_release",
                Some("mcp__github"),
                "Get the latest release of a repository. Drafts are left out.",
                Some(json!({
                    "type": "object",
                    "properties": { "repo": { "type": "string", "description": "Repository, e.g. octo/cat." } },
                    "required": ["repo"],
                })),
                Some(result(json!({
                    "type": "object",
                    "properties": {
                        "tag": { "type": "string" },
                        "author": { "type": "object", "properties": { "login": { "type": "string" } } },
                    },
                }))),
            ),
            tool(
                "mcp__github__list_issues",
                Some("mcp__github"),
                "List issues of a repository.",
                Some(json!({
                    "type": "object",
                    "properties": { "repo": { "type": "string" }, "state": { "enum": ["open", "closed"] } },
                })),
                Some(result(json!({}))),
            ),
            tool(
                "list_invoices",
                Some("billing"),
                "List invoices of an account.\nPages hold 10; pass next_cursor for the next page.",
                Some(json!({
                    "type": "object",
                    "properties": { "account": { "type": "string", "description": "Account slug" } },
                    "required": ["account"],
                })),
                Some(
                    json!({ "type": "object", "properties": { "amount": { "type": "integer", "description": "Cents" } } }),
                ),
            ),
            tool(
                "read",
                None,
                "Read a file.",
                Some(json!({ "type": "object", "properties": { "path": { "type": "string" } } })),
                None,
            ),
        ],
    }
}

fn answer(catalog: &DiscoveryCatalog, args: Vec<Value>) -> String {
    match discover(catalog, "api", &args) {
        Ok(Some(Value::String(text))) => text,
        other => panic!("api() answered {other:?}"),
    }
}

fn api(args: Vec<Value>) -> String {
    answer(&catalog(), args)
}

#[test]
fn shows_a_small_namespace_whole_under_its_header_in_any_spelling() {
    let text = api(vec![json!("GitHub")]);
    assert_eq!(text, api(vec![json!("mcp__github")]));
    assert!(text.contains("// mcp__github\n// Repositories are owner/name."), "{text}");
    assert!(text.contains("// Get the latest release of a repository. Drafts are left out."));
    assert!(text.contains(
        "tools.mcp__github__get_release(args: { repo: string /* Repository, e.g. octo/cat */ }): Promise<{ content: McpContent[]; structuredContent?: { tag?: string; author?: { login?: string } } }>;"
    ), "{text}");
    // A titled type is declared once per answer.
    assert_eq!(text.matches("type McpContent = ").count(), 1);
    assert!(text.starts_with("type McpContent = { type: \"text\" | \"image\"; text?: string };\n\n"), "{text}");
    assert!(api(vec![json!("money")]).contains("tools.list_invoices("));
}

#[test]
fn shows_a_large_namespace_as_an_index_of_its_tool_names() {
    let many = DiscoveryCatalog {
        namespaces: vec![DiscoveryNamespace::new("big")],
        tools: (0..300)
            .map(|index| {
                tool(
                    &format!("big__tool_{index}"),
                    Some("big"),
                    &format!("Tool number {index} does a thing with a long description of what exactly it does."),
                    Some(json!({ "type": "object", "properties": { "id": { "type": "string" } } })),
                    None,
                )
            })
            .collect(),
    };
    let text = answer(&many, vec![json!("big")]);
    assert!(
        text.starts_with("// big\n// 300 tools, called as tools.big__<name>(args). Signatures, several names at once: api(\"tool_0\", \"tool_1\"); search: api({ query: \"what you want to do\", namespace: \"big\" }).\ntool_0, tool_1, "),
        "{text}"
    );
    // An object that is neither a search nor a namespace says what api() takes.
    assert_eq!(
        answer(&many, vec![json!({ "tool": "tool_7" })]),
        "// api() takes tool and namespace names, { query, namespace?, limit? } and { namespace }"
    );
    assert!(answer(&many, vec![json!("tool_7")]).contains("tools.big__tool_7("));
}

#[test]
fn shows_tools_by_name_with_their_whole_description_and_field_notes() {
    let text = api(vec![json!("billing.list_invoices")]);
    assert_eq!(text, api(vec![json!("list_invoices")]));
    assert!(text.contains("// List invoices of an account.\n// Pages hold 10; pass next_cursor for the next page."));
    assert!(text.contains("Promise<{ amount?: number /* Cents */ }>"));
}

#[test]
fn never_shows_a_titled_type_with_less_detail_than_a_use_asks_for() {
    let note = format!("The item's name, {}end.", "long ".repeat(40));
    let item = json!({ "title": "Item", "type": "object", "properties": { "name": { "type": "string", "description": note } } });
    let shop = DiscoveryCatalog {
        namespaces: Vec::new(),
        tools: vec![tool(
            "shop_create",
            None,
            "Create an item.",
            Some(json!({ "type": "object", "properties": { "item": item } })),
            None,
        )],
    };
    // The search hit shows short notes; the tool asked for by name in the same answer shows them whole.
    let text = answer(&shop, vec![json!({ "query": "create item" }), json!("shop_create")]);
    assert!(text.contains(&format!("{} */", &note[..note.len() - 1])), "{text}");
}

#[test]
fn finds_a_tool_by_its_name_within_its_namespace_and_every_tool_a_spelling_fits() {
    let note_tool = |name: &str| tool(name, Some("notes"), &format!("{name}."), None, None);
    let notes = DiscoveryCatalog {
        namespaces: vec![DiscoveryNamespace::new("notes")],
        tools: vec![note_tool("notes__list"), note_tool("notes__read")],
    };
    for name in ["notes.list", "Notes/list", "notes__list", "list"] {
        assert_eq!(
            answer(&notes, vec![json!(name)]),
            "// notes\n// notes__list.\ntools.notes__list(args: unknown): Promise<unknown>;",
            "{name}"
        );
    }
    // The tool a spelling names by its full name wins: `tools.notes.list()` calls `notes__list`, not `list`.
    let mut with_list = notes.clone();
    with_list.tools.push(note_tool("list"));
    let text = answer(&with_list, vec![json!("notes.list")]);
    assert!(text.contains("tools.notes__list(") && !text.contains("tools.list("));
    // A bare name that fits tools of several namespaces shows them all.
    let mut shelves = notes.clone();
    shelves.namespaces.push(DiscoveryNamespace::new("books"));
    shelves.tools.push(tool("books__list", Some("books"), "books__list.", None, None));
    let both = answer(&shelves, vec![json!("list")]);
    assert!(both.contains("tools.notes__list(") && both.contains("tools.books__list("));
    // `_` is no separator: `notes.list` does not name `notes_list`.
    let single = DiscoveryCatalog { tools: vec![note_tool("notes_list")], ..notes };
    assert!(answer(&single, vec![json!("notes.list")]).contains("// no namespace or tool named \"notes.list\""));
}

#[test]
fn searches_showing_the_first_hits_as_signatures_and_the_rest_one_line_each() {
    let text = api(vec![json!({ "query": "repository issues release invoices file" })]);
    assert!(text.contains("// best matches for \"repository issues release invoices file\""));
    assert!(text.contains("// full signatures: api(\"<name>\")"));
    assert!(text.lines().any(|line| line.contains("(") && line.contains(") — ") && !line.starts_with("//")), "{text}");
    assert!(
        api(vec![json!("latest release")])
            .contains("// no namespace or tool named \"latest release\"; searching instead")
    );
    assert_eq!(api(vec![json!({ "namespace": "billing" })]), api(vec![json!("billing")]));
    // A search within a namespace small enough to show whole shows it whole.
    assert_eq!(api(vec![json!({ "query": "invoices", "namespace": "billing" })]), api(vec![json!("billing")]));
    assert_eq!(api(vec![json!({ "query": "x", "namespace": "nope" })]), "// no namespace named \"nope\"");
    // Array arguments spread one level.
    assert_eq!(api(vec![json!(["billing", "read"])]), api(vec![json!("billing"), json!("read")]));
}

#[test]
fn shows_a_search_hits_short_description_whole_and_outlines_its_output() {
    assert!(
        api(vec![json!({ "query": "invoices account", "limit": 1 })])
            .contains("// List invoices of an account.\n// Pages hold 10; pass next_cursor for the next page.")
    );
    let text = api(vec![json!({ "query": "latest release", "limit": 1 })]);
    assert!(text.contains("structuredContent?: { tag?: string; author?: {…} }"), "{text}");
}

#[test]
fn leaves_the_namespaces_own_text_out_when_searching_within_it() {
    // Every github tool shares the word "repositories" of the instructions; within the namespace it decides nothing.
    let found = discover(&catalog(), "searchTools", &[json!("drafts"), json!({ "namespace": "github" })]).unwrap();
    let names: Vec<&str> =
        found.as_ref().unwrap().as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["mcp__github__get_release"]);
    let none = discover(&catalog(), "searchTools", &[json!("owner name"), json!({ "namespace": "github" })]).unwrap();
    assert_eq!(none, Some(json!([])));
}

#[test]
fn keeps_answering_search_tools_describe_tool_and_describe_namespace() {
    let catalog = catalog();
    let described = discover(&catalog, "describeTool", &[json!("read")]).unwrap().unwrap();
    assert!(described.as_str().unwrap().contains("codemode tool declaration:"));
    assert_eq!(discover(&catalog, "describeTool", &[json!("nope")]), Ok(None));
    assert_eq!(
        discover(&catalog, "describeNamespace", &[json!("money")]),
        Ok(Some(json!({ "name": "billing", "description": "Invoices", "tools": ["list_invoices"] })))
    );
    assert_eq!(discover(&catalog, "searchTools", &[json!(1)]), Err("searchTools() expects a query string".into()));
    assert_eq!(discover(&catalog, "describeTool", &[]), Err("describeTool() expects a tool name".into()));
}

fn section_tool(name: &str, description: &str, namespace: Option<&str>) -> DiscoveryTool {
    tool(
        name,
        namespace,
        description,
        Some(json!({ "type": "object", "properties": {} })),
        Some(json!({ "type": "string" })),
    )
}

fn section_catalog() -> DiscoveryCatalog {
    let mut tools = vec![section_tool("read_notes", "Read notes.", None)];
    for suffix in ["a", "b", "c"] {
        tools.push(section_tool(&format!("mcp__github__{suffix}"), &format!("GitHub {suffix}."), Some("mcp__github")));
    }
    tools.push(section_tool("mcp__docs__search", "Search docs.", Some("mcp__docs")));
    tools.push(section_tool("mcp__docs__long", &"Long ".repeat(200), Some("mcp__docs")));
    DiscoveryCatalog {
        tools,
        namespaces: vec![
            namespace("mcp__github", Some("GitHub server"), Some("Long usage guide."), &[]),
            DiscoveryNamespace::new("mcp__docs"),
        ],
    }
}

fn section(catalog: &DiscoveryCatalog, budget: usize) -> String {
    codemode_section(catalog, budget, &HashSet::new()).unwrap_or_default()
}

#[test]
fn lists_tool_names_and_namespaces_without_instructions_with_a_zero_budget() {
    assert_eq!(
        section(&section_catalog(), 0),
        "Tools scripts can call: read_notes\nNamespaces of tools scripts can call; a namespace is not a tool, api(\"<namespace>\") shows its tools:\n- mcp__docs\n- mcp__github: GitHub server"
    );
}

#[test]
fn fills_the_budget_round_robin_cheapest_first() {
    let text = section(&section_catalog(), 170);
    assert!(text.contains("### `read_notes`"));
    assert!(!text.contains("Tools scripts can call:"));
    assert!(text.contains("- mcp__docs\n\n### `mcp__docs__search`"), "{text}");
    assert!(!text.contains("### `mcp__docs__long`"));
    assert!(text.contains("- mcp__github: GitHub server\n\n### `mcp__github"));
    assert_eq!(section(&section_catalog(), 170), text);
}

#[test]
fn shortens_namespace_descriptions_to_fit_keeping_every_name() {
    let many = DiscoveryCatalog {
        tools: Vec::new(),
        namespaces: (0..100).map(|index| namespace(&format!("ns{index}"), Some(&"x".repeat(400)), None, &[])).collect(),
    };
    let text = section(&many, 0);
    let lines: Vec<&str> = text.split('\n').skip(1).collect();
    assert_eq!(lines.len(), 100);
    assert!(lines.join("\n").chars().count() <= 4096);
    let last = lines[99];
    assert!(last.starts_with("- ns99: x") && last.ends_with("x…"), "{last}");
}

#[test]
fn marks_a_pending_namespace_without_tools_as_connecting() {
    let note = "connecting: its tools are not listed yet; a call to one by name waits for it";
    let pending = DiscoveryCatalog {
        tools: vec![section_tool("mcp__docs__search", "Search.", Some("mcp__docs"))],
        namespaces: vec![
            DiscoveryNamespace { pending: true, ..namespace("mcp__blender", Some("Blender"), None, &[]) },
            // Pending with a tool already there: not marked.
            DiscoveryNamespace { pending: true, ..DiscoveryNamespace::new("mcp__docs") },
        ],
    };
    let text = section(&pending, 0);
    assert!(text.contains(&format!("- mcp__blender ({note}): Blender")), "{text}");
    assert!(text.lines().any(|line| line == "- mcp__docs"));
    assert_eq!(answer(&pending, vec![json!("mcp__blender")]), format!("// mcp__blender ({note})"));
    assert!(answer(&pending, vec![json!({ "query": "search" })]).contains(
        "// not searched, still connecting: mcp__blender; look again in a later script, or call a tool by name"
    ));
}

#[test]
fn names_the_namespaces_a_lookup_reads_not_those_a_search_across_namespaces_would() {
    let catalog = section_catalog();
    let named = |global: &str, args: Vec<Value>| -> Vec<String> {
        named_namespaces(&catalog, global, &args).into_iter().map(|namespace| namespace.name.clone()).collect()
    };
    assert_eq!(named("api", vec![json!("docs"), json!("mcp__docs__search"), json!({ "query": "q" })]), ["mcp__docs"]);
    assert_eq!(named("api", vec![json!({ "query": "q", "namespace": "github" })]), ["mcp__github"]);
    assert_eq!(named("api", vec![json!("Docs.Search")]), ["mcp__docs"]);
    assert!(named("api", vec![json!("search the docs")]).is_empty());
    assert!(named("searchTools", vec![json!("q")]).is_empty());
    assert_eq!(named("searchTools", vec![json!("q"), json!({ "namespace": "docs" })]), ["mcp__docs"]);
    assert_eq!(named("describeTool", vec![json!("mcp__docs__search")]), ["mcp__docs"]);
    assert_eq!(named("describeNamespace", vec![json!("GitHub")]), ["mcp__github"]);
}

#[test]
fn shows_inline_tools_whatever_the_budget_and_nothing_for_an_empty_catalog() {
    let inline = HashSet::from(["mcp__docs__long".to_string()]);
    let text = codemode_section(&section_catalog(), 0, &inline).unwrap();
    assert!(text.contains("- mcp__docs\n\n### `mcp__docs__long`"));
    assert!(!text.contains("### `mcp__docs__search`"));
    assert_eq!(codemode_section(&DiscoveryCatalog::default(), 1000, &HashSet::new()), None);
}

#[test]
fn names_the_script_call_and_result_of_offered_tools_that_do_not_resolve_to_text() {
    let mcp_result = json!({
        "type": "object",
        "properties": { "content": { "type": "array" }, "structuredContent": {}, "isError": { "type": "boolean" } },
        "required": ["content"],
    });
    let bash = json!({
        "type": "object",
        "properties": { "output": { "type": "string" }, "exitCode": { "type": "number" } },
        "required": ["output", "exitCode"],
    });
    let text = json!({ "type": "string" });
    let line = offered_tools_line([
        ("read", Some(&text)),
        ("bash", Some(&bash)),
        ("mcp__billing__list_invoices", Some(&mcp_result)),
        ("mcp__dev-radius__search", Some(&mcp_result)),
    ]);
    assert_eq!(
        line.as_deref(),
        Some(
            "In scripts, the tools you are offered resolve to text, except: `tools.bash()` to `{ output, exitCode }`; `tools.mcp__billing__list_invoices()`, `tools.mcp__dev_radius__search()` to `{ content, structuredContent?, isError? }`."
        )
    );
    assert_eq!(offered_tools_line([("edit", Some(&text))]), None);
    assert_eq!(offered_tools_line([]), None);
}

#[test]
fn follows_local_refs_in_output_summaries() {
    let schema = json!({
        "$ref": "#/$defs/Result",
        "$defs": {
            "Result": { "type": "object", "properties": { "items": { "$ref": "#/$defs/Items" }, "kind": { "$ref": "#/$defs/Kind" } }, "required": ["items"] },
            "Items": { "type": "object", "properties": { "total": { "type": "number" } } },
            "Kind": { "const": "page" },
        },
    });
    assert_eq!(
        pi_codemode::describe_tool_output("pages", Some(&schema)).as_deref(),
        Some("`{ items: { total? }, kind?: \"page\" }`")
    );
}
