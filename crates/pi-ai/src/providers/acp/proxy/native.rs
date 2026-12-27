//! Stateless MCP 2026-07-28 over the ACP v1 `mcp/message` carrier.

use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, RwLock};

use futures::FutureExt;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use super::{Connection, MAX_REQUESTS, PROXY_NAME, Session};
use crate::auth::oauth::random_uuid;
use crate::providers::acp::ProxyTool;
use crate::providers::antigravity_acp::exposed_name;

const VERSION: &str = "2026-07-28";
const PAGE_TOOLS: usize = 64;

pub(super) struct Native {
    pub server_id: String,
    tools: RwLock<Arc<[ProxyTool]>>,
    active: Arc<Mutex<HashMap<String, Active>>>,
}

/// Keyed by logical MCP request ID within one registration. ACP cancels by the outer ID.
struct Active {
    outer_id: Value,
    cancel: Option<oneshot::Sender<()>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    server_id: String,
    request_id: String,
    method: String,
    params: Option<Map<String, Value>>,
    session_id: Option<String>,
    tool_call_id: Option<String>,
    #[serde(rename = "_meta")]
    _meta: Option<Map<String, Value>>,
}

impl Native {
    pub fn new(tools: Vec<ProxyTool>) -> Self {
        Self { server_id: random_uuid(), tools: RwLock::new(tools.into()), active: Arc::default() }
    }

    pub fn set_tools(&self, tools: Vec<ProxyTool>) {
        *self.tools.write().unwrap_or_else(|p| p.into_inner()) = tools.into();
    }

    pub fn handle(&self, session: &Arc<Session>, connection: &Arc<Connection>, id: Value, params: Value) {
        if !params.is_object() || !matches!(id, Value::String(_) | Value::Number(_)) {
            return connection.respond_error(id, -32602, "Invalid mcp/message request");
        }
        let Ok(request) = serde_json::from_value::<Message>(params) else {
            return connection.respond_error(id, -32602, "Invalid mcp/message parameters");
        };
        if request.server_id != self.server_id {
            return connection.respond_error(id, -32002, "Unknown MCP server");
        }
        // Attribution can describe a child or be absent during setup. It never selects a pi session.
        if request.tool_call_id.is_some() && request.session_id.is_none() {
            return connection.respond_error(id, -32602, "toolCallId requires sessionId");
        }
        let (cancel, cancelled) = oneshot::channel();
        {
            let mut active = self.active.lock().unwrap_or_else(|p| p.into_inner());
            if active.contains_key(&request.request_id) || active.values().any(|call| call.outer_id == id) {
                return connection.respond_error(id, -32602, "Duplicate active MCP request");
            }
            if active.len() >= MAX_REQUESTS {
                return connection.respond_error(id, -32004, "Too many active MCP requests");
            }
            active.insert(request.request_id.clone(), Active { outer_id: id.clone(), cancel: Some(cancel) });
        }
        // Only the registration owns the senders. Dropping it wakes every unfinished request.
        let active = Arc::downgrade(&self.active);
        let tools = self.tools.read().unwrap_or_else(|p| p.into_inner()).clone();
        let (connection, session) = (connection.clone(), session.clone());
        tokio::spawn(async move {
            let operation = execute(&session, &tools, &request.method, request.params.unwrap_or_default());
            let reply = tokio::select! {
                biased;
                signal = cancelled => {
                    if signal.is_err() { return; }
                    Err((-32800, "MCP request cancelled"))
                }
                outcome = AssertUnwindSafe(operation).catch_unwind() => {
                    outcome.ok().flatten().ok_or((-32603, "MCP tool returned no valid result"))
                }
            };
            let Some(active) = active.upgrade() else { return };
            active.lock().unwrap_or_else(|p| p.into_inner()).remove(&request.request_id);
            match reply {
                Ok(carrier) => connection.respond(id, carrier),
                Err((code, message)) => connection.respond_error(id, code, message),
            }
        });
    }

    pub fn cancel(&self, id: &Value) {
        let mut active = self.active.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(call) = active.values_mut().find(|call| call.outer_id == *id)
            && let Some(cancel) = call.cancel.take()
        {
            let _ = cancel.send(());
        }
    }
}

fn invalid(message: &str) -> Value {
    json!({"error": {"code": -32602, "message": message}})
}

/// Inner errors are successful ACP responses. Only a missing backend outcome fails the carrier.
async fn execute(
    session: &Session,
    tools: &[ProxyTool],
    method: &str,
    mut params: Map<String, Value>,
) -> Option<Value> {
    let meta = params.get("_meta").unwrap_or(&Value::Null);
    let Some(version) = meta["io.modelcontextprotocol/protocolVersion"].as_str() else {
        return Some(invalid("Missing MCP protocol version"));
    };
    if version != VERSION {
        return Some(json!({"error": {"code": -32022, "message": "Unsupported protocol version",
            "data": {"supported": [VERSION], "requested": version}}}));
    }
    if !meta["io.modelcontextprotocol/clientCapabilities"].is_object() {
        return Some(invalid("Missing MCP client capabilities"));
    }
    match method {
        "server/discover" => Some(json!({"result": {
            "resultType": "complete", "supportedVersions": [VERSION], "capabilities": {"tools": {}},
            "ttlMs": 0, "cacheScope": "private",
            "_meta": {"io.modelcontextprotocol/serverInfo": {"name": PROXY_NAME, "version": env!("CARGO_PKG_VERSION")}}
        }})),
        "tools/list" => Some(list(tools, params.get("cursor"))),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(invalid("Missing MCP tool name"));
            };
            let mut matches = tools.iter().filter(|tool| exposed_name(&tool.name) == name);
            let Some(tool) = matches.next() else { return Some(invalid("Unknown MCP tool")) };
            if matches.next().is_some() {
                return Some(invalid("Ambiguous MCP tool name"));
            }
            let arguments = params.remove("arguments").unwrap_or_else(|| json!({}));
            if !arguments.is_object() {
                return Some(invalid("MCP tool arguments must be an object"));
            }
            let mut result = session.call(&tool.name, arguments).await;
            result.get("content")?.as_array()?;
            result["resultType"] = json!("complete");
            Some(json!({"result": result}))
        }
        _ => Some(json!({"error": {"code": -32601, "message": "Unknown MCP method"}})),
    }
}

fn list(tools: &[ProxyTool], cursor: Option<&Value>) -> Value {
    let start = match cursor {
        None => 0,
        Some(cursor) => match cursor.as_str().and_then(|s| s.parse::<usize>().ok()) {
            Some(n) if n <= tools.len() => n,
            _ => return invalid("Invalid tools/list cursor"),
        },
    };
    let listed = tools.iter().skip(start).take(PAGE_TOOLS).map(
        |tool| json!({"name": exposed_name(&tool.name), "description": tool.description, "inputSchema": tool.schema}),
    );
    let mut page = json!({"resultType": "complete", "tools": listed.collect::<Vec<_>>(),
        "ttlMs": 0, "cacheScope": "private"});
    let next = start.saturating_add(PAGE_TOOLS);
    if next < tools.len() {
        page["nextCursor"] = json!(next.to_string());
    }
    json!({"result": page})
}
