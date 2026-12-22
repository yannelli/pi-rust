//! The `codemode` tool as an [`AgentTool`]: the model writes JavaScript that calls other tools
//! through the [`CodemodeHost`], and only the script's output reaches the model.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use pi_agent::{
    AgentTool, AgentToolResult, ExecuteToolOptions, ToolContext, ToolLoadout, ToolLoadoutChanges, ToolReach,
    ToolUpdateCallback,
};
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use crate::description::{
    CODEMODE_PROMPT_GUIDELINES, CODEMODE_PROMPT_SNIPPET, CODEMODE_TOOL_NAME, create_codemode_section, describe_scripts,
    direct_call_error,
};
use crate::execute::{CodemodeToolOutput, execute_codemode};
use crate::host::{CodemodeHost, CodemodeModels, CodemodeToolInfo, NestedToolOutcome, ToolExposure};
use crate::loadout::{CodemodeToolOptions, prepare_codemode_loadout};
use crate::source::CODEMODE_SOURCE_GRAMMAR;
use crate::store::CodemodeStoreEntryData;

/// [`direct_call_error`] of a loadout: a tool scripts can call that the model is not offered.
pub fn loadout_direct_call_error(name: &str, loadout: &ToolLoadout) -> Option<String> {
    let names = |tools: &[pi_agent::SharedTool]| tools.iter().map(|tool| tool.name().to_owned()).collect::<Vec<_>>();
    direct_call_error(name, &names(&loadout.declared), &names(&loadout.callable))
}

/// Scripts must not start other scripts, so the tool is offered to the model only.
pub const CODEMODE_TOOL_EXPOSURE: ToolExposure = ToolExposure::ModelOnly;

/// JSON Schema of the `codemode` arguments.
pub fn codemode_schema() -> Value {
    json!({
        "type": "object",
        "properties": { "code": { "type": "string", "description": "Raw JavaScript source." } },
        "required": ["code"],
    })
}

/// Capable models write the script as raw text instead of a JSON-escaped string.
pub fn codemode_constrained_sampling() -> Value {
    json!({ "type": "grammar", "variants": { "openai_lark": CODEMODE_SOURCE_GRAMMAR } })
}

/// Script globals that list or look up tools and namespaces, which the script may then call by any name.
const DISCOVERY_GLOBALS: [&str; 4] = ["searchTools", "describeNamespace", "describeTool", "ALL_TOOLS"];

fn is_word_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

/// Whether `code` calls `api(...)`: the word `api` followed by `(`, white space between allowed.
fn calls_api(code: &str) -> bool {
    code.match_indices("api").any(|(start, _)| {
        !code[..start].chars().next_back().is_some_and(is_word_char) && code[start + 3..].trim_start().starts_with('(')
    })
}

/// The words of `code` with dotted chains joined by `__`, as the sandbox resolves them: `tools.mcp . docs.x`
/// is `tools__mcp__docs__x` (upstream `/\w+(?:\s*\.\s*\w+)*/g`).
fn dotted_words(code: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut rest = code;
    while let Some(start) = rest.find(is_word_char) {
        rest = &rest[start..];
        let mut chain = String::new();
        loop {
            let end = rest.find(|character| !is_word_char(character)).unwrap_or(rest.len());
            chain.push_str(&rest[..end]);
            rest = &rest[end..];
            let Some(after_dot) = rest.trim_start().strip_prefix('.') else { break };
            let next = after_dot.trim_start();
            if !next.starts_with(is_word_char) {
                break;
            }
            chain.push_str("__");
            rest = next;
        }
        words.push(chain);
    }
    words
}

/// The tools a script may call (`AgentTool::reaches_tools`): every tool when it uses a discovery
/// global (`api()`, `searchTools`, `describeNamespace`, `describeTool`, `ALL_TOOLS`), else the words of
/// its source with dotted chains joined by `__`, so `tools.mcp__docs__search`, `tools.mcp.docs.search`
/// and `tools["mcp__docs__" + name]` all name the `mcp__docs` namespace.
pub fn codemode_script_reach(code: Option<&Value>) -> ToolReach {
    let Some(code) = code.and_then(Value::as_str) else { return ToolReach::Words(Vec::new()) };
    let names_global = calls_api(code)
        || DISCOVERY_GLOBALS.iter().any(|global| {
            code.match_indices(global).any(|(start, _)| {
                !code[..start].chars().next_back().is_some_and(is_word_char)
                    && !code[start + global.len()..].chars().next().is_some_and(is_word_char)
            })
        });
    if names_global {
        return ToolReach::All;
    }
    ToolReach::Words(dotted_words(code))
}

