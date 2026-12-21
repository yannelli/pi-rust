//! The discovery globals (`api()`, `searchTools()`, `describeTool()`, `describeNamespace()`), answered by pi-codemode's
//! `discover()` from the tools as they are when the script asks, and journaled like every global's answer, so a
//! replay sees what the first run saw; and a script's call of a `models` global as a tool call.

use pi_codemode::{CodemodeCallTarget, CodemodeHostCall};
use serde_json::{Value, json};

use super::models::model_call;

pub(super) use pi_codemode::DISCOVERY_GLOBALS;

/// A script's call of `models.classify()` or `models.generateImages()` as the call of its internal tool.
pub(super) fn as_tool_call(call: CodemodeHostCall) -> CodemodeHostCall {
    let tool = match call.target {
        CodemodeCallTarget::Global => model_call(&call.name),
        CodemodeCallTarget::Tool => None,
    };
    let Some(tool) = tool else { return call };
    let list = call.args.as_ref().and_then(Value::as_array);
    let arg = |index: usize| list.and_then(|list| list.get(index)).cloned().unwrap_or(Value::Null);
    let args = json!({ "model": arg(0), "context": arg(1) });
    CodemodeHostCall { id: call.id, target: CodemodeCallTarget::Tool, name: tool.to_owned(), args: Some(args) }
}
