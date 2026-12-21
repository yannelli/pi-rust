//! The model-facing `codemode` description, the `codemode` prompt section, and how the tool presents the
//! session's loadout (upstream `extensions/codemode/tool.ts`).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::declarations::{ToolDeclaration, describe_tool_output};
use crate::discovery::{CODEMODE_DESCRIPTION, DiscoveryCatalog, DiscoveryNamespace, DiscoveryTool, codemode_section};
use crate::host::{CodemodeToolInfo, ToolExposure, ToolNamespace};
use crate::identifier::to_codemode_identifier;
use crate::js::js_trim;

pub const CODEMODE_TOOL_NAME: &str = "codemode";
/// Default token budget for tool declarations in the `codemode` section (`codemode.inlineBudget`): none, so the
/// section lists namespaces and tool names, and scripts look up APIs with `api()`.
pub const DEFAULT_CODEMODE_INLINE_BUDGET: usize = 0;

pub const CODEMODE_PROMPT_SNIPPET: &str = "Run JavaScript that calls other tools";
pub const CODEMODE_PROMPT_GUIDELINES: [&str; 1] = [
    "Use codemode to batch independent tool calls (Promise.allSettled), chain them, or filter large output, instead of many separate calls.",
];

/// How the tool presents the loadout while active (the `codemode.mode` setting).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodemodeMode {
    /// Declared tools stay declared; the descriptions of those that resolve to a value say how scripts call them.
    #[default]
    On,
    /// Active direct tools are hidden from the model and listed in the `codemode` section.
    Only,
}

/// The tool's description: [`CODEMODE_DESCRIPTION`], the `models` line when scripts have it, and the reference to
/// read when a script does not work as described. The same in every session.
pub fn describe_scripts(models: bool, docs_path: &str) -> String {
    let reference = format!("When a script does not work as described: {docs_path}.");
    if models {
        format!(
            "{CODEMODE_DESCRIPTION}\n`models`: classifiers and image generation, described in the same file. {reference}"
        )
    } else {
        format!("{CODEMODE_DESCRIPTION}\n{reference}")
    }
}

/// What a script sees of a tool: its description followed by its prompt guidelines, which the system prompt only
/// has for declared tools. Tools without an output schema resolve to their text output.
pub fn to_codemode_declaration(tool: &CodemodeToolInfo, guidelines: &[String]) -> ToolDeclaration {
    let bullets: Vec<String> = guidelines
        .iter()
        .map(|line| js_trim(line))
        .filter(|line| !line.is_empty())
        .map(|line| format!("- {line}"))
        .collect();
    let description = if bullets.is_empty() {
        tool.description.clone()
    } else {
        format!("{}\n\n{}", js_trim(&tool.description), bullets.join("\n"))
    };
    ToolDeclaration {
        name: tool.name.clone(),
        description: Some(description),
        input_schema: Some(tool.parameters.clone()),
        output_schema: Some(tool.output_schema.clone().unwrap_or_else(|| json!({ "type": "string" }))),
        signature: None,
    }
}

/// A tool of a [`DiscoveryCatalog`]: its declaration with its prompt guidelines, in its namespace.
pub fn to_discovery_tool(tool: &CodemodeToolInfo) -> DiscoveryTool {
    let declaration = to_codemode_declaration(tool, &tool.prompt_guidelines);
    DiscoveryTool {
        name: declaration.name,
        description: declaration.description,
        input_schema: declaration.input_schema,
        output_schema: declaration.output_schema,
        namespace: tool.namespace.as_ref().map(|namespace| namespace.name.clone()),
    }
}

/// What `api()` and the other discovery globals answer from: the given tools in their namespaces, and those
/// namespaces (the first of each name).
pub fn discovery_catalog(tools: &[CodemodeToolInfo]) -> DiscoveryCatalog {
    let mut namespaces: Vec<DiscoveryNamespace> = Vec::new();
    for namespace in tools.iter().filter_map(|tool| tool.namespace.as_ref()) {
        if !namespaces.iter().any(|known| known.name == namespace.name) {
            namespaces.push(namespace.into());
        }
    }
    DiscoveryCatalog { tools: tools.iter().map(to_discovery_tool).collect(), namespaces }
}

