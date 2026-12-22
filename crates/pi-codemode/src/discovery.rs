//! Tool discovery for code mode hosts (upstream `discovery.ts`): what the model is told up front (the tool's
//! description and the `codemode` prompt section listing namespaces), and the answers of the discovery globals and
//! of a host's tool search over one catalog of tools and namespaces. `api(...)` is the one scripts are told about;
//! `searchTools()`, `describeTool()` and `describeNamespace()` keep answering for scripts written against them.
//!
//! `api()` answers in compact TypeScript: one line per type, parameter notes as `/* ... */` comments, the first
//! sentence of a description in lists and the whole description when a tool is asked for by name. A namespace too
//! large to show whole is shown as an index of its tool names.

use std::collections::{HashMap, HashSet, VecDeque};

use serde_json::{Map, Value, json};

use crate::declarations::{ToolDeclaration, describe_tool_output, render_tool_sample};
use crate::identifier::{is_identifier, to_codemode_identifier};
use crate::js::{js_number, js_stringify, js_trim, locale_compare, quote, utf16_len, utf16_slice};
use crate::ranking::{SearchDocument, rank_documents, tool_search_text};
use crate::schema::resolve_schema_ref;

/// A tool in a [`DiscoveryCatalog`]: its declaration and the name of its namespace.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiscoveryTool {
    pub name: String,
    pub description: Option<String>,
    pub input_schema: Option<Value>,
    pub output_schema: Option<Value>,
    pub namespace: Option<String>,
}

impl DiscoveryTool {
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), ..Self::default() }
    }

    /// The tool's declaration, as `renderToolSample` takes it.
    pub fn declaration(&self) -> ToolDeclaration {
        ToolDeclaration {
            name: self.name.clone(),
            description: self.description.clone(),
            input_schema: self.input_schema.clone(),
            output_schema: self.output_schema.clone(),
            signature: None,
        }
    }
}

/// A namespace in a [`DiscoveryCatalog`]. `aliases` are other names scripts may look it up by. `pending`: its tools
/// may still arrive (an MCP server connecting), so a script may call them before they are listed; while the catalog
/// has none of them, it is listed as connecting.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscoveryNamespace {
    pub name: String,
    pub description: Option<String>,
    pub instructions: Option<String>,
    pub aliases: Vec<String>,
    pub pending: bool,
}

impl DiscoveryNamespace {
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), ..Self::default() }
    }
}

impl From<&crate::host::ToolNamespace> for DiscoveryNamespace {
    fn from(namespace: &crate::host::ToolNamespace) -> Self {
        Self {
            name: namespace.name.clone(),
            description: namespace.description.clone(),
            instructions: namespace.instructions.clone(),
            aliases: namespace.aliases.clone(),
            pending: false,
        }
    }
}

/// What the discovery globals answer from: the tools a script can call and the namespaces they belong to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiscoveryCatalog {
    pub tools: Vec<DiscoveryTool>,
    pub namespaces: Vec<DiscoveryNamespace>,
}

/// The discovery globals [`discover`] answers, called with spread arguments.
pub const DISCOVERY_GLOBALS: [&str; 4] = ["api", "searchTools", "describeTool", "describeNamespace"];

/// Results of `searchTools()` unless it says `limit`.
const DEFAULT_SEARCH_LIMIT: usize = 8;

/// Answer a call of discovery global `global` with the script's arguments `args`. `Ok(None)` resolves to
/// `undefined`; an error rejects the call.
pub fn discover(catalog: &DiscoveryCatalog, global: &str, args: &[Value]) -> Result<Option<Value>, String> {
    match global {
        "api" => Ok(Some(Value::String(answer_api(catalog, &flatten(args))))),
        "searchTools" => search_tools(catalog, args).map(Some),
        "describeTool" => describe_tool(catalog, args.first()),
        "describeNamespace" => describe_namespace(catalog, args.first()),
        _ => Err(format!("Unknown discovery global {global}")),
    }
}

/// `args.flat()`: array arguments spread one level.
fn flatten(args: &[Value]) -> Vec<Value> {
    args.iter()
        .flat_map(|arg| match arg {
            Value::Array(items) => items.clone(),
            other => vec![other.clone()],
        })
        .collect()
}

/// The code mode tool's description, the same for every conversation: the script environment and `api()`. Hosts
/// append their extras (the `models` API, a docs path) and list the tools in the `codemode` prompt section
/// ([`codemode_section`]).
pub const CODEMODE_DESCRIPTION: &str = "Run JavaScript in a sandbox: the input is the raw body of an async function (not JSON, no code fence). Tools are `await tools.<name>(args)`: the tools you are offered, and the tools and namespaces in the `codemode` section. Calls resolve to JSON values, or text for tools without an output type, and reject on failure, unless a tool with an output type resolves with a value reporting it (check its fields). Only what you `return` or `text()` comes back, so filter, join and count inside the script. The sandbox is plain JavaScript without Node or browser APIs (no `process`, `require`, `fs`, `fetch` or timers): reach files, commands and the network through tools.
Before first use, `return await api(...)` shows APIs: a namespace (signatures, or its tool names when it is large), tools by name (with their whole documentation), or `{ query: \"what you want to do\", namespace? }` to search. Ask for everything you need in one call; \"…\" marks text cut short.
Also: `console.log()`, `image(dataUrlOrImageBlock)`, `exit()`, `store(key, value)`/`load(key)` across calls, an optional first line `// @options: {\"max_output_tokens\": 10000, \"timeout_ms\": 60000}`.";

/// How a pending namespace without listed tools is marked where it is listed: what a script can do about it.
const PENDING_NOTE: &str = "connecting: its tools are not listed yet; a call to one by name waits for it";

/// Characters per token when estimating the cost of a declaration in the `codemode` section.
const CHARS_PER_TOKEN: usize = 4;

/// Characters of the namespace lines together. Descriptions shrink evenly to fit, as the MCP server list does, so
/// hundreds of namespaces do not flood the prompt; names are always listed.
const NAMESPACE_LINES_CHARS: i64 = 4096;

