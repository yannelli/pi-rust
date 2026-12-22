//! What the model reads about code mode (upstream `codemode/describe.ts`): the tool's fixed description (the script
//! environment and `api()`, which looks up APIs), and the `codemode` prompt section, which says what the tools the
//! model is offered resolve to in scripts and lists the namespaces of the other tools scripts can call, one line each,
//! and the names of the other tools, with declarations only within a token budget (none by default). Every
//! configured namespace, and every namespace the extensions declare, is listed whether or not it has tools yet, so the
//! section stays the same when deferred tools come and go (an MCP server connecting); a pending one is listed as
//! connecting while none of its tools are there. The tool's description never changes.

use std::sync::Arc;

use pi_codemode::js::utf16_len;
use pi_codemode::{
    CODEMODE_DESCRIPTION, DiscoveryCatalog, DiscoveryNamespace, DiscoveryTool, ToolDeclaration, offered_tools_line,
    render_tool_sample,
};
use serde_json::{Value, json};

use super::models::{CODEMODE_INTERNAL_PREFIX, MODELS_DESCRIPTION};
use crate::harness::namespaces::{declared_namespaces, pending_namespaces};
use crate::harness::{Agent, Extension, ToolRegistration};

/// A group of tools named by a common prefix, such as an MCP server's `mcp__github__`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodemodeNamespace {
    pub name: String,
    pub description: Option<String>,
    pub instructions: Option<String>,
    /// Tool names starting with it belong to the namespace; the longest matching prefix wins.
    pub prefix: String,
}

impl CodemodeNamespace {
    pub fn new(name: impl Into<String>, prefix: impl Into<String>) -> Self {
        Self { name: name.into(), prefix: prefix.into(), ..Self::default() }
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn with_instructions(mut self, instructions: impl Into<String>) -> Self {
        self.instructions = Some(instructions.into());
        self
    }
}

/// Default token budget of the tool declarations in the `codemode` section: none, so the section lists namespaces
/// and tool names, and scripts look up APIs with `api()`.
pub const DEFAULT_CODEMODE_INLINE_BUDGET: usize = 0;

/// The code mode tool's description: the script environment and its globals, the same for every conversation.
pub fn codemode_description(models: bool) -> String {
    if models { format!("{CODEMODE_DESCRIPTION}\n\n{}", *MODELS_DESCRIPTION) } else { CODEMODE_DESCRIPTION.to_owned() }
}

/// What a script sees of a tool: its declaration. Tools without an output schema resolve to their text output.
pub(super) fn declaration_of(tool: &ToolRegistration) -> ToolDeclaration {
    ToolDeclaration {
        name: tool.name().to_owned(),
        description: Some(tool.tool.description.clone()),
        input_schema: Some(tool.tool.parameters.clone()),
        output_schema: Some(tool.structured_output_schema.clone().unwrap_or_else(|| json!({ "type": "string" }))),
        signature: None,
    }
}

/// `toolSample` of a tool: its description and TypeScript declaration.
pub(super) fn sample_of(tool: &ToolRegistration) -> String {
    render_tool_sample(&declaration_of(tool), None)
}

/// The namespace of a tool: the one with the longest prefix its name starts with.
pub(super) fn namespace_of<'a>(name: &str, namespaces: &'a [CodemodeNamespace]) -> Option<&'a CodemodeNamespace> {
    let mut found: Option<&CodemodeNamespace> = None;
    for namespace in namespaces {
        let longer = found.is_none_or(|found| utf16_len(&namespace.prefix) > utf16_len(&found.prefix));
        if name.starts_with(&namespace.prefix) && longer {
            found = Some(namespace);
        }
    }
    found
}

fn discovery_tool(tool: &ToolRegistration, namespaces: &[CodemodeNamespace]) -> DiscoveryTool {
    let declaration = declaration_of(tool);
    DiscoveryTool {
        name: declaration.name,
        description: declaration.description,
        input_schema: declaration.input_schema,
        output_schema: declaration.output_schema,
        namespace: namespace_of(tool.name(), namespaces).map(|namespace| namespace.name.clone()),
    }
}