/// Tools a script may call: every given tool except the codemode tool itself.
pub fn codemode_callable_tools(tools: &[CodemodeToolInfo]) -> Vec<CodemodeToolInfo> {
    tools.iter().filter(|tool| tool.name != CODEMODE_TOOL_NAME).cloned().collect()
}

/// The `codemode` prompt section: the namespaces of the tools scripts can call, one line each, and the names of the
/// other tools, with declarations within `budget` (estimated tokens). It lists the tools without `direct` exposure;
/// with mode `only` also the active `direct` tools, with their declarations whatever the budget, since requests
/// leave those out. Deferred tools are not named, but their namespaces are listed. Listed tools carry their prompt
/// guidelines. Listing by exposure, not by the active set, keeps the section unchanged when `tool_search` loads a
/// tool. `pending` namespaces are listed too, as connecting while none of their tools are listed.
pub fn create_codemode_section(
    tools: &[(CodemodeToolInfo, ToolExposure)],
    pending: &[ToolNamespace],
    active: &HashSet<String>,
    mode: CodemodeMode,
    budget: usize,
) -> Option<String> {
    let hidden = |tool: &CodemodeToolInfo, exposure: ToolExposure| {
        mode == CodemodeMode::Only && exposure == ToolExposure::Direct && active.contains(&tool.name)
    };
    let listed: Vec<&(CodemodeToolInfo, ToolExposure)> = tools
        .iter()
        .filter(|(tool, exposure)| {
            tool.name != CODEMODE_TOOL_NAME
                && (matches!(exposure, ToolExposure::Codemode | ToolExposure::Deferred) || hidden(tool, *exposure))
        })
        .collect();
    let mut namespaces: Vec<DiscoveryNamespace> = Vec::new();
    for namespace in listed.iter().filter_map(|(tool, _)| tool.namespace.as_ref()) {
        match namespaces.iter_mut().find(|known| known.name == namespace.name) {
            // A later tool's namespace of the same name replaces the earlier, as a Map built from them holds it.
            Some(known) => *known = namespace.into(),
            None => namespaces.push(namespace.into()),
        }
    }
    for namespace in pending {
        match namespaces.iter_mut().find(|known| known.name == namespace.name) {
            Some(known) => known.pending = true,
            None => namespaces.push(DiscoveryNamespace { pending: true, ..namespace.into() }),
        }
    }
    let catalog = DiscoveryCatalog {
        tools: listed
            .iter()
            .filter(|(_, exposure)| *exposure != ToolExposure::Deferred)
            .map(|(tool, _)| to_discovery_tool(tool))
            .collect(),
        namespaces,
    };
    let inline: HashSet<String> =
        listed.iter().filter(|(tool, exposure)| hidden(tool, *exposure)).map(|(tool, _)| tool.name.clone()).collect();
    codemode_section(&catalog, budget, &inline)
}

/// A declared tool's description followed by how scripts call it and what the call resolves to, or `None` for a
/// tool that resolves to its text, which the codemode tool's description says is the default.
pub fn describe_script_call(tool: &CodemodeToolInfo) -> Option<String> {
    let declaration = to_codemode_declaration(tool, &[]);
    let output = describe_tool_output(&tool.name, declaration.output_schema.as_ref())?;
    Some(format!(
        "{}\n\nCodemode: `tools.{}(args)` resolves to {output}.",
        js_trim(&tool.description),
        to_codemode_identifier(&tool.name),
    ))
}

/// What the model's direct call of a tool only scripts reach gets: models make it, since the `codemode` section
/// names those tools, and "Tool X not found" leaves them retrying blind. `None` for a declared tool or one scripts
/// cannot call either.
pub fn direct_call_error(name: &str, declared: &[String], callable: &[String]) -> Option<String> {
    if declared.iter().any(|tool| tool == name) || !callable.iter().any(|tool| tool == name) {
        return None;
    }
    Some(format!(
        "Tool {name} is not available as a direct tool call: call it from a {CODEMODE_TOOL_NAME} script, as `await tools.{}(args)`",
        to_codemode_identifier(name)
    ))
}
