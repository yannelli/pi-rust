//! How the `codemode` tool presents the other tools while it is active.

use std::collections::{BTreeMap, HashSet};

use pi_agent::ToolExposure;
pub use pi_agent::{ToolLoadout, ToolLoadoutChanges};

use crate::description::{CODEMODE_TOOL_NAME, CodemodeMode, DEFAULT_CODEMODE_INLINE_BUDGET, describe_script_call};
use crate::host::CodemodeToolInfo;

/// File name of the codemode reference (globals, tool results, `store()`, the `models` API).
pub const CODEMODE_DOCS_FILE_NAME: &str = "codemode.md";

/// Settings of the `codemode` tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodemodeToolOptions {
    /// The `codemode.mode` setting.
    pub mode: CodemodeMode,
    /// Estimated tokens for tool declarations in the `codemode` section (`codemode.inlineBudget`).
    pub inline_budget: usize,
    /// Expose the host's model registry to scripts as `models`.
    pub models: bool,
    /// Path of the codemode reference that the description points to.
    pub docs_path: String,
}

impl Default for CodemodeToolOptions {
    fn default() -> Self {
        Self {
            mode: CodemodeMode::On,
            inline_budget: DEFAULT_CODEMODE_INLINE_BUDGET,
            models: true,
            docs_path: CODEMODE_DOCS_FILE_NAME.into(),
        }
    }
}

/// How the codemode tool presents tools that are both declared and callable from scripts:
/// - `on`: the descriptions of those that do not resolve to their text say how scripts call them and what the call
///   resolves to; the `codemode` section lists only tools without `direct` exposure.
/// - `only`: requests leave out the declarations of `direct` tools; the `codemode` section lists the active ones.
///
/// `listed` holds the direct tools active when the last `codemode` section was written: mode `only` hides only
/// those, since the section lists no other (a tool activated during a run). `None`: every direct tool.
pub fn prepare_codemode_loadout(
    loadout: &ToolLoadout,
    options: &CodemodeToolOptions,
    listed: Option<&HashSet<String>>,
) -> ToolLoadoutChanges {
    if options.mode == CodemodeMode::Only {
        // Inactive direct tools stay hidden too: a tool deactivated mid-run was never declared to the model, and
        // filtering by the active set would bring it back into the first tool list. An active one the last section
        // did not list (activated since) stays declared.
        let active: HashSet<&str> = loadout.declared.iter().map(|tool| tool.name()).collect();
        let hidden_declarations = loadout
            .registered
            .iter()
            .map(|tool| tool.name())
            .filter(|name| *name != CODEMODE_TOOL_NAME && loadout.exposure(name) == ToolExposure::Direct)
            .filter(|name| !active.contains(name) || listed.is_none_or(|listed| listed.contains(*name)))
            .map(str::to_string)
            .collect();
        return ToolLoadoutChanges { descriptions: BTreeMap::new(), hidden_declarations };
    }
    let callable: HashSet<&str> =
        loadout.callable.iter().map(|tool| tool.name()).filter(|name| *name != CODEMODE_TOOL_NAME).collect();
    let descriptions = loadout
        .declared
        .iter()
        .filter(|tool| callable.contains(tool.name()))
        .filter_map(|tool| {
            let info = CodemodeToolInfo::from_tool(tool.as_ref());
            describe_script_call(&info).map(|description| (info.name, description))
        })
        .collect();
    ToolLoadoutChanges { descriptions, hidden_declarations: Vec::new() }
}
