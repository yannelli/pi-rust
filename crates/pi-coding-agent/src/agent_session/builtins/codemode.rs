//! The built-in `codemode` tool (upstream `extensions/codemode`): registered inactive, with the
//! `codemode.mode` and `codemode.inlineBudget` settings read whenever the loadout changes or a
//! prompt starts, the `codemode` prompt section listing what scripts can call (pending namespaces
//! as connecting), and the codemode reference embedded in the binary.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use pi_agent::described::undescribed;
use pi_agent::types::AsAnyTool;
use pi_agent::{
    AgentTool, AgentToolResult, SharedTool, ToolContext, ToolExposure, ToolLoadout, ToolLoadoutChanges, ToolNamespace,
    ToolReach, ToolUpdateCallback,
};
use pi_codemode::{
    CODEMODE_TOOL_NAME, CodemodeHost, CodemodeMode, CodemodeTool, CodemodeToolInfo, CodemodeToolOptions,
};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::settings::SettingsManager;

/// The codemode reference: globals, tool results, `store()`, the `models` API, and limits.
pub const CODEMODE_DOCS: &str = include_str!("codemode.md");

/// Write the embedded reference to `<agent dir>/docs/codemode.md` when it differs, so the model
/// can read the path the description names. Returns the path.
pub fn codemode_docs_path(agent_dir: &Path) -> PathBuf {
    let path = agent_dir.join("docs").join(pi_codemode::CODEMODE_DOCS_FILE_NAME);
    let current = std::fs::read_to_string(&path).ok();
    if current.as_deref() != Some(CODEMODE_DOCS) {
        let written = path.parent().map(std::fs::create_dir_all).transpose().and_then(|_| {
            std::fs::write(&path, CODEMODE_DOCS)?;
            Ok(())
        });
        if let Err(error) = written {
            eprintln!("Warning: could not write {}: {error}", path.display());
        }
    }
    path
}

fn mode_of(settings: &SettingsManager) -> CodemodeMode {
    match settings.codemode_mode() {
        crate::settings::schema::CodemodeMode::On => CodemodeMode::On,
        crate::settings::schema::CodemodeMode::Only => CodemodeMode::Only,
    }
}

/// Options of `createCodemodeExtension` that take the place of the `codemode` settings.
#[derive(Clone, Copy, Debug, Default)]
pub struct CodemodeOverrides {
    pub mode: Option<CodemodeMode>,
    pub inline_budget: Option<usize>,
    /// `false` keeps the `models` API out of scripts.
    pub models: Option<bool>,
}

/// The `codemode` tool of a session. Delegates to [`CodemodeTool`], is inactive by default, and
/// presents the loadout with the current settings.
pub struct SessionCodemodeTool {
    inner: CodemodeTool,
    settings: Arc<SettingsManager>,
    models: bool,
    docs_path: String,
    overrides: CodemodeOverrides,
}

impl SessionCodemodeTool {
    pub fn new(host: Arc<dyn CodemodeHost>, settings: Arc<SettingsManager>, docs_path: &Path) -> Self {
        Self::with_overrides(host, settings, docs_path, CodemodeOverrides::default())
    }

    pub fn with_overrides(
        host: Arc<dyn CodemodeHost>,
        settings: Arc<SettingsManager>,
        docs_path: &Path,
        overrides: CodemodeOverrides,
    ) -> Self {
        let models = host.models().is_some() && overrides.models != Some(false);
        let docs_path = docs_path.display().to_string();
        let options = Self::options_from(&settings, models, &docs_path, &overrides);
        Self { inner: CodemodeTool::new(host, options), settings, models, docs_path, overrides }
    }

    fn options_from(
        settings: &SettingsManager,
        models: bool,
        docs_path: &str,
        overrides: &CodemodeOverrides,
    ) -> CodemodeToolOptions {
        CodemodeToolOptions {
            mode: overrides.mode.unwrap_or_else(|| mode_of(settings)),
            inline_budget: overrides.inline_budget.unwrap_or_else(|| settings.codemode_inline_budget() as usize),
            models,
            docs_path: docs_path.to_string(),
        }
    }

    fn current_options(&self) -> CodemodeToolOptions {
        Self::options_from(&self.settings, self.models, &self.docs_path, &self.overrides)
    }

    /// The `codemode` prompt section for `tools` (with their exposures) as they are when a prompt starts, `pending`
    /// namespaces listed as connecting.
    pub(crate) fn section(
        &self,
        tools: &[(CodemodeToolInfo, ToolExposure)],
        pending: &[ToolNamespace],
        active: &HashSet<String>,
    ) -> Option<String> {
        self.inner.section(tools, pending, active, &self.current_options())
    }
}