/// The configured namespaces, then those the extensions declare (`Extension::namespaces`) under other names, whose
/// tools are named `<name>__<tool>`.
pub(super) fn listed_namespaces(
    configured: &[CodemodeNamespace],
    extensions: &[Arc<Extension>],
) -> Vec<CodemodeNamespace> {
    let mut listed = configured.to_vec();
    for namespace in declared_namespaces(extensions) {
        if !listed.iter().any(|known| known.name == namespace.name) {
            listed.push(CodemodeNamespace {
                prefix: format!("{}__", namespace.name),
                name: namespace.name,
                description: Some(namespace.description),
                instructions: namespace.instructions,
            });
        }
    }
    listed
}

/// The namespaces as the discovery globals and the section list them, the first of each name; those named in
/// `pending` may still get tools.
fn discovery_namespaces(namespaces: &[CodemodeNamespace], pending: &[String]) -> Vec<DiscoveryNamespace> {
    let mut declared: Vec<DiscoveryNamespace> = Vec::new();
    for namespace in namespaces {
        if declared.iter().any(|known| known.name == namespace.name) {
            continue;
        }
        declared.push(DiscoveryNamespace {
            name: namespace.name.clone(),
            description: namespace.description.clone(),
            instructions: namespace.instructions.clone(),
            aliases: Vec::new(),
            pending: pending.contains(&namespace.name),
        });
    }
    declared
}

/// What `api()` and the other discovery globals answer from for `agent`: the tools its scripts can call, each in
/// its namespace, and the configured namespaces and those its extensions declare. A subagent tool can hand a child
/// `discover(&discovery_catalog(agent, namespaces), "api", names)` so it starts with the APIs its task needs.
pub fn discovery_catalog(agent: &Agent, namespaces: &[CodemodeNamespace]) -> DiscoveryCatalog {
    let namespaces = listed_namespaces(namespaces, &agent.extensions);
    DiscoveryCatalog {
        tools: agent
            .callable
            .iter()
            .filter(|tool| !tool.name().starts_with(CODEMODE_INTERNAL_PREFIX))
            .map(|tool| discovery_tool(tool, &namespaces))
            .collect(),
        namespaces: discovery_namespaces(&namespaces, &pending_namespaces(&agent.extensions)),
    }
}

/// The `codemode` section: what the `offered` tools (offered to the model, callable by scripts too) resolve to in
/// scripts when that is not their text, which their declarations do not say; then the names of the `tools` scripts
/// can call that have no namespace, then every configured namespace and every namespace the `extensions` declare, by
/// name, one line each with its description, and tool declarations as far as `budget` allows (see `codemode_section`
/// of pi-codemode). `None` without any of them.
pub fn codemode_section(
    tools: &[Arc<ToolRegistration>],
    namespaces: &[CodemodeNamespace],
    extensions: &[Arc<Extension>],
    budget: usize,
    offered: &[Arc<ToolRegistration>],
) -> Option<String> {
    let schemas: Vec<(String, Value)> = offered
        .iter()
        .map(|tool| {
            let output = tool.structured_output_schema.clone().unwrap_or_else(|| json!({ "type": "string" }));
            (tool.name().to_owned(), output)
        })
        .collect();
    let line = offered_tools_line(schemas.iter().map(|(name, schema)| (name.as_str(), Some(schema))));
    let namespaces = listed_namespaces(namespaces, extensions);
    let catalog = DiscoveryCatalog {
        tools: tools.iter().map(|tool| discovery_tool(tool, &namespaces)).collect(),
        namespaces: discovery_namespaces(&namespaces, &pending_namespaces(extensions)),
    };
    let section = pi_codemode::codemode_section(&catalog, budget, &Default::default());
    let parts: Vec<String> = line.into_iter().chain(section).collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}
