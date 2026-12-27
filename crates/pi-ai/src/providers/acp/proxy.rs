//! pi serves its tools over the agent's ACP connection when negotiated, otherwise over HTTP.

mod native;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use futures::{StreamExt, stream};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use self::native::Native;
use super::connection::{Connection, Incoming};
use super::host::{AcpHost, McpProxy, host};
use crate::providers::antigravity_acp::{Bridge, BridgeTool, ParkedCall};

/// The name of the proxy server in `mcpServers`.
pub(crate) const PROXY_NAME: &str = "pi-mcp";
const MAX_REQUESTS: usize = 64;

/// Discovery and execution use the host, provider and pi session that registered the server.
struct Session {
    host: Arc<dyn AcpHost>,
    provider: String,
    id: String,
}

pub(crate) struct Proxy {
    session: Arc<Session>,
    transport: Transport,
}

enum Transport {
    Acp(Native),
    Http { bridge: Bridge, calls: JoinHandle<()> },
}

impl Drop for Proxy {
    fn drop(&mut self) {
        if let Transport::Http { calls, .. } = &self.transport {
            calls.abort();
        }
    }
}

fn bridge_tools(offered: McpProxy) -> Vec<BridgeTool> {
    let tools = offered.tools.into_iter();
    tools.map(|tool| BridgeTool { name: tool.name, description: tool.description, schema: tool.schema }).collect()
}

/// Starts the proxy when the host offers tools, with the `mcpServers` entry for it, or the
/// notice why the agent does not get them.
pub(crate) async fn start(
    capabilities: &Value,
    agent_name: &str,
    pi_session: &str,
    provider: &str,
) -> Result<Option<(Value, Proxy)>, String> {
    let Some(host) = host() else { return Ok(None) };
    let session = Arc::new(Session { host, id: pi_session.into(), provider: provider.into() });
    session.start(capabilities, agent_name).await
}

impl Session {
    async fn offer(&self) -> McpProxy {
        self.host.mcp_proxy_for(&self.provider, &self.id).await
    }

    async fn call(&self, tool: &str, arguments: Value) -> Value {
        self.host.call_mcp_proxy_for(&self.provider, &self.id, tool, arguments).await
    }

    async fn start(self: Arc<Self>, capabilities: &Value, agent_name: &str) -> Result<Option<(Value, Proxy)>, String> {
        let offered = self.offer().await;
        if offered.servers.is_empty() && offered.tools.is_empty() {
            return Ok(None);
        }
        if capabilities.pointer("/mcpCapabilities/acp") == Some(&Value::Bool(true)) {
            let native = Native::new(offered.tools);
            let server = json!({"type": "acp", "name": PROXY_NAME, "serverId": native.server_id});
            return Ok(Some((server, Proxy { session: self, transport: Transport::Acp(native) })));
        }
        let names = if offered.servers.is_empty() {
            "pi's tools".to_string()
        } else {
            format!("\"{}\"", offered.servers.join("\", \""))
        };
        if capabilities.pointer("/mcpCapabilities/http") != Some(&Value::Bool(true)) {
            return Err(format!("{agent_name} does not take ACP or HTTP MCP servers, so it does not get {names}."));
        }
        let (sender, mut parked) = mpsc::unbounded_channel::<ParkedCall>();
        let bridge = Bridge::start(sender)
            .await
            .map_err(|error| format!("pi could not start its MCP proxy for {names}: {error}"))?;
        bridge.set_tools(bridge_tools(offered));
        let session = self.clone();
        let calls = tokio::spawn(async move {
            // Keep the calls in the worker so dropping the proxy also drops in-flight HTTP calls.
            stream::poll_fn(|cx| parked.poll_recv(cx))
                .for_each_concurrent(MAX_REQUESTS, |call| session.serve_http(call))
                .await;
        });
        let authorization = format!("Bearer {}", bridge.token);
        let server = json!({"type": "http", "name": PROXY_NAME, "url": bridge.url,
            "headers": [{"name": "Authorization", "value": authorization}]});
        Ok(Some((server, Proxy { session: self, transport: Transport::Http { bridge, calls } })))
    }

    async fn serve_http(&self, call: ParkedCall) {
        let result = self.call(&call.tool, Value::Object(call.arguments)).await;
        let _ = call.reply.send(result);
    }
}

impl Proxy {
    /// Lists the tools the host offers now, for servers that connected after the session started.
    pub async fn refresh(&self, pi_session: &str) {
        if pi_session != self.session.id {
            return;
        }
        let offered = self.session.offer().await;
        match &self.transport {
            Transport::Acp(native) => native.set_tools(offered.tools),
            Transport::Http { bridge, .. } => bridge.set_tools(bridge_tools(offered)),
        }
    }

    pub(crate) fn handle(&self, connection: &Arc<Connection>, event: Incoming) {
        let Some(id) = event.id else { return };
        match &self.transport {
            Transport::Acp(native) => native.handle(&self.session, connection, id, event.params),
            Transport::Http { .. } => connection.respond_error(id, -32002, "Unknown MCP server"),
        }
    }

    pub(crate) fn cancel(&self, params: &Value) {
        if let Transport::Acp(native) = &self.transport {
            native.cancel(&params["requestId"]);
        }
    }
}
