//! Ported from upstream `codemode/test/ranking.test.ts` and the coding agent's tool search and codemode section
//! tests: tokenizer, BM25 ranking, `tool_search`, and the `codemode` section.

use std::collections::HashSet;

use pi_codemode::{
    Bm25Ranker, CodemodeMode, CodemodeToolInfo, ContextSearchEntry, DeferredSearchResult, SearchDocument, ToolExposure,
    ToolNamespace, ToolRanker, create_codemode_section, create_tool_search_document, format_deferred_search_result,
    format_tool_search_result, rank_documents, search_deferred, search_deferred_tools, tokenize, tool_search_document,
    tool_search_limit, tool_search_text,
};
use serde_json::{Value, json};

fn tool(name: &str, description: &str, properties: Value) -> CodemodeToolInfo {
    CodemodeToolInfo::new(name, description, json!({ "type": "object", "properties": properties }))
}

#[test]
fn tokenizes_camel_and_snake_case_without_stop_words_and_plurals() {
    assert_eq!(tokenize("listIssues for the GitHub_repo"), ["list", "issue", "git", "hub", "repo"]);
    assert_eq!(tokenize("searches queries HTTPServer"), ["search", "query", "http", "server"]);
}

fn documents() -> Vec<pi_codemode::ToolSearchDocument> {
    [
        tool(
            "mcp__github__list_issues",
            "List issues in a repository.",
            json!({ "state": { "type": "string", "description": "open or closed" } }),
        ),
        tool("mcp__github__create_pull_request", "Open a pull request.", json!({})),
        tool("mcp__linear__search_issues", "Search Linear issues by text.", json!({})),
        tool("mcp__docs__search", "Search the documentation.", json!({})),
    ]
    .iter()
    .map(tool_search_document)
    .collect()
}

fn names(matches: Vec<pi_codemode::ToolSearchMatch>) -> Vec<String> {
    matches.into_iter().map(|found| found.name).collect()
}

#[test]
fn ranks_by_term_relevance_and_respects_the_limit() {
    let ranker = Bm25Ranker::default();
    let documents = documents();
    assert_eq!(names(ranker.rank("issue", &documents, 8)), ["mcp__linear__search_issues", "mcp__github__list_issues"]);
    assert_eq!(ranker.rank("pull requests", &documents, 8)[0].name, "mcp__github__create_pull_request");
    assert_eq!(ranker.rank("search", &documents, 1).len(), 1);
    // Property names and descriptions are searchable.
    assert_eq!(names(ranker.rank("closed", &documents, 8)), ["mcp__github__list_issues"]);
}

// Upstream #11331.
#[test]
fn ranks_a_tool_first_when_the_query_is_its_name() {
    let named: Vec<_> = [
        tool("mcp__app__queue_read", "Read a queued message of this thread.", json!({})),
        tool(
            "mcp__dev-app__thread_read",
            "Read durable state and a paginated timeline from any thread. The default view returns user messages, assistant messages and plans. Continue with afterPosition until hasMore is false.",
            json!({}),
        ),
    ]
    .iter()
    .map(tool_search_document)
    .collect();
    let ranker = Bm25Ranker::default();
    for query in ["thread_read", "dev_app__thread_read", "mcp__dev-app__thread_read", "Thread_Read", "thread read"] {
        assert_eq!(names(ranker.rank(query, &named, 1)), ["mcp__dev-app__thread_read"], "{query}");
    }
    // Partial names still rank by BM25.
    assert_eq!(names(ranker.rank("read", &named, 1)), ["mcp__app__queue_read"]);
}

#[test]
fn returns_nothing_for_unknown_or_empty_queries() {
    let ranker = Bm25Ranker::default();
    let documents = documents();
    assert!(ranker.rank("kubernetes", &documents, 8).is_empty());
    assert!(ranker.rank("the", &documents, 8).is_empty());
    // No synonyms, so "tickets" does not find "issues".
    assert!(ranker.rank("tickets", &documents, 8).is_empty());
    assert!(ranker.rank("issue", &documents, 0).is_empty());
}

