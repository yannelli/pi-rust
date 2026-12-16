//! Wire rules of the stateless MCP revision (2026-07-28): request metadata, result types, and the
//! `server/discover` result.

use serde_json::{Map, Value, json};

use crate::error::McpError;
use crate::types::{Implementation, JsonObject, STATELESS_PROTOCOL_VERSION, ServerCapabilities, SubscriptionFilter};

/// Error code of a request whose `Mcp-*` headers do not match its body (MCP 2026-07-28).
pub const HEADER_MISMATCH_ERROR_CODE: i64 = -32020;

/// Error codes MCP 2026-07-28 reserves: header mismatch, missing required client capability, and
/// unsupported protocol version. Only servers of that revision send them.
pub const STATELESS_ERROR_CODES: [i64; 3] = [HEADER_MISMATCH_ERROR_CODE, -32021, -32022];

/// What every stateless request declares about the client in its `_meta`.
#[derive(Clone, Debug)]
pub struct StatelessRequestMeta {
    pub client_info: Value,
    pub client_capabilities: JsonObject,
    pub log_level: Option<String>,
}

/// `params` with the stateless request metadata added to its `_meta`, keeping the `_meta` keys it has.
pub fn with_stateless_meta(params: Option<Value>, meta: &StatelessRequestMeta) -> Value {
    let mut params = match params {
        Some(Value::Object(params)) => params,
        _ => Map::new(),
    };
    let mut request_meta = params.get("_meta").and_then(Value::as_object).cloned().unwrap_or_default();
    request_meta.insert("io.modelcontextprotocol/protocolVersion".into(), json!(STATELESS_PROTOCOL_VERSION));
    request_meta.insert("io.modelcontextprotocol/clientInfo".into(), meta.client_info.clone());
    request_meta
        .insert("io.modelcontextprotocol/clientCapabilities".into(), Value::Object(meta.client_capabilities.clone()));
    if let Some(level) = &meta.log_level {
        request_meta.insert("io.modelcontextprotocol/logLevel".into(), json!(level));
    }
    params.insert("_meta".into(), Value::Object(request_meta));
    Value::Object(params)
}

/// A request the server needs answered before it can complete a request (MCP 2026-07-28).
#[derive(Clone, Debug, PartialEq)]
pub struct InputRequest {
    pub method: String,
    pub params: Option<Value>,
}

/// A result of a stateless request, by `resultType`.
#[derive(Clone, Debug, PartialEq)]
pub enum StatelessResult {
    Complete(Value),
    InputRequired {
        input_requests: Vec<(String, InputRequest)>,
        request_state: Option<String>,
    },
    /// A result type an MCP extension defines (`upload_required`, say); the whole result, unchecked.
    Extension {
        result_type: String,
        result: Value,
    },
}

fn invalid(message: String) -> McpError {
    McpError::invalid(message)
}

/// Read the `resultType` of a stateless result (wire input). A result without one is complete; other
/// result types than the base protocol's are left to the caller, which knows the extensions it supports.
pub fn read_stateless_result(method: &str, value: Value) -> Result<StatelessResult, McpError> {
    let Some(object) = value.as_object() else { return Err(invalid(format!("Invalid MCP {method} result"))) };
    let result_type = object.get("resultType");
    match result_type {
        None => return Ok(StatelessResult::Complete(value)),
        Some(kind) if kind == "complete" => return Ok(StatelessResult::Complete(value)),
        Some(kind) if kind == "input_required" => {}
        Some(Value::String(kind)) => {
            let result_type = kind.clone();
            return Ok(StatelessResult::Extension { result_type, result: value });
        }
        Some(kind) => return Err(invalid(format!("Unsupported MCP {method} result type: {kind}"))),
    }
    let input_requests = match object.get("inputRequests") {
        None => None,
        Some(requests) => Some(
            read_input_requests(requests)
                .ok_or_else(|| invalid(format!("Invalid input requests in MCP {method} result")))?,
        ),
    };
    let request_state = match object.get("requestState") {
        None => None,
        Some(Value::String(state)) => Some(state.clone()),
        Some(_) => return Err(invalid(format!("Invalid request state in MCP {method} result"))),
    };
    if input_requests.is_none() && request_state.is_none() {
        return Err(invalid(format!(
            "MCP {method} result requires input but names neither input requests nor request state"
        )));
    }
    Ok(StatelessResult::InputRequired { input_requests: input_requests.unwrap_or_default(), request_state })
}