/// A tool's declaration in the `codemode` section, and its estimated tokens.
struct SectionEntry {
    name: String,
    text: String,
    cost: usize,
}

/// JavaScript `\s`: Unicode white space plus the byte order mark.
fn is_js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// `text.replace(/\s+/g, " ").trim()`.
fn collapse_spaces(text: &str) -> String {
    text.split(is_js_space).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The `codemode` prompt section: the names of the catalog's tools without a namespace, then the catalog's
/// namespaces by name, one line each with its description. Declarations follow (tools without a namespace first, then
/// each namespace's under its line) as far as `budget` (estimated tokens) allows, and always for the tools in
/// `inline`; a tool shown with its declaration is not named. Hosts pick the tools and namespaces; `None` when there
/// are none.
pub fn codemode_section(catalog: &DiscoveryCatalog, budget: usize, inline: &HashSet<String>) -> Option<String> {
    if catalog.tools.is_empty() && catalog.namespaces.is_empty() {
        return None;
    }
    let mut namespaces: Vec<&DiscoveryNamespace> = catalog.namespaces.iter().collect();
    namespaces.sort_by(|a, b| locale_compare(&a.name, &b.name));
    let mut ungrouped: Vec<SectionEntry> = Vec::new();
    let mut groups: Vec<Vec<SectionEntry>> = namespaces.iter().map(|_| Vec::new()).collect();
    for tool in &catalog.tools {
        let id = to_codemode_identifier(&tool.name);
        let heading = if id == tool.name { format!("### `{id}`") } else { format!("### `{id}` (`{}`)", tool.name) };
        let text = format!("{heading}\n{}", js_trim(&render_tool_sample(&tool.declaration(), None)));
        let entry = SectionEntry { name: tool.name.clone(), cost: utf16_len(&text).div_ceil(CHARS_PER_TOKEN), text };
        let group = tool.namespace.as_ref().and_then(|name| namespaces.iter().position(|ns| ns.name == *name));
        match group {
            Some(index) => groups[index].push(entry),
            None => ungrouped.push(entry),
        }
    }
    let budgeted: Vec<Vec<&SectionEntry>> = std::iter::once(&ungrouped)
        .chain(groups.iter())
        .map(|entries| entries.iter().filter(|entry| !inline.contains(&entry.name)).collect())
        .collect();
    let mut shown = select_declarations(&budgeted, budget);
    shown.extend(inline.iter().cloned());

    let declarations = |entries: &[SectionEntry]| -> Vec<String> {
        entries.iter().filter(|entry| shown.contains(&entry.name)).map(|entry| format!("\n{}\n", entry.text)).collect()
    };
    let mut lines = declarations(&ungrouped);
    let unlisted: Vec<String> = ungrouped
        .iter()
        .filter(|entry| !shown.contains(&entry.name))
        .map(|entry| to_codemode_identifier(&entry.name))
        .collect();
    if !unlisted.is_empty() {
        lines.push(format!("Tools scripts can call: {}", unlisted.join(", ")));
    }
    if !namespaces.is_empty() {
        lines.push(
            "Namespaces of tools scripts can call; a namespace is not a tool, api(\"<namespace>\") shows its tools:"
                .to_owned(),
        );
    }
    // Namespaces of one name share the group of the first.
    let group_of = |name: &str| namespaces.iter().position(|ns| ns.name == name).unwrap_or_default();
    let heads: Vec<String> = namespaces
        .iter()
        .map(|namespace| {
            if is_connecting(namespace, groups[group_of(&namespace.name)].len()) {
                format!("{} ({PENDING_NOTE})", namespace.name)
            } else {
                namespace.name.clone()
            }
        })
        .collect();
    // Each description also takes a ": " separator.
    let names: i64 = heads.iter().map(|head| utf16_len(head) as i64 + 3).sum();
    let per_line = (NAMESPACE_LINES_CHARS - names).div_euclid(namespaces.len().max(1) as i64) - 2;
    for (index, namespace) in namespaces.iter().enumerate() {
        let whole = namespace.description.as_deref().map(collapse_spaces).unwrap_or_default();
        let summary = if utf16_len(&whole) as i64 <= per_line {
            whole
        } else if per_line > 1 {
            format!("{}…", utf16_slice(&whole, 0, per_line as usize - 1).trim_end_matches(is_js_space))
        } else {
            String::new()
        };
        let suffix = if summary.is_empty() { String::new() } else { format!(": {summary}") };
        lines.push(format!("- {}{suffix}", heads[index]));
        lines.extend(declarations(&groups[group_of(&namespace.name)]));
    }
    Some(lines.join("\n"))
}

/// Whether a namespace shows as connecting: it is pending and none of its tools are there yet.
fn is_connecting(namespace: &DiscoveryNamespace, tools: usize) -> bool {
    namespace.pending && tools == 0
}

/// The namespaces a discovery call names, for a host to wait for those still pending before it answers: a namespace
/// or a namespace's tool by name (`api("blender")`, `api("blender.render")`, `describeTool("mcp__blender__render")`),
/// or the namespace of a search within one. A search across namespaces names none.
pub fn named_namespaces<'a>(
    catalog: &'a DiscoveryCatalog,
    global: &str,
    args: &[Value],
) -> Vec<&'a DiscoveryNamespace> {
    let mut named: Vec<&DiscoveryNamespace> = Vec::new();
    let mut by_name = |name: Option<&Value>| {
        let Some(Value::String(name)) = name else { return };
        let wanted = loose_name(name);
        for namespace in &catalog.namespaces {
            let matches = names_of(namespace)
                .map(|alias| loose_name(alias))
                .any(|alias| wanted == alias || wanted.starts_with(&format!("{alias}__")));
            if matches && !named.iter().any(|known| std::ptr::eq(*known, namespace)) {
                named.push(namespace);
            }
        }
    };
    match global {
        "api" => {
            for arg in flatten(args) {
                if arg.is_object() { by_name(arg.get("namespace")) } else { by_name(Some(&arg)) }
            }
        }
        "searchTools" => {
            if let Some(options) = args.get(1).filter(|options| options.is_object()) {
                by_name(options.get("namespace"));
            }
        }
        "describeTool" | "describeNamespace" => by_name(args.first()),
        _ => {}
    }
    named
}