#[test]
fn includes_the_namespace_in_the_search_text() {
    let namespace =
        ToolNamespace { description: Some("Kubernetes cluster tools".into()), ..ToolNamespace::new("mcp__x") };
    let document =
        create_tool_search_document("mcp__x__run", "Run it.", &json!({ "type": "object" }), Some(&namespace));
    let matches = Bm25Ranker::default().rank("kubernetes", &[document], 8);
    assert_eq!(names(matches.clone()), ["mcp__x__run"]);
    assert!(matches[0].score > 0.0);
}

#[test]
fn searches_deferred_tools_that_are_not_active() {
    let tools = vec![
        (tool("mcp__github__list_issues", "List issues in a repository.\nMore.", json!({})), ToolExposure::Deferred),
        (tool("mcp__linear__search_issues", "Search Linear issues.", json!({})), ToolExposure::Codemode),
        (tool("read_issues", "Read issues.", json!({})), ToolExposure::Direct),
    ];
    let active = vec!["mcp__linear__search_issues".to_string()];
    let found = search_deferred_tools(&tools, &active, "issues", 8);
    assert_eq!(found.iter().map(|tool| tool.name.as_str()).collect::<Vec<_>>(), ["mcp__github__list_issues"]);
    assert_eq!(
        format_tool_search_result(&found),
        "Loaded 1 tool. They are available from your next call:\n- mcp__github__list_issues: List issues in a repository."
    );
    assert_eq!(format_tool_search_result(&[]), "No matching tools found.");
    assert_eq!(tool_search_limit("x", None), Ok(8));
    assert_eq!(tool_search_limit(" ", None), Err("query must not be empty".into()));
    assert_eq!(tool_search_limit("x", Some(1.5)), Err("limit must be a positive integer".into()));
}

fn entry(kind: &str, name: &str, description: &str, usage: Option<&str>) -> ContextSearchEntry {
    ContextSearchEntry {
        kind: kind.into(),
        name: name.into(),
        description: description.into(),
        usage: usage.map(Into::into),
    }
}

fn context() -> Vec<ContextSearchEntry> {
    vec![
        entry("skill", "pdf-tools", "Extract text and tables from PDF files.", Some("Read /skills/pdf/SKILL.md.")),
        entry("agent", "reviewer", "Reviews a diff and lists bugs.\nMore.", Some("Call the subagent tool.")),
        entry("agent", "explore", "Read-only search of the code base.", None),
    ]
}

#[test]
fn ranks_deferred_context_with_tools() {
    let tools = vec![
        (tool("mcp__github__list_issues", "List issues in a repository.", json!({})), ToolExposure::Deferred),
        (tool("mcp__github__review_pr", "Review a pull request diff.", json!({})), ToolExposure::Deferred),
    ];
    let found = search_deferred(&tools, &[], &context(), "pdf tables", 8);
    assert!(found.tools.is_empty());
    assert_eq!(found.context, vec![context()[0].clone()]);
    let found = search_deferred(&tools, &[], &context(), "review diff", 8);
    assert_eq!(found.tools.iter().map(|tool| tool.name.as_str()).collect::<Vec<_>>(), ["mcp__github__review_pr"]);
    assert_eq!(found.context.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), ["reviewer"]);
    // One limit covers tools and entries.
    let found = search_deferred(&tools, &[], &context(), "review diff", 1);
    assert_eq!(found.tools.len() + found.context.len(), 1);
    // The kind is searchable, and a query that names an entry ranks it first.
    assert_eq!(search_deferred(&[], &[], &context(), "agent", 8).context.len(), 2);
    assert_eq!(search_deferred(&[], &[], &context(), "explore", 1).context[0].name, "explore");
    assert_eq!(search_deferred(&[], &[], &context(), "pdf-tools", 1).context[0].name, "pdf-tools");
}

#[test]
fn deferred_search_without_context_matches_tool_search() {
    let tools = vec![
        (tool("mcp__github__list_issues", "List issues in a repository.", json!({})), ToolExposure::Deferred),
        (tool("mcp__linear__search_issues", "Search Linear issues.", json!({})), ToolExposure::Codemode),
    ];
    for query in ["issues", "linear", "nothing"] {
        let found = search_deferred(&tools, &[], &[], query, 8);
        assert_eq!(found.tools, search_deferred_tools(&tools, &[], query, 8));
        assert_eq!(format_deferred_search_result(&found), format_tool_search_result(&found.tools));
    }
}