fn read_input_requests(value: &Value) -> Option<Vec<(String, InputRequest)>> {
    value
        .as_object()?
        .iter()
        .map(|(key, request)| {
            let method = request.get("method")?.as_str()?.to_string();
            let params = match request.get("params") {
                None => None,
                Some(params) if params.is_object() => Some(params.clone()),
                Some(_) => return None,
            };
            Some((key.clone(), InputRequest { method, params }))
        })
        .collect()
}

/// The answer to `server/discover` (MCP 2026-07-28).
#[derive(Clone, Debug, PartialEq)]
pub struct DiscoverResult {
    pub supported_versions: Vec<String>,
    pub capabilities: ServerCapabilities,
    pub instructions: Option<String>,
    /// From `_meta`: servers should name themselves, but need not.
    pub server_info: Option<Implementation>,
}

/// Validate a `server/discover` result (wire input), with the server's name and version from its `_meta`.
pub fn validate_discover_result(value: &Value) -> Result<DiscoverResult, McpError> {
    let error = || invalid("Invalid MCP server/discover result".into());
    let object = value.as_object().ok_or_else(error)?;
    let versions = object.get("supportedVersions").and_then(Value::as_array).ok_or_else(error)?;
    let supported_versions =
        versions.iter().map(|version| version.as_str().map(str::to_string)).collect::<Option<Vec<_>>>();
    let supported_versions = supported_versions.ok_or_else(error)?;
    let capabilities = object.get("capabilities").and_then(Value::as_object).ok_or_else(error)?;
    let instructions = match object.get("instructions") {
        None => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err(error()),
    };
    let info = object.get("_meta").and_then(|meta| meta.get("io.modelcontextprotocol/serverInfo"));
    let server_info = info.and_then(|info| {
        Some(Implementation {
            name: info.get("name")?.as_str()?.to_string(),
            version: info.get("version")?.as_str()?.to_string(),
            title: info.get("title").and_then(Value::as_str).map(str::to_string),
        })
    });
    Ok(DiscoverResult {
        supported_versions,
        capabilities: ServerCapabilities(capabilities.clone()),
        instructions,
        server_info,
    })
}

/// The subscription a notification belongs to (`_meta`), by the id of its `subscriptions/listen` request.
pub fn subscription_id_of(params: Option<&Value>) -> Option<&Value> {
    params?.get("_meta")?.get("io.modelcontextprotocol/subscriptionId")
}

/// The notification types a `notifications/subscriptions/acknowledged` agrees to (wire input); others
/// are left out.
pub fn read_subscription_filter(params: Option<&Value>) -> SubscriptionFilter {
    let Some(value) = params.and_then(|params| params.get("notifications")).and_then(Value::as_object) else {
        return SubscriptionFilter::default();
    };
    let flag = |key: &str| value.get(key).and_then(Value::as_bool);
    let uris = value.get("resourceSubscriptions").and_then(Value::as_array);
    SubscriptionFilter {
        tools_list_changed: flag("toolsListChanged"),
        prompts_list_changed: flag("promptsListChanged"),
        resources_list_changed: flag("resourcesListChanged"),
        resource_subscriptions: uris
            .and_then(|uris| uris.iter().map(|uri| uri.as_str().map(str::to_string)).collect::<Option<Vec<_>>>()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_result_types() {
        assert_eq!(
            read_stateless_result("x", json!({ "a": 1 })).unwrap(),
            StatelessResult::Complete(json!({ "a": 1 }))
        );
        assert_eq!(
            read_stateless_result("x", json!({ "resultType": "task", "a": 1 })).unwrap(),
            StatelessResult::Extension { result_type: "task".into(), result: json!({ "resultType": "task", "a": 1 }) }
        );
        let error = read_stateless_result("tools/list", json!({ "resultType": 1 })).unwrap_err();
        assert_eq!(error.to_string(), "Unsupported MCP tools/list result type: 1");
        let error = read_stateless_result("x", json!({ "resultType": "input_required" })).unwrap_err();
        assert_eq!(error.to_string(), "MCP x result requires input but names neither input requests nor request state");
    }

    #[test]
    fn keeps_only_known_subscription_flags() {
        let params = json!({ "notifications": { "toolsListChanged": true, "bogus": 1 } });
        assert_eq!(
            read_subscription_filter(Some(&params)),
            SubscriptionFilter { tools_list_changed: Some(true), ..SubscriptionFilter::default() }
        );
    }
}