/// What the tools the model is offered resolve to in scripts, in one line, for hosts whose tool declarations do not
/// say it: ``In scripts, the tools you are offered resolve to text, except: `tools.bash()` to `{ output, exit_code
/// }`.`` Tools that resolve to their text are left out, so a host with text tools only pays nothing; tools whose
/// results look the same share one entry. `None` when every tool resolves to text.
pub fn offered_tools_line<'a>(tools: impl IntoIterator<Item = (&'a str, Option<&'a Value>)>) -> Option<String> {
    let mut calls_by_shape: Vec<(String, Vec<String>)> = Vec::new();
    for (name, output_schema) in tools {
        let Some(shape) = describe_tool_output(name, output_schema) else { continue };
        let call = format!("`tools.{}()`", to_codemode_identifier(name));
        match calls_by_shape.iter_mut().find(|(known, _)| *known == shape) {
            Some((_, calls)) => calls.push(call),
            None => calls_by_shape.push((shape, vec![call])),
        }
    }
    if calls_by_shape.is_empty() {
        return None;
    }
    let entries: Vec<String> =
        calls_by_shape.iter().map(|(shape, calls)| format!("{} to {shape}", calls.join(", "))).collect();
    Some(format!("In scripts, the tools you are offered resolve to text, except: {}.", entries.join("; ")))
}

/// The declarations that fit the budget: in each round every group (tools without a namespace first, then
/// namespaces by name) places its cheapest remaining tool; a group whose next tool does not fit drops out while the
/// others continue. Every namespace is represented before any namespace is complete.
fn select_declarations(groups: &[Vec<&SectionEntry>], budget: usize) -> HashSet<String> {
    let mut queues: Vec<VecDeque<&SectionEntry>> = groups
        .iter()
        .map(|entries| {
            let mut sorted = entries.clone();
            sorted.sort_by_key(|entry| entry.cost);
            VecDeque::from(sorted)
        })
        .filter(|queue| !queue.is_empty())
        .collect();
    let mut shown = HashSet::new();
    let mut remaining = budget;
    while !queues.is_empty() {
        queues.retain_mut(|queue| {
            let Some(next) = queue.front().copied() else { return false };
            if next.cost > remaining {
                return false;
            }
            remaining -= next.cost;
            shown.insert(next.name.clone());
            queue.pop_front();
            !queue.is_empty()
        });
    }
    shown
}

/// `searchTools(query, { limit?, namespace? })`: the best matches, each with its declaration.
fn search_tools(catalog: &DiscoveryCatalog, args: &[Value]) -> Result<Value, String> {
    let Some(Value::String(query)) = args.first() else {
        return Err("searchTools() expects a query string".into());
    };
    let option = |key: &str| args.get(1).and_then(|options| options.get(key)).filter(|value| !value.is_null());
    let limit = match option("limit") {
        None => DEFAULT_SEARCH_LIMIT,
        Some(Value::Number(number)) if number.as_f64().is_some_and(|n| n.fract() == 0.0 && n > 0.0) => {
            number.as_f64().map_or(DEFAULT_SEARCH_LIMIT, |n| n.min(usize::MAX as f64) as usize)
        }
        Some(_) => return Err("searchTools() limit must be a positive integer".into()),
    };
    let namespace = match option("namespace") {
        None => None,
        Some(Value::String(namespace)) => Some(namespace.as_str()).filter(|namespace| !namespace.is_empty()),
        Some(_) => return Err("searchTools() namespace must be a string".into()),
    };
    let within = namespace.map(|namespace| find_namespaces(catalog, namespace));
    let found = search_catalog(catalog, query, limit, within.as_deref());
    Ok(Value::Array(
        found
            .into_iter()
            .map(|tool| {
                json!({
                    "name": to_codemode_identifier(&tool.name),
                    "description": render_tool_sample(&tool.declaration(), None),
                })
            })
            .collect(),
    ))
}

/// `describeTool(name)`: the tool's declaration, or undefined.
fn describe_tool(catalog: &DiscoveryCatalog, name: Option<&Value>) -> Result<Option<Value>, String> {
    let Some(Value::String(name)) = name else { return Err("describeTool() expects a tool name".into()) };
    let tool = catalog.tools.iter().find(|tool| tool.name == *name || to_codemode_identifier(&tool.name) == *name);
    Ok(tool.map(|tool| Value::String(render_tool_sample(&tool.declaration(), None))))
}

/// `describeNamespace(name)`: the namespace with its instructions and the identifiers of its tools, or undefined.
fn describe_namespace(catalog: &DiscoveryCatalog, name: Option<&Value>) -> Result<Option<Value>, String> {
    let Some(Value::String(name)) = name else { return Err("describeNamespace() expects a namespace name".into()) };
    let id = to_codemode_identifier(name);
    let found = catalog
        .namespaces
        .iter()
        .find(|namespace| names_of(namespace).any(|alias| alias == name || to_codemode_identifier(alias) == id));
    let Some(namespace) = found else { return Ok(None) };
    let mut described = Map::new();
    described.insert("name".into(), json!(namespace.name));
    if let Some(description) = namespace.description.as_ref().filter(|text| !text.is_empty()) {
        described.insert("description".into(), json!(description));
    }
    if let Some(instructions) = namespace.instructions.as_ref().filter(|text| !text.is_empty()) {
        described.insert("instructions".into(), json!(instructions));
    }
    let tools: Vec<String> = tools_of(catalog, namespace).map(|tool| to_codemode_identifier(&tool.name)).collect();
    described.insert("tools".into(), json!(tools));
    Ok(Some(Value::Object(described)))
}

