//! The `tool_search` tool's parts: it ranks with the BM25 ranker of [`crate::ranking`], as `api()` and
//! `searchTools()` in codemode scripts do, and loads the matches of tools that are not declared to the model.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::host::{CodemodeToolInfo, ToolExposure, ToolNamespace};
use crate::js::js_trim;
pub use crate::ranking::tokenize;
use crate::ranking::{B, K1, SearchDocument, rank_documents, rank_documents_with, tool_search_text};

pub const TOOL_SEARCH_TOOL_NAME: &str = "tool_search";
pub const DEFAULT_TOOL_SEARCH_LIMIT: usize = 8;

/// The `tool_search` description. It does not list the searchable tools, so it stays the same while
/// tools are registered, for example when MCP servers connect.
pub const TOOL_SEARCH_DESCRIPTION: &str = "# Tool discovery\n\nSearches over deferred tool metadata with BM25 and exposes matching tools for the next model call.\n\nSome of the tools, such as tools of MCP servers, may not have been provided to you upfront, and you should use this tool (`tool_search`) to search for the required tools. For MCP tool discovery, always use `tool_search`.";
pub const TOOL_SEARCH_PROMPT_SNIPPET: &str = "Search for tools that are not loaded yet and load the matches";

/// JSON Schema of the `tool_search` arguments.
pub fn tool_search_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "query": { "type": "string", "description": "Search query for deferred tools." },
            "limit": {
                "type": "number",
                "description": format!("Maximum number of tools to return. Defaults to {DEFAULT_TOOL_SEARCH_LIMIT}."),
            },
        },
        "required": ["query"],
    })
}

/// A tool as the ranker sees it: its name, its text without the name, and its namespace's text.
pub type ToolSearchDocument = SearchDocument;

#[derive(Clone, Debug, PartialEq)]
pub struct ToolSearchMatch {
    pub name: String,
    pub score: f64,
}

/// Ranks tools for a query. BM25 today; a hybrid ranker with embeddings can replace it.
pub trait ToolRanker {
    fn rank(&self, query: &str, documents: &[ToolSearchDocument], limit: usize) -> Vec<ToolSearchMatch>;
}

/// Search text of a tool: its description and its parameters' names and descriptions (following local `$ref`s),
/// with its namespace's name, description and instructions as the namespace text.
pub fn create_tool_search_document(
    name: &str,
    description: &str,
    parameters: &Value,
    namespace: Option<&ToolNamespace>,
) -> ToolSearchDocument {
    let document = SearchDocument::new(name, tool_search_text(description, parameters));
    match namespace {
        Some(namespace) => document.with_namespace_text(format!(
            "{} {} {}",
            namespace.name,
            namespace.description.as_deref().unwrap_or(""),
            namespace.instructions.as_deref().unwrap_or("")
        )),
        None => document,
    }
}

/// The search document of a host tool, with its namespace.
pub fn tool_search_document(tool: &CodemodeToolInfo) -> ToolSearchDocument {
    create_tool_search_document(&tool.name, &tool.description, &tool.parameters, tool.namespace.as_ref())
}

/// Okapi BM25 with the name and the namespace as separate fields (see [`rank_documents`]). Ties keep document
/// order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bm25Ranker {
    pub k1: f64,
    pub b: f64,
}

impl Default for Bm25Ranker {
    fn default() -> Self {
        Self { k1: K1, b: B }
    }
}

impl ToolRanker for Bm25Ranker {
    fn rank(&self, query: &str, documents: &[ToolSearchDocument], limit: usize) -> Vec<ToolSearchMatch> {
        rank_documents_with(query, documents, limit, self.k1, self.b)
            .into_iter()
            .map(|found| ToolSearchMatch { name: found.name, score: found.score })
            .collect()
    }
}

/// Rank `documents` for `query` with BM25.
pub fn search_tools(query: &str, documents: &[ToolSearchDocument], limit: usize) -> Vec<ToolSearchMatch> {
    rank_documents(query, documents, limit)
        .into_iter()
        .map(|found| ToolSearchMatch { name: found.name, score: found.score })
        .collect()
}

/// Whether `tool_search` can load a tool with this exposure.
pub fn is_searchable(exposure: ToolExposure) -> bool {
    matches!(exposure, ToolExposure::Codemode | ToolExposure::Deferred)
}

/// A match of `tool_search`: the tool name and its description.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSearchResultTool {
    pub name: String,
    pub description: String,
}

/// Check `tool_search` arguments and return the limit to use.
pub fn tool_search_limit(query: &str, limit: Option<f64>) -> Result<usize, String> {
    if js_trim(query).is_empty() {
        return Err("query must not be empty".into());
    }
    match limit {
        None => Ok(DEFAULT_TOOL_SEARCH_LIMIT),
        Some(limit) if limit.fract() == 0.0 && limit > 0.0 => Ok(limit.min(usize::MAX as f64) as usize),
        Some(_) => Err("limit must be a positive integer".into()),
    }
}