/// The session's codemode tool behind `tool`: the tool itself, or the native tool of a
/// `createCodemodeExtension` factory tool.
pub(crate) fn session_codemode_tool(tool: &SharedTool) -> Option<&SessionCodemodeTool> {
    let tool = undescribed(tool);
    if let Some(codemode) = AsAnyTool::as_any(&**tool).downcast_ref::<SessionCodemodeTool>() {
        return Some(codemode);
    }
    let extension = AsAnyTool::as_any(&**tool).downcast_ref::<crate::extensions::tool::ExtensionTool>()?;
    extension
        .native()
        .and_then(|native| AsAnyTool::as_any(&**undescribed(native)).downcast_ref::<SessionCodemodeTool>())
}

#[async_trait]
impl AgentTool for SessionCodemodeTool {
    fn name(&self) -> &str {
        CODEMODE_TOOL_NAME
    }

    fn label(&self) -> &str {
        CODEMODE_TOOL_NAME
    }

    fn description(&self) -> &str {
        self.inner.description()
    }

    fn parameters(&self) -> Value {
        self.inner.parameters()
    }

    fn constrained_sampling(&self) -> Option<Value> {
        self.inner.constrained_sampling()
    }

    fn exposure(&self) -> ToolExposure {
        self.inner.exposure()
    }

    fn reaches_tools(&self, input: &Value) -> Option<ToolReach> {
        self.inner.reaches_tools(input)
    }

    fn prompt_snippet(&self) -> Option<&str> {
        self.inner.prompt_snippet()
    }

    fn prompt_guidelines(&self) -> Vec<String> {
        self.inner.prompt_guidelines()
    }

    /// Activate it with `--tools`, the `defaultTools` setting, or the active tool set; MCP
    /// activates it when MCP tools are only reachable from scripts.
    fn default_active(&self) -> bool {
        false
    }

    fn prepare_loadout(&self, loadout: &ToolLoadout) -> Option<ToolLoadoutChanges> {
        Some(self.inner.loadout_changes(loadout, &self.current_options()))
    }

    fn direct_call_error(&self, name: &str, loadout: &ToolLoadout) -> Option<String> {
        self.inner.direct_call_error(name, loadout)
    }

    async fn execute(
        &self,
        tool_call_id: &str,
        args: Value,
        cancel: CancellationToken,
        on_update: ToolUpdateCallback,
    ) -> anyhow::Result<AgentToolResult> {
        self.inner.execute(tool_call_id, args, cancel, on_update).await
    }

    async fn execute_with_context(
        &self,
        context: &ToolContext,
        args: Value,
        cancel: CancellationToken,
        on_update: ToolUpdateCallback,
    ) -> anyhow::Result<AgentToolResult> {
        self.inner.execute_with_context(context, args, cancel, on_update).await
    }
}

impl crate::agent_session::AgentSession {
    /// The `codemode` prompt section for the tools as they are when a prompt starts, while the
    /// `codemode` tool is active, with the pending namespaces as connecting, and the namespaces it
    /// lists (of `codemode` and `deferred` tools, and the pending ones), which the `mcp_servers`
    /// section then leaves out.
    pub(crate) fn codemode_prompt_section(&self) -> (Option<String>, HashSet<String>) {
        let pending: Vec<ToolNamespace> =
            self.pending_namespaces().into_iter().map(|pending| pending.namespace).collect();
        let (codemode, tools, active) = {
            let state = crate::agent_session::lock(&self.tools);
            let registry = &state.registry;
            let active: HashSet<String> = registry.active_names().into_iter().collect();
            let codemode = registry.get(CODEMODE_TOOL_NAME).cloned();
            let guidelines = registry.prompt_guidelines();
            let tools: Vec<(CodemodeToolInfo, ToolExposure)> = registry
                .tools()
                .iter()
                .map(|tool| {
                    let tool = undescribed(tool);
                    let info = CodemodeToolInfo {
                        prompt_guidelines: guidelines.get(tool.name()).cloned().unwrap_or_default(),
                        ..CodemodeToolInfo::from_tool(tool.as_ref())
                    };
                    (info, tool.exposure())
                })
                .collect();
            (codemode, tools, active)
        };
        let Some(section) = codemode
            .as_ref()
            .and_then(session_codemode_tool)
            .and_then(|codemode| codemode.section(&tools, &pending, &active))
        else {
            return (None, HashSet::new());
        };
        let listed = tools
            .iter()
            .filter(|(_, exposure)| matches!(exposure, ToolExposure::Codemode | ToolExposure::Deferred))
            .filter_map(|(tool, _)| tool.namespace.as_ref().map(|namespace| namespace.name.clone()))
            .chain(pending.into_iter().map(|namespace| namespace.name))
            .collect();
        (Some(section), listed)
    }
}