/// The `limit` best matches for `query` among the catalog's tools, best first (BM25 over names, descriptions,
/// parameters and namespace text), among the tools of `within` when given. Within namespaces their text is left
/// out: every candidate shares it, so its words would match every tool instead of telling them apart. A host's own
/// tool search (`tool_search`) ranks with it, as `searchTools()` and `api()` do.
pub fn search_catalog<'a>(
    catalog: &'a DiscoveryCatalog,
    query: &str,
    limit: usize,
    within: Option<&[&DiscoveryNamespace]>,
) -> Vec<&'a DiscoveryTool> {
    let namespaces: HashMap<&str, &DiscoveryNamespace> =
        catalog.namespaces.iter().map(|namespace| (namespace.name.as_str(), namespace)).collect();
    let pool: Vec<&DiscoveryTool> = match within {
        None => catalog.tools.iter().collect(),
        Some(within) => catalog
            .tools
            .iter()
            .filter(|tool| within.iter().any(|namespace| Some(&namespace.name) == tool.namespace.as_ref()))
            .collect(),
    };
    let documents: Vec<SearchDocument> = pool
        .iter()
        .map(|tool| {
            let text = tool_search_text(
                tool.description.as_deref().unwrap_or(""),
                tool.input_schema.as_ref().unwrap_or(&Value::Null),
            );
            let document = SearchDocument::new(tool.name.clone(), text);
            let namespace =
                if within.is_none() { tool.namespace.as_deref().and_then(|name| namespaces.get(name)) } else { None };
            match namespace {
                Some(namespace) => document.with_namespace_text(format!(
                    "{} {} {}",
                    namespace.name,
                    namespace.description.as_deref().unwrap_or(""),
                    namespace.instructions.as_deref().unwrap_or("")
                )),
                None => document,
            }
        })
        .collect();
    rank_documents(query, &documents, limit)
        .into_iter()
        .filter_map(|found| pool.iter().find(|tool| tool.name == found.name).copied())
        .collect()
}

fn tools_of<'a>(
    catalog: &'a DiscoveryCatalog,
    namespace: &DiscoveryNamespace,
) -> impl Iterator<Item = &'a DiscoveryTool> {
    let name = namespace.name.clone();
    catalog.tools.iter().filter(move |tool| tool.namespace.as_deref() == Some(name.as_str()))
}

/// A namespace's name and aliases.
fn names_of(namespace: &DiscoveryNamespace) -> impl Iterator<Item = &String> {
    std::iter::once(&namespace.name).chain(&namespace.aliases)
}

/// A name as models write it: lowercase, `.` and `/` as `__`, other characters invalid in identifiers as `_`,
/// without a leading `mcp__`. `GitHub`, `mcp__github` and `github` are one name; `github.get_me` is
/// `github__get_me`.
fn loose_name(name: &str) -> String {
    let spaced = js_trim(name).replace(['.', '/'], "__");
    let lower = to_codemode_identifier(&spaced).to_lowercase();
    lower.strip_prefix("mcp__").map(str::to_owned).unwrap_or(lower)
}

/// The namespaces `name` names, in any spelling (see [`loose_name`]), by their name or an alias.
fn find_namespaces<'a>(catalog: &'a DiscoveryCatalog, name: &str) -> Vec<&'a DiscoveryNamespace> {
    let wanted = loose_name(name);
    catalog.namespaces.iter().filter(|namespace| names_of(namespace).any(|alias| loose_name(alias) == wanted)).collect()
}

/// Tools a bare name may mean (`get_me` for `mcp__github__get_me`) are listed up to this many.
const MAX_NAME_MATCHES: usize = 5;

/// The tools `name` names: the tool it names by its full name in any spelling (`notes.list` for `notes__list`, the
/// tool `tools.notes.list()` calls); else every tool it names with its namespace in front (`billing.list_invoices`
/// for `list_invoices` in namespace `billing`); else tools whose name ends in `__<name>` (`get_me` for
/// `mcp__github__get_me`), so a spelling that fits several tools shows them all.
fn find_tools<'a>(catalog: &'a DiscoveryCatalog, name: &str) -> Vec<&'a DiscoveryTool> {
    let wanted = loose_name(name);
    let named: Vec<&DiscoveryTool> = catalog.tools.iter().filter(|tool| loose_name(&tool.name) == wanted).collect();
    if !named.is_empty() {
        return named;
    }
    let prefixed: Vec<&DiscoveryTool> = catalog
        .tools
        .iter()
        .filter(|tool| {
            tool.namespace
                .as_deref()
                .is_some_and(|namespace| wanted == format!("{}__{}", loose_name(namespace), loose_name(&tool.name)))
        })
        .collect();
    if !prefixed.is_empty() {
        return prefixed;
    }
    let suffix = format!("__{wanted}");
    catalog.tools.iter().filter(|tool| loose_name(&tool.name).ends_with(&suffix)).take(MAX_NAME_MATCHES).collect()
}

/// Results of an `api()` search unless it says `limit`.
const API_SEARCH_LIMIT: usize = 6;
/// Search results after this many are one line each.
const FULL_SEARCH_HITS: usize = 2;
/// A namespace whose signatures are longer than this many characters is shown as an index of its tool names.
const NAMESPACE_BUDGET: usize = 6000;
/// Namespace instructions longer than this are not shown in answers.
const INSTRUCTIONS_CHARS: usize = 400;

/// `String(value)` of a script argument.
fn js_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.as_f64().map_or_else(|| number.to_string(), js_number),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "null".into(),
        Value::Array(items) => items
            .iter()
            .map(|item| if item.is_null() { String::new() } else { js_string(item) })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// `api(...args)`: each argument is a namespace (its signatures, or an index of its tools when large), a tool by name