pub struct CodemodeTool {
    host: Arc<dyn CodemodeHost>,
    options: CodemodeToolOptions,
    description: String,
    /// The direct tools active when the last `codemode` section was written; `None` before the first.
    listed: Mutex<Option<HashSet<String>>>,
}

impl CodemodeTool {
    /// The description is the same in every session ([`describe_scripts`]); the tools scripts can call are listed in
    /// the `codemode` prompt section ([`Self::section`]).
    pub fn new(host: Arc<dyn CodemodeHost>, options: CodemodeToolOptions) -> Self {
        let models = options.models && host.models().is_some();
        let description = describe_scripts(models, &options.docs_path);
        Self { host, options, description, listed: Mutex::new(None) }
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    pub fn options(&self) -> &CodemodeToolOptions {
        &self.options
    }

    /// The `codemode` prompt section for the session's tools as they are when a prompt starts (see
    /// [`create_codemode_section`]), with the options' mode and budget, while `codemode` is in `active`. Call it as
    /// every prompt starts, also while codemode is inactive: it remembers the active direct tools, which mode `only`
    /// hides from then on.
    pub fn section(
        &self,
        tools: &[(CodemodeToolInfo, ToolExposure)],
        pending: &[crate::host::ToolNamespace],
        active: &HashSet<String>,
        options: &CodemodeToolOptions,
    ) -> Option<String> {
        let listed = tools
            .iter()
            .filter(|(tool, exposure)| *exposure == ToolExposure::Direct && active.contains(&tool.name))
            .map(|(tool, _)| tool.name.clone())
            .collect();
        *self.listed.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(listed);
        if !active.contains(CODEMODE_TOOL_NAME) {
            return None;
        }
        create_codemode_section(tools, pending, active, options.mode, options.inline_budget)
    }

    /// The loadout changes for `options` (see [`prepare_codemode_loadout`]).
    pub fn loadout_changes(&self, loadout: &ToolLoadout, options: &CodemodeToolOptions) -> ToolLoadoutChanges {
        let listed = self.listed.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        prepare_codemode_loadout(loadout, options, listed.as_ref())
    }

    /// Run a script and keep the parts [`AgentToolResult`] has no field for, such as `usage`.
    pub async fn run(
        &self,
        tool_call_id: &str,
        code: &str,
        cancel: CancellationToken,
        on_update: Option<ToolUpdateCallback>,
    ) -> anyhow::Result<CodemodeToolOutput> {
        Ok(execute_codemode(self.host.clone(), tool_call_id, code, cancel, on_update, &self.options).await?)
    }

    async fn run_as_result(
        &self,
        host: Arc<dyn CodemodeHost>,
        tool_call_id: &str,
        args: Value,
        cancel: CancellationToken,
        on_update: ToolUpdateCallback,
    ) -> anyhow::Result<AgentToolResult> {
        let code = args.get("code").and_then(Value::as_str).unwrap_or_default();
        let output = execute_codemode(host, tool_call_id, code, cancel, Some(on_update), &self.options).await?;
        Ok(AgentToolResult {
            content: output.content,
            details: Some(serde_json::to_value(&output.details)?),
            usage: output.usage,
            is_error: output.is_error,
            ..AgentToolResult::default()
        })
    }
}

/// The session host with nested calls routed through the agent loop's tool context, so they
/// run with the loop's hooks and land in the codemode call's `nested_calls`.
struct ContextHost {
    inner: Arc<dyn CodemodeHost>,
    context: ToolContext,
}

#[async_trait]
impl CodemodeHost for ContextHost {
    fn tools(&self) -> Vec<CodemodeToolInfo> {
        self.context.tools().iter().map(|tool| CodemodeToolInfo::from_tool(tool.as_ref())).collect()
    }

    async fn execute_tool(
        &self,
        _parent: &str,
        name: &str,
        args: Value,
        cancel: CancellationToken,
    ) -> NestedToolOutcome {
        let options = ExecuteToolOptions { cancel: Some(cancel), on_update: None };
        let outcome = self.context.execute_tool(name, args, options).await;
        NestedToolOutcome {
            tool_call_id: outcome.tool_call.id,
            content: outcome.result.content,
            structured_content: outcome.result.structured_content,
            is_error: outcome.is_error,
        }
    }