#[test]
fn formats_context_matches_after_tools() {
    let tool_match = pi_codemode::ToolSearchResultTool { name: "mcp__x__run".into(), description: "Run it.".into() };
    let only_context = DeferredSearchResult { tools: Vec::new(), context: context()[..2].to_vec() };
    assert_eq!(
        format_deferred_search_result(&only_context),
        "Found 2 context entries. Nothing was loaded; use them as described:\n\
         - skill pdf-tools: Extract text and tables from PDF files.\n  Read /skills/pdf/SKILL.md.\n\
         - agent reviewer: Reviews a diff and lists bugs.\n  Call the subagent tool."
    );
    let both = DeferredSearchResult { tools: vec![tool_match], context: context()[2..].to_vec() };
    assert_eq!(
        format_deferred_search_result(&both),
        "Loaded 1 tool. They are available from your next call:\n- mcp__x__run: Run it.\n\n\
         Found 1 context entry. Nothing was loaded; use them as described:\n\
         - agent explore: Read-only search of the code base."
    );
}

fn catalog() -> Vec<(CodemodeToolInfo, ToolExposure)> {
    let github = ToolNamespace {
        description: Some("GitHub server".into()),
        instructions: Some("Long usage guide.".into()),
        ..ToolNamespace::new("mcp__github")
    };
    let mut all = vec![
        (tool("read", "Read a file.", json!({})), ToolExposure::Direct),
        (tool("read_notes", "Read notes.", json!({})), ToolExposure::Codemode),
    ];
    for suffix in ["a", "b"] {
        let mut entry = tool(&format!("mcp__github__{suffix}"), &format!("GitHub {suffix}."), json!({}));
        entry.namespace = Some(github.clone());
        all.push((entry, ToolExposure::Deferred));
    }
    let mut search = tool("mcp__docs__search", "Search docs.", json!({}));
    search.namespace = Some(ToolNamespace::new("mcp__docs"));
    all.push((search, ToolExposure::Codemode));
    all
}

fn section(tools: &[(CodemodeToolInfo, ToolExposure)], mode: CodemodeMode, budget: usize) -> String {
    let active: HashSet<String> = ["read".to_string()].into();
    create_codemode_section(tools, &[], &active, mode, budget).unwrap_or_default()
}

#[test]
fn the_section_names_tools_and_lists_namespaces_of_deferred_tools() {
    assert_eq!(
        section(&catalog(), CodemodeMode::On, 0),
        "Tools scripts can call: read_notes\nNamespaces of tools scripts can call; a namespace is not a tool, api(\"<namespace>\") shows its tools:\n- mcp__docs\n- mcp__github: GitHub server"
    );
    // A budget shows declarations of listed tools; deferred tools are never named.
    let budgeted = section(&catalog(), CodemodeMode::On, 10_000);
    assert!(budgeted.contains("### `read_notes`") && budgeted.contains("### `mcp__docs__search`"));
    assert!(!budgeted.contains("mcp__github__a") && !budgeted.contains("### `read`"));
}

#[test]
fn only_mode_lists_active_direct_tools_with_their_declarations_and_guidelines() {
    let mut tools = catalog();
    tools[0].0.prompt_guidelines = vec!["Use read to examine files.".into()];
    let text = section(&tools, CodemodeMode::Only, 0);
    assert!(text.starts_with("\n### `read`\nRead a file.\n\n- Use read to examine files."), "{text}");
    assert!(text.contains("Tools scripts can call: read_notes"));
}

#[test]
fn the_section_lists_pending_namespaces_as_connecting() {
    let pending = [ToolNamespace { description: Some("Blender".into()), ..ToolNamespace::new("mcp__blender") }];
    let text = create_codemode_section(&catalog(), &pending, &HashSet::new(), CodemodeMode::On, 0).unwrap();
    assert!(text.contains(
        "- mcp__blender (connecting: its tools are not listed yet; a call to one by name waits for it): Blender"
    ));
    assert_eq!(create_codemode_section(&[], &[], &HashSet::new(), CodemodeMode::On, 0), None);
}