/// (its whole documentation), `{ query, namespace?, limit? }` (a search), `{ namespace }` (the namespace), or a string
/// that names nothing (a search for it). Names may be written in any spelling (see [`loose_name`]).
fn answer_api(catalog: &DiscoveryCatalog, args: &[Value]) -> String {
    let mut answer = Answer::new(catalog);
    for arg in args {
        if let Value::Object(object) = arg {
            let query = match object.get("query") {
                Some(Value::String(query)) => js_trim(query).to_owned(),
                _ => String::new(),
            };
            let namespace = object.get("namespace").and_then(Value::as_str);
            let limit = match object.get("limit").and_then(Value::as_f64) {
                Some(limit) if limit > 0.0 => limit.ceil().min(usize::MAX as f64) as usize,
                _ => API_SEARCH_LIMIT,
            };
            if !query.is_empty() {
                answer.search(&query, namespace, limit);
            } else if let Some(namespace) = namespace {
                answer.namespace(namespace);
            } else {
                answer.line("// api() takes tool and namespace names, { query, namespace?, limit? } and { namespace }");
            }
            continue;
        }
        let name = js_string(arg);
        let namespaces = find_namespaces(catalog, &name);
        if !namespaces.is_empty() {
            for namespace in namespaces {
                answer.namespace_view(namespace);
            }
            continue;
        }
        let tools = find_tools(catalog, &name);
        if tools.is_empty() {
            answer.line(&format!("// no namespace or tool named \"{name}\"; searching instead"));
            answer.search(&name, None, API_SEARCH_LIMIT);
        } else {
            answer.tools(&tools);
        }
    }
    answer.text()
}

/// How much of a tool a signature shows. `Summary`: the first sentence and short notes, outputs outlined. `Hit`: a
/// summary with the whole description when it is short, since models act on a search hit without asking for more.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Detail {
    Summary,
    Hit,
    Full,
}

/// A search hit's description up to this many characters is shown whole.
const HIT_DESCRIPTION_CHARS: usize = 600;

/// One `api()` answer: its blocks, the namespace headers already shown, and the named types it declares.
struct Answer<'a> {
    catalog: &'a DiscoveryCatalog,
    blocks: Vec<String>,
    headers: HashSet<String>,
    types: TypeWriter,
}

impl<'a> Answer<'a> {
    fn new(catalog: &'a DiscoveryCatalog) -> Self {
        Self { catalog, blocks: Vec::new(), headers: HashSet::new(), types: TypeWriter::default() }
    }

    fn line(&mut self, text: &str) {
        self.blocks.push(text.to_owned());
    }

    fn namespace(&mut self, name: &str) {
        let namespaces = find_namespaces(self.catalog, name);
        if namespaces.is_empty() {
            self.line(&format!("// no namespace named \"{name}\""));
        }
        for namespace in namespaces {
            self.namespace_view(namespace);
        }
    }