    fn store_snapshot(&self) -> Map<String, Value> {
        self.inner.store_snapshot()
    }

    fn append_store_entry(&self, data: CodemodeStoreEntryData) {
        self.inner.append_store_entry(data);
    }

    fn models(&self) -> Option<&dyn CodemodeModels> {
        self.inner.models()
    }
}

#[async_trait]
impl AgentTool for CodemodeTool {
    fn name(&self) -> &str {
        CODEMODE_TOOL_NAME
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn parameters(&self) -> Value {
        codemode_schema()
    }

    fn exposure(&self) -> ToolExposure {
        CODEMODE_TOOL_EXPOSURE
    }

    fn constrained_sampling(&self) -> Option<Value> {
        Some(codemode_constrained_sampling())
    }

    fn prompt_snippet(&self) -> Option<&str> {
        Some(CODEMODE_PROMPT_SNIPPET)
    }

    fn prompt_guidelines(&self) -> Vec<String> {
        CODEMODE_PROMPT_GUIDELINES.iter().map(|guideline| guideline.to_string()).collect()
    }

    fn reaches_tools(&self, input: &Value) -> Option<ToolReach> {
        Some(codemode_script_reach(input.get("code")))
    }

    fn prepare_loadout(&self, loadout: &ToolLoadout) -> Option<ToolLoadoutChanges> {
        Some(self.loadout_changes(loadout, &self.options))
    }

    fn direct_call_error(&self, name: &str, loadout: &ToolLoadout) -> Option<String> {
        loadout_direct_call_error(name, loadout)
    }

    async fn execute(
        &self,
        tool_call_id: &str,
        args: Value,
        cancel: CancellationToken,
        on_update: ToolUpdateCallback,
    ) -> anyhow::Result<AgentToolResult> {
        self.run_as_result(self.host.clone(), tool_call_id, args, cancel, on_update).await
    }

    async fn execute_with_context(
        &self,
        context: &ToolContext,
        args: Value,
        cancel: CancellationToken,
        on_update: ToolUpdateCallback,
    ) -> anyhow::Result<AgentToolResult> {
        let host: Arc<dyn CodemodeHost> = if context.can_execute_tools() {
            Arc::new(ContextHost { inner: self.host.clone(), context: context.clone() })
        } else {
            self.host.clone()
        };
        self.run_as_result(host, context.tool_call_id(), args, cancel, on_update).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reach(code: &str) -> ToolReach {
        codemode_script_reach(Some(&json!(code)))
    }

    #[test]
    fn scripts_reach_all_tools_when_they_search_or_list_and_else_the_words_they_use() {
        for code in [
            "await searchTools('x')",
            "return ALL_TOOLS.length",
            "describeNamespace('docs')",
            "describeTool(n)",
            "return await api('docs')",
            "api (\"x\")",
        ] {
            assert_eq!(reach(code), ToolReach::All, "{code}");
        }
        assert_eq!(
            reach("await tools.mcp__my_docs__search({})"),
            ToolReach::Words(["await", "tools__mcp__my_docs__search"].map(String::from).to_vec())
        );
        // Dotted chains are joined as the sandbox resolves them; a dot without a word after it ends the chain.
        let ToolReach::Words(words) = reach("tools.mcp.docs.search(); tools . mcp__docs\n  .x(); a.; b. (c)") else {
            panic!("words")
        };
        assert_eq!(words, ["tools__mcp__docs__search", "tools__mcp__docs__x", "a", "b", "c"]);
        // A global name inside a longer word is just a word.
        let ToolReach::Words(words) = reach("mysearchTools(); searchToolsMore()") else { panic!("words") };
        assert_eq!(words, ["mysearchTools", "searchToolsMore"]);
        let ToolReach::Words(words) = reach("const api_key = 1; tools.rapid(x); myapi(1)") else { panic!("words") };
        assert_eq!(words, ["const", "api_key", "1", "tools__rapid", "x", "myapi", "1"]);
        assert_eq!(codemode_script_reach(None), ToolReach::Words(Vec::new()));
        assert_eq!(codemode_script_reach(Some(&json!(7))), ToolReach::Words(Vec::new()));
    }
}