#[test]
fn ranks_name_matches_above_mentions_and_more_terms_first() {
    let ci = [
        tool("mcp__ci__status", "Deploy status: last deploy, deploy log, deploy errors.", json!({})),
        tool(
            "mcp__ci__deploy_release",
            "Start a release of the current branch to an environment, run the migrations, switch traffic over, and wait until the new version is live and healthy.",
            json!({}),
        ),
    ]
    .iter()
    .map(tool_search_document)
    .collect::<Vec<_>>();
    assert_eq!(names(Bm25Ranker::default().rank("deploy", &ci, 1)), ["mcp__ci__deploy_release"]);
    let peekaboo = [
        tool(
            "mcp__peekaboo__app",
            "Launch, quit, focus, or switch applications by name or bundle identifier.",
            json!({}),
        ),
        tool("mcp__peekaboo__see", "Capture the app window and describe the UI elements of the app.", json!({})),
        tool("mcp__peekaboo__window", "Move, resize, or close a window of an app.", json!({})),
        tool("mcp__peekaboo__image", "Take a screenshot of the screen, an app, or a window.", json!({})),
    ]
    .iter()
    .map(tool_search_document)
    .collect::<Vec<_>>();
    // `window` and `app` are whole names, but each covers one of the two terms.
    assert_eq!(names(Bm25Ranker::default().rank("screenshot window", &peekaboo, 1)), ["mcp__peekaboo__image"]);
    assert_eq!(names(Bm25Ranker::default().rank("describe app", &peekaboo, 1)), ["mcp__peekaboo__see"]);
    // An exact name still ranks first.
    assert_eq!(names(Bm25Ranker::default().rank("window", &peekaboo, 1)), ["mcp__peekaboo__window"]);
}

fn top(query: &str, documents: &[SearchDocument]) -> Vec<String> {
    rank_documents(query, documents, 1).into_iter().map(|ranked| ranked.name).collect()
}

// Upstream #11331.
#[test]
fn ranks_a_tool_first_when_the_query_contains_its_whole_name() {
    let peekaboo = "mcp__peekaboo Peekaboo controls macOS apps by app name.";
    let named = [
        SearchDocument::new("mcp__peekaboo__see", "Capture the app window of the peekaboo app and describe the app.")
            .with_namespace_text(peekaboo),
        SearchDocument::new("mcp__peekaboo__menu", "Click a menu item of an app.").with_namespace_text(peekaboo),
        SearchDocument::new(
            "mcp__peekaboo__app",
            "Launch, quit, relaunch, focus, hide, or switch applications. Targets an application by name, bundle identifier, or process ID, and can wait until it is ready.",
        )
        .with_namespace_text(peekaboo),
        SearchDocument::new("mcp__app__queue_read", "Read a queued message of this thread."),
        SearchDocument::new(
            "mcp__dev-app__thread_read",
            "Read durable state and a paginated timeline from any thread. The default view returns user messages, assistant messages and plans.",
        ),
    ];
    assert_eq!(top("peekaboo app", &named), ["mcp__peekaboo__app"]);
    assert_eq!(top("open the peekaboo app tool", &named), ["mcp__peekaboo__app"]);
    assert_eq!(top("read thread_read state", &named), ["mcp__dev-app__thread_read"]);
    // Without the whole name, mentions in descriptions decide.
    assert_eq!(top("describe window", &named), ["mcp__peekaboo__see"]);
}

#[test]
fn matches_unicode_queries() {
    let documents: Vec<SearchDocument> = [
        ("mcp__github__list_issues", "List issues in a repository. state open or closed"),
        ("mcp__github__create_pull_request", "Open a pull request."),
        ("mcp__linear__search_issues", "Search Linear issues by text."),
        ("mcp__docs__search", "Search the documentation."),
    ]
    .into_iter()
    .map(|(name, text)| SearchDocument::new(name, text))
    .collect();
    for (text, query) in [
        ("搜索仓库问题", "问题"),
        ("文書を検索", "検索"),
        ("문서 검색", "검색"),
        ("ค้นหาเอกสาร", "เอกสาร"),
        ("Поиск документов", "документов"),
        ("البحث عن الملفات", "الملفات"),
        ("फ़ाइल खोजें", "खोजें"),
        ("Rechercher un café", "cafe\u{301}"),
    ] {
        let mut all = documents.clone();
        all.push(SearchDocument::new("localized", text));
        let found: Vec<String> = rank_documents(query, &all, 8).into_iter().map(|ranked| ranked.name).collect();
        assert_eq!(found, ["localized"], "{text}");
    }
    assert!(rank_documents("未知", &documents, 8).is_empty());
}