    /// A namespace: whole documentation when it fits the budget, else its signatures, else an index of its tools.
    fn namespace_view(&mut self, namespace: &DiscoveryNamespace) {
        if self.fitting(namespace, Detail::Full) || self.fitting(namespace, Detail::Summary) {
            return;
        }
        let tools: Vec<&DiscoveryTool> = tools_of(self.catalog, namespace).collect();
        let header = self.header(Some(&namespace.name));
        let prefix = format!("{}__", namespace.name);
        let names: Vec<&str> =
            tools.iter().map(|tool| tool.name.strip_prefix(prefix.as_str()).unwrap_or(&tool.name)).collect();
        // Spelled out, since models read `api("x", ...)` as a namespace followed by a tool, or by arguments.
        let called = if tools.iter().all(|tool| tool.name.starts_with(&prefix)) {
            format!(", called as tools.{}<name>(args)", to_codemode_identifier(&prefix))
        } else {
            String::new()
        };
        let examples: Vec<String> = names.iter().take(2).map(|name| quote(name)).collect();
        let lines = [
            header,
            format!(
                "// {} tools{called}. Signatures, several names at once: api({}); search: api({{ query: \"what you want to do\", namespace: \"{}\" }}).",
                tools.len(),
                examples.join(", "),
                namespace.name
            ),
            names.join(", "),
        ];
        self.blocks.push(lines.into_iter().filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n"));
    }

    /// Adds the namespace's tools at `detail` when they fit the budget; whether they did.
    fn fitting(&mut self, namespace: &DiscoveryNamespace, detail: Detail) -> bool {
        let mut types = self.types.clone();
        let shown = self.headers.contains(&namespace.name);
        let header = self.header(Some(&namespace.name));
        let tools: Vec<String> =
            tools_of(self.catalog, namespace).map(|tool| signature(tool, detail, &mut types)).collect();
        let text = std::iter::once(header).chain(tools).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n");
        if utf16_len(&text) > NAMESPACE_BUDGET {
            if !shown {
                self.headers.remove(&namespace.name);
            }
            return false;
        }
        self.types = types;
        self.blocks.push(text);
        true
    }

    /// Tools asked for by name, with their whole documentation, under their namespaces' headers.
    fn tools(&mut self, tools: &[&DiscoveryTool]) {
        let mut parts = Vec::new();
        for tool in tools {
            let header = self.header(tool.namespace.as_deref());
            let signature = signature(tool, Detail::Full, &mut self.types);
            parts.push([header, signature].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n"));
        }
        self.blocks.push(parts.join("\n"));
    }

    /// The best matches: the first few as signatures, the rest one line each. Within namespaces small enough to show
    /// whole, the namespaces with their whole documentation instead: as cheap, and a first sentence can leave out
    /// what a call must get right.
    fn search(&mut self, query: &str, namespace: Option<&str>, limit: usize) {
        let within = namespace.map(|namespace| find_namespaces(self.catalog, namespace));
        if let Some(within) = within.as_ref().filter(|within| !within.is_empty()) {
            let mut probe = Answer::new(self.catalog);
            if within.iter().all(|candidate| probe.fitting(candidate, Detail::Full)) {
                for candidate in within {
                    self.fitting(candidate, Detail::Full);
                }
                return;
            }
        }
        let place = namespace.map(|namespace| format!(" in {namespace}")).unwrap_or_default();
        let no_namespace = within.as_ref().is_some_and(|within| within.is_empty());
        let found = if no_namespace || query.is_empty() {
            Vec::new()
        } else {
            search_catalog(self.catalog, query, limit, within.as_deref())
        };
        if found.is_empty() {
            if no_namespace {
                self.line(&format!("// no namespace named \"{}\"", namespace.unwrap_or_default()));
            } else {
                self.line(&format!("// nothing matches \"{query}\"{place}"));
                self.unsearched(within.as_deref());
            }
            return;
        }
        let mut lines = vec![format!("// best matches for \"{query}\"{place}")];
        for (index, tool) in found.iter().enumerate() {
            if index < FULL_SEARCH_HITS {
                let header = self.header(tool.namespace.as_deref());
                if !header.is_empty() {
                    lines.push(header);
                }
                lines.push(signature(tool, Detail::Hit, &mut self.types));
            } else {
                lines.push(brief(tool));
            }
        }
        if found.len() > FULL_SEARCH_HITS {
            lines.push("// full signatures: api(\"<name>\")".into());
        }
        self.blocks.push(lines.join("\n"));
        self.unsearched(within.as_deref());
    }

    /// The connecting namespaces a search could not search, among `within` or all.
    fn unsearched(&mut self, within: Option<&[&DiscoveryNamespace]>) {
        let all: Vec<&DiscoveryNamespace> = self.catalog.namespaces.iter().collect();
        let connecting: Vec<&str> = within
            .unwrap_or(&all)
            .iter()
            .filter(|namespace| is_connecting(namespace, tools_of(self.catalog, namespace).count()))
            .map(|namespace| namespace.name.as_str())
            .collect();
        if connecting.is_empty() {
            return;
        }
        self.line(&format!(
            "// not searched, still connecting: {}; look again in a later script, or call a tool by name",
            connecting.join(", ")
        ));
    }

    /// `// <namespace>` and its instructions, the first time the answer mentions the namespace; else empty. Long
    /// instructions are left to `describeNamespace()`.
    fn header(&mut self, name: Option<&str>) -> String {
        let Some(name) = name else { return String::new() };
        if !self.headers.insert(name.to_owned()) {
            return String::new();
        }
        let namespace = self.catalog.namespaces.iter().find(|candidate| candidate.name == name);
        let connecting =
            namespace.is_some_and(|namespace| is_connecting(namespace, tools_of(self.catalog, namespace).count()));
        let title = if connecting { format!("// {name} ({PENDING_NOTE})") } else { format!("// {name}") };
        let text = namespace.and_then(|namespace| namespace.instructions.as_deref()).map(collapse_spaces);
        match text {
            None => title,
            Some(text) if text.is_empty() => title,
            Some(text) if utf16_len(&text) > INSTRUCTIONS_CHARS => {
                format!("{title} (instructions: describeNamespace(\"{name}\"))")
            }
            Some(text) => format!("{title}\n// {}", comment(&text)),
        }
    }

    fn text(self) -> String {
        let mut parts = self.types.declarations();
        parts.extend(self.blocks);
        parts.join("\n\n")
    }
}

/// A tool as `api()` shows it: its description as comments, then `tools.<id>(args: T): Promise<R>;`. A summary shows
/// the description's first sentence, marked `…` when there is more, and outputs two levels deep; a hit shows a short
/// description whole.
fn signature(tool: &DiscoveryTool, detail: Detail, types: &mut TypeWriter) -> String {
    let description = tool.description.as_deref().map(js_trim).unwrap_or("");
    let first = first_sentence(description);
    let whole = detail == Detail::Full || (detail == Detail::Hit && utf16_len(description) <= HIT_DESCRIPTION_CHARS);
    let lines: Vec<String> = if whole {
        description.split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned()).collect()
    } else if first.len() < description.len() {
        vec![format!("{first} …")]
    } else {
        vec![first.to_owned()]
    };
    let type_detail = if detail == Detail::Full { Detail::Full } else { Detail::Summary };
    let input = tool
        .input_schema
        .as_ref()
        .map_or_else(|| "unknown".into(), |schema| types.render(schema, type_detail, Role::Input));
    let output = tool
        .output_schema
        .as_ref()
        .map_or_else(|| "unknown".into(), |schema| types.render(schema, type_detail, Role::Output));
    let mut out: Vec<String> =
        lines.iter().filter(|line| !js_trim(line).is_empty()).map(|line| format!("// {}", comment(line))).collect();
    out.push(format!("tools.{}(args: {input}): Promise<{output}>;", to_codemode_identifier(&tool.name)));
    out.join("\n")
}

/// A search hit past the first few: `name(a, b?) — summary`.
fn brief(tool: &DiscoveryTool) -> String {
    let schema = tool.input_schema.as_ref().and_then(Value::as_object);
    let required: Vec<&str> = match schema.and_then(|schema| schema.get("required")) {
        Some(Value::Array(names)) => names.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    let params: Vec<String> = schema
        .and_then(|schema| schema.get("properties"))
        .and_then(Value::as_object)
        .map(|properties| {
            properties
                .keys()
                .map(|name| if required.contains(&name.as_str()) { name.clone() } else { format!("{name}?") })
                .collect()
        })
        .unwrap_or_default();
    let description = tool.description.as_deref().map(js_trim).unwrap_or("");
    format!("{}({}) — {}", to_codemode_identifier(&tool.name), params.join(", "), first_sentence(description))
}

/// The first sentence: up to the first period followed by whitespace, or the first line. "e.g." does not end it.
fn first_sentence(text: &str) -> &str {
    let mut chars = text.char_indices().peekable();
    let mut end = 0;
    while let Some((index, c)) = chars.next() {
        let next = chars.peek().map(|(_, next)| *next);
        let continues = match c {
            '\n' => false,
            '.' => next.is_some_and(|next| !is_js_space(next)),
            _ => true,
        };
        if !continues {
            if c == '.' {
                end = index + 1;
            }
            break;
        }
        end = index + c.len_utf8();
    }
    js_trim(&text[..end])
}

/// Text that cannot end a comment it is put in.
fn comment(text: &str) -> String {
    text.replace("*/", "*\\/")
}

/// Characters of a parameter note in a summary.
const NOTE_CHARS: usize = 120;
/// Levels of an output type a summary shows before `{…}`.
const OUTLINE_DEPTH: usize = 2;
/// Local `$ref` expansions per rendered schema, so shared definitions cannot blow up the output.
const MAX_REF_EXPANSIONS: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Input,
    Output,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Notes {
    Whole,
    Short,
    None,
}

/// A titled type declared in an answer: the schema it was drawn from, its notes, and its text.
#[derive(Clone)]
struct NamedType {
    /// The schema by identity; `None` for a schema built while rendering, which no later use can be.
    schema: Option<*const Value>,
    notes: Notes,
    text: String,
}

/// Renders schemas as one-line TypeScript types for one answer. A nested object schema with a `title` is declared
/// once per answer as `type <Title> = {...}` and named where it is used; a different schema under a title already
/// declared is written out.
#[derive(Clone, Default)]
struct TypeWriter {
    /// Titled types declared so far, in the order they were declared.
    named: Vec<(String, NamedType)>,
}

struct RenderContext<'a> {
    root: &'a Value,
    /// References being expanded on the current path, to stop at recursive types.
    resolving: HashSet<String>,
    expansions: usize,
    notes: Notes,
    /// Object levels shown before `{…}`; `None` for all.
    depth_limit: Option<usize>,
}

impl TypeWriter {
    fn declarations(&self) -> Vec<String> {
        self.named.iter().map(|(name, named)| format!("type {name} = {};", named.text)).collect()
    }