/// Rank the searchable tools that are not active yet. The caller activates the matches, so the
/// next model call declares them and the change is recorded on the branch.
pub fn search_deferred_tools(
    tools: &[(CodemodeToolInfo, ToolExposure)],
    active: &[String],
    query: &str,
    limit: usize,
) -> Vec<ToolSearchResultTool> {
    let candidates: Vec<&CodemodeToolInfo> = tools
        .iter()
        .filter(|(tool, exposure)| is_searchable(*exposure) && !active.contains(&tool.name))
        .map(|(tool, _)| tool)
        .collect();
    let documents: Vec<ToolSearchDocument> = candidates.iter().map(|tool| tool_search_document(tool)).collect();
    search_tools(query, &documents, limit)
        .into_iter()
        .map(|found| ToolSearchResultTool {
            description: candidates
                .iter()
                .find(|tool| tool.name == found.name)
                .map(|tool| tool.description.clone())
                .unwrap_or_default(),
            name: found.name,
        })
        .collect()
}

/// The text `tool_search` returns for its matches.
pub fn format_tool_search_result(tools: &[ToolSearchResultTool]) -> String {
    if tools.is_empty() {
        return "No matching tools found.".into();
    }
    let lines: Vec<String> =
        tools.iter().map(|tool| format!("- {}: {}", tool.name, first_line(&tool.description))).collect();
    let plural = if tools.len() == 1 { "" } else { "s" };
    format!("Loaded {} tool{plural}. They are available from your next call:\n{}", tools.len(), lines.join("\n"))
}

fn first_line(text: &str) -> &str {
    let first = js_trim(text).split('\n').next().unwrap_or("");
    first.strip_suffix('\r').unwrap_or(first)
}

/// Deferred context that `tool_search` finds next to tools, such as a skill or an agent config.
/// A match loads nothing: the result tells the model how to load or use it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextSearchEntry {
    /// What the entry is, such as `skill` or `agent`.
    pub kind: String,
    pub name: String,
    pub description: String,
    /// How to load or use the entry, for example the file to read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<String>,
}

/// The document name of an entry. The `__` separator lets a query that names the entry rank it first.
fn context_document_name(entry: &ContextSearchEntry) -> String {
    format!("{}__{}", entry.kind, entry.name)
}

/// Search text of a context entry: its name, the name with `-` and `_` as spaces, kind, description, and usage.
pub fn context_search_document(entry: &ContextSearchEntry) -> ToolSearchDocument {
    let spaced = entry.name.replace(['-', '_'], " ");
    let usage = entry.usage.as_deref().unwrap_or_default();
    let parts = [entry.name.as_str(), &spaced, &entry.kind, &entry.description, usage];
    let text: Vec<&str> = parts.into_iter().filter(|part| !js_trim(part).is_empty()).collect();
    SearchDocument::new(context_document_name(entry), text.join(" "))
}

/// Matches of `tool_search`: tools to load and context entries to report.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeferredSearchResult {
    pub tools: Vec<ToolSearchResultTool>,
    pub context: Vec<ContextSearchEntry>,
}

/// Rank the searchable tools that are not active yet together with deferred context entries, so
/// one limit and one relevance order cover both. Without entries this is [`search_deferred_tools`].
pub fn search_deferred(
    tools: &[(CodemodeToolInfo, ToolExposure)],
    active: &[String],
    context: &[ContextSearchEntry],
    query: &str,
    limit: usize,
) -> DeferredSearchResult {
    let candidates: Vec<&CodemodeToolInfo> = tools
        .iter()
        .filter(|(tool, exposure)| is_searchable(*exposure) && !active.contains(&tool.name))
        .map(|(tool, _)| tool)
        .collect();
    let mut documents: Vec<ToolSearchDocument> = candidates.iter().map(|tool| tool_search_document(tool)).collect();
    let mut entries: HashMap<String, &ContextSearchEntry> = HashMap::new();
    for entry in context {
        let document = context_search_document(entry);
        if documents.iter().any(|known| known.name == document.name) {
            continue;
        }
        entries.insert(document.name.clone(), entry);
        documents.push(document);
    }
    let mut result = DeferredSearchResult::default();
    for found in search_tools(query, &documents, limit) {
        if let Some(entry) = entries.get(&found.name) {
            result.context.push((*entry).clone());
        } else if let Some(tool) = candidates.iter().find(|tool| tool.name == found.name) {
            result.tools.push(ToolSearchResultTool { name: found.name, description: tool.description.clone() });
        }
    }
    result
}

/// The text `tool_search` returns. Without context matches it is [`format_tool_search_result`].
pub fn format_deferred_search_result(found: &DeferredSearchResult) -> String {
    if found.context.is_empty() {
        return format_tool_search_result(&found.tools);
    }
    let mut lines = Vec::new();
    for entry in &found.context {
        lines.push(format!("- {} {}: {}", entry.kind, entry.name, first_line(&entry.description)));
        if let Some(usage) = entry.usage.as_deref().map(js_trim).filter(|usage| !usage.is_empty()) {
            lines.push(format!("  {usage}"));
        }
    }
    let count = found.context.len();
    let plural = if count == 1 { "y" } else { "ies" };
    let context =
        format!("Found {count} context entr{plural}. Nothing was loaded; use them as described:\n{}", lines.join("\n"));
    if found.tools.is_empty() { context } else { format!("{}\n\n{context}", format_tool_search_result(&found.tools)) }
}