// Upstream #11803.
#[test]
fn reads_local_references_in_the_search_text() {
    let text = |schema: Value| tool_search_text("Inspect records", &schema);
    assert_eq!(
        text(json!({
            "type": "object",
            "properties": { "options": { "$ref": "#/$defs/options" } },
            "$defs": { "options": { "type": "object", "properties": { "mode": { "type": "string", "description": "reconciliation" } } } },
        })),
        "Inspect records options mode reconciliation"
    );
    // Escaped pointer segments.
    assert_eq!(
        text(json!({
            "type": "object",
            "properties": { "range": { "$ref": "#/$defs/date~1range" } },
            "$defs": { "date/range": { "description": "fiscal period" } },
        })),
        "Inspect records range fiscal period"
    );
    // Recursive and shared definitions are read once.
    assert_eq!(
        text(json!({
            "type": "object",
            "properties": { "root": { "$ref": "#/$defs/node" }, "other": { "$ref": "#/$defs/node" }, "self": { "$ref": "#" } },
            "$defs": { "node": { "description": "tree node", "properties": { "children": { "type": "array", "items": { "$ref": "#/$defs/node" } } } } },
        })),
        "Inspect records root tree node children other self"
    );
    // Unreferenced definitions and remote, missing, or malformed references add nothing.
    assert_eq!(
        text(json!({
            "type": "object",
            "properties": {
                "remote": { "$ref": "https://example.com/schema.json#/$defs/x" },
                "missing": { "$ref": "#/$defs/missing" },
                "malformed": { "$ref": "#/$defs/%E0%A4%A" },
            },
            "$defs": { "unused": { "description": "reconciliation" } },
        })),
        "Inspect records remote missing malformed"
    );
}

#[test]
fn segments_unicode_words() {
    assert_eq!(tokenize("repo.issues/search:queries"), ["repo", "issue", "search", "query"]);
    assert_eq!(tokenize("Поиск документов"), ["поиск", "документов"]);
    assert_eq!(tokenize("Éléments cafés"), ["éléments", "cafés"]);
    assert_eq!(tokenize("CAFÉ cafe\u{301}"), ["café", "café"]);
    assert_eq!(tokenize("문서 검색"), ["문서", "검색"]);
    assert!(tokenize(" \t，。!? 😀 ").is_empty());
    // Mixed-language identifiers split at script and case boundaries.
    let mixed = tokenize("搜索GitHub_repoIssues résumé cafés");
    assert_eq!(&mixed[mixed.len() - 6..], ["git", "hub", "repo", "issue", "résumé", "cafés"]);
    // Han and Thai text split into single characters (with their marks), where upstream's ICU dictionary finds words.
    assert_eq!(tokenize("搜索仓库"), ["搜", "索", "仓", "库"]);
    assert_eq!(tokenize("ค้นหา"), ["ค้", "น", "ห", "า"]);
    // Han text without spaces is searchable by its characters.
    let localized = vec![
        pi_codemode::SearchDocument::new("localized", "搜索仓库问题"),
        pi_codemode::SearchDocument::new("other", "Search the documentation."),
    ];
    assert_eq!(names(Bm25Ranker::default().rank("问题", &localized, 8)), ["localized"]);
    let accents = vec![pi_codemode::SearchDocument::new("localized", "Rechercher un café")];
    assert_eq!(names(Bm25Ranker::default().rank("cafe\u{301}", &accents, 8)), ["localized"]);
}

#[test]
fn follows_local_refs_in_the_search_text() {
    let parameters = json!({
        "type": "object",
        "properties": { "filter": { "$ref": "#/$defs/Filter" } },
        "$defs": { "Filter": { "type": "object", "properties": { "milestone": { "type": "string", "description": "Release train" } } } },
    });
    let document = create_tool_search_document("mcp__x__issues", "List issues.", &parameters, None);
    assert_eq!(names(Bm25Ranker::default().rank("milestone train", &[document], 8)), ["mcp__x__issues"]);
}