    /// Inputs show parameter notes; outputs show field notes only in full, and summaries outline them.
    fn render(&mut self, schema: &Value, detail: Detail, role: Role) -> String {
        let full = detail == Detail::Full;
        let notes = match (role, full) {
            (_, true) => Notes::Whole,
            (Role::Input, false) => Notes::Short,
            (Role::Output, false) => Notes::None,
        };
        let depth_limit = (role == Role::Output && !full).then_some(OUTLINE_DEPTH);
        let mut context = RenderContext { root: schema, resolving: HashSet::new(), expansions: 0, notes, depth_limit };
        self.type_of(Some(schema), true, 0, &mut context)
    }

    /// `owned`: `schema` is the caller's own value, whose identity a titled declaration may remember.
    fn type_of(
        &mut self,
        schema: Option<&Value>,
        owned: bool,
        depth: usize,
        context: &mut RenderContext<'_>,
    ) -> String {
        let schema = match schema {
            None | Some(Value::Bool(true)) => return "unknown".into(),
            Some(Value::Bool(false)) => return "never".into(),
            Some(schema) => schema,
        };
        let Some(object) = schema.as_object() else { return "unknown".into() };
        if let Some(Value::String(reference)) = object.get("$ref") {
            return self.reference(reference, depth, context);
        }
        if let Some(value) = object.get("const") {
            return js_stringify(value);
        }
        if let Some(Value::Array(values)) = object.get("enum") {
            return union(values.iter().map(js_stringify).collect());
        }
        let variants = match (object.get("anyOf"), object.get("oneOf")) {
            (Some(Value::Array(variants)), _) => Some(variants),
            (_, Some(Value::Array(variants))) => Some(variants),
            _ => None,
        };
        if let Some(variants) = variants {
            return union(variants.iter().map(|variant| self.type_of(Some(variant), owned, depth, context)).collect());
        }
        if let Some(Value::Array(parts)) = object.get("allOf") {
            let parts: Vec<String> = parts
                .iter()
                .map(|part| self.type_of(Some(part), owned, depth, context))
                .filter(|part| part != "unknown")
                .collect();
            if parts.is_empty() {
                return "unknown".into();
            }
            return parts
                .iter()
                .map(|part| if part.contains(" | ") { format!("({part})") } else { part.clone() })
                .collect::<Vec<_>>()
                .join(" & ");
        }
        match object.get("type") {
            Some(Value::Array(types)) => {
                let rendered = types
                    .iter()
                    .map(|entry| {
                        let mut copy = object.clone();
                        copy.insert("type".into(), entry.clone());
                        self.type_of(Some(&Value::Object(copy)), false, depth, context)
                    })
                    .collect();
                union(rendered)
            }
            Some(Value::String(kind)) => match kind.as_str() {
                "string" => "string".into(),
                "number" | "integer" => "number".into(),
                "boolean" => "boolean".into(),
                "null" => "null".into(),
                "array" => {
                    let items = object.get("items").filter(|items| !items.is_array());
                    let item = self.type_of(items, owned, depth, context);
                    if is_compound(&item) { format!("({item})[]") } else { format!("{item}[]") }
                }
                "object" => self.object(schema, owned, depth, context),
                _ => "unknown".into(),
            },
            None => {
                if object.get("properties").is_some_and(Value::is_object) || object.contains_key("additionalProperties")
                {
                    return self.object(schema, owned, depth, context);
                }
                if object.contains_key("items") {
                    let mut copy = object.clone();
                    copy.insert("type".into(), json!("array"));
                    return self.type_of(Some(&Value::Object(copy)), false, depth, context);
                }
                "unknown".into()
            }
            Some(_) => "unknown".into(),
        }
    }

    fn reference(&mut self, reference: &str, depth: usize, context: &mut RenderContext<'_>) -> String {
        if context.resolving.contains(reference) || context.expansions >= MAX_REF_EXPANSIONS {
            return "unknown".into();
        }
        let root = context.root;
        let Some(target) = resolve_schema_ref(reference, root) else { return "unknown".into() };
        context.expansions += 1;
        context.resolving.insert(reference.to_owned());
        let rendered = self.type_of(Some(target), true, depth, context);
        context.resolving.remove(reference);
        rendered
    }

    fn object(&mut self, schema: &Value, owned: bool, depth: usize, context: &mut RenderContext<'_>) -> String {
        let Some(object) = schema.as_object() else { return "unknown".into() };
        let properties = object.get("properties").and_then(Value::as_object);
        let Some(properties) = properties.filter(|properties| !properties.is_empty()) else {
            let additional = object.get("additionalProperties");
            if let Some(additional) = additional.filter(|additional| additional.is_object()) {
                return format!("Record<string, {}>", self.type_of(Some(additional), owned, depth + 1, context));
            }
            return if properties.is_some() && additional != Some(&Value::Bool(true)) { "{}" } else { "object" }.into();
        };
        if context.depth_limit.is_some_and(|limit| depth >= limit) {
            return "{…}".into();
        }
        // A titled type is declared once, drawn whole; an outline cuts it at a depth that depends on where it is used,
        // and a use with other notes than its declaration's is written out, so no use shows another's detail.
        let title = object
            .get("title")
            .and_then(Value::as_str)
            .filter(|title| depth > 0 && context.depth_limit.is_none() && is_identifier(title))
            .map(str::to_owned);
        let identity = owned.then_some(schema as *const Value);
        let declared = title
            .as_ref()
            .and_then(|title| self.named.iter().find(|(name, _)| name == title))
            .map(|(_, named)| named.clone());
        if let (Some(title), Some(declared)) = (&title, &declared)
            && identity.is_some()
            && declared.schema == identity
            && declared.notes == context.notes
        {
            return title.clone();
        }
        let required: Vec<&str> = match object.get("required") {
            Some(Value::Array(names)) => names.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        let members: Vec<String> = properties
            .iter()
            .map(|(name, property)| {
                let key = if is_identifier(name) { name.clone() } else { quote(name) };
                let optional = if required.contains(&name.as_str()) { "" } else { "?" };
                let rendered = self.type_of(Some(property), owned, depth + 1, context);
                format!("{key}{optional}: {rendered}{}", note(property, context.notes))
            })
            .collect();
        let text = format!("{{ {} }}", members.join("; "));
        let Some(title) = title else { return text };
        if declared.is_some() {
            return text;
        }
        self.named.push((title.clone(), NamedType { schema: identity, notes: context.notes, text }));
        title
    }
}

/// A property's description as ` /* note */`, cut to [`NOTE_CHARS`] in summaries.
fn note(property: &Value, notes: Notes) -> String {
    if notes == Notes::None {
        return String::new();
    }
    let Some(Value::String(description)) = property.get("description") else { return String::new() };
    let collapsed = collapse_spaces(description);
    let mut text = collapsed.strip_suffix('.').unwrap_or(&collapsed).to_owned();
    if text.is_empty() {
        return String::new();
    }
    if notes == Notes::Short && utf16_len(&text) > NOTE_CHARS {
        text = format!("{}…", utf16_slice(&text, 0, NOTE_CHARS - 1).trim_end_matches(is_js_space));
    }
    format!(" /* {} */", comment(&text))
}

/// Whether a rendered type is a union or intersection at its top level, outside brackets and string literals.
fn is_compound(rendered: &str) -> bool {
    let mut depth = 0i32;
    let mut chars = rendered.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                while let Some(inner) = chars.next() {
                    match inner {
                        '\\' => {
                            chars.next();
                        }
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '{' | '(' | '[' | '<' => depth += 1,
            '}' | ')' | ']' | '>' => depth -= 1,
            '|' | '&' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

fn union(types: Vec<String>) -> String {
    let mut unique: Vec<String> = Vec::new();
    for entry in types {
        if !unique.contains(&entry) {
            unique.push(entry);
        }
    }
    if unique.iter().any(|entry| entry == "unknown") {
        return "unknown".into();
    }
    if unique.is_empty() { "never".into() } else { unique.join(" | ") }
}

/// Whether `query` names the namespace: its name or one of its aliases, as written or as the same script identifier
/// (`dev-radius` and `dev_radius` are both `dev_radius`).
pub fn is_namespace_name(namespace: &crate::host::ToolNamespace, query: &str) -> bool {
    let query_id = to_codemode_identifier(query);
    let names = std::iter::once(&namespace.name).chain(&namespace.aliases);
    names.into_iter().any(|name| name == query || to_codemode_identifier(name) == query_id)
}

/// Spread arguments as a list; a missing argument list is empty.
pub(crate) fn spread_args(args: Option<Value>) -> Vec<Value> {
    match args {
        Some(Value::Array(items)) => items,
        Some(other) => vec![other],
        None => Vec::new(),
    }
}

/// The discovery globals of a script over the catalog `build` makes, built on the first call so scripts that look
/// nothing up do not pay for it.
pub(crate) fn discovery_globals(
    build: impl Fn() -> DiscoveryCatalog + Send + Sync + 'static,
) -> Vec<crate::sandbox::SandboxFunction> {
    let catalog = std::sync::Arc::new(std::sync::OnceLock::new());
    let build = std::sync::Arc::new(build);
    DISCOVERY_GLOBALS
        .iter()
        .map(|name| {
            let (catalog, build) = (catalog.clone(), build.clone());
            crate::sandbox::SandboxFunction::new(*name, move |args, _| {
                let catalog = catalog.get_or_init(|| build());
                let result = discover(catalog, name, &spread_args(args));
                async move { result }
            })
            .with_spread()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_first_sentences() {
        assert_eq!(first_sentence("Run it. Then more."), "Run it.");
        assert_eq!(first_sentence("Use e.g., this. Next"), "Use e.g., this.");
        assert_eq!(first_sentence("Use e.g. this"), "Use e.g.");
        assert_eq!(first_sentence("One line\nTwo"), "One line");
        assert_eq!(first_sentence("No period"), "No period");
        assert_eq!(first_sentence("Ends."), "Ends.");
        assert_eq!(first_sentence(""), "");
    }

    #[test]
    fn spots_compound_types() {
        assert!(is_compound("string | number"));
        assert!(!is_compound("{ a: string | number }"));
        assert!(!is_compound("\"a|b\""));
        assert!(is_compound("A & B"));
    }

    #[test]
    fn loosens_names_like_models_write_them() {
        assert_eq!(loose_name("mcp__GitHub"), "github");
        assert_eq!(loose_name(" github.get_me "), "github__get_me");
        assert_eq!(loose_name("dev-radius/search"), "dev_radius__search");
    }
}
