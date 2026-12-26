use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::{AsyncBufReadExt, BufReader, DuplexStream, Lines};
use tokio::sync::Notify;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::providers::acp::{PermissionRequest, ProxyTool};

const WAIT: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Host {
    refreshed: AtomicBool,
    calls: AtomicUsize,
    started: Notify,
    dropped: CancellationToken,
}

#[async_trait]
impl AcpHost for Host {
    async fn request_permission(&self, _: PermissionRequest) -> Option<String> {
        unreachable!()
    }

    async fn mcp_proxy_for(&self, provider: &str, pi_session: &str) -> McpProxy {
        let name = if self.refreshed.load(Ordering::Relaxed) { "read" } else { "mcp__docs__search" };
        let tool = ProxyTool {
            name: name.into(),
            description: format!("{provider}/{pi_session}"),
            schema: json!({"type": "object", "properties": {"query": {"type": "string"}}}),
        };
        McpProxy { servers: vec![], tools: vec![tool] }
    }

    async fn call_mcp_proxy_for(&self, provider: &str, pi_session: &str, tool: &str, arguments: Value) -> Value {
        self.calls.fetch_add(1, Ordering::Relaxed);
        if arguments["wait"] == true {
            let _guard = self.dropped.clone().drop_guard();
            self.started.notify_one();
            std::future::pending::<()>().await;
        }
        json!({"content": [{"type": "text", "text": tool}], "isError": arguments["fail"] == true,
            "structuredContent": {"provider": provider, "session": pi_session, "args": arguments}})
    }
}

impl Host {
    fn session(self: &Arc<Self>, provider: &str, id: &str) -> Arc<Session> {
        Arc::new(Session { host: self.clone(), provider: provider.into(), id: id.into() })
    }
}

struct Peer {
    proxy: Proxy,
    server: Value,
    connection: Arc<Connection>,
    lines: Lines<BufReader<DuplexStream>>,
}

impl Peer {
    async fn new(session: Arc<Session>) -> Self {
        let capabilities = json!({"mcpCapabilities": {"acp": true, "http": true}});
        let (server, proxy) = session.start(&capabilities, "Test").await.unwrap().unwrap();
        assert_eq!(server["type"], "acp");
        assert_eq!(server["name"], PROXY_NAME);
        assert!(server["serverId"].is_string());
        assert!(server.get("url").is_none());
        let (client, agent) = tokio::io::duplex(65536);
        let (read, write) = tokio::io::split(client);
        let connection = Connection::new("Test ACP", read, write);
        Self { proxy, server, connection, lines: BufReader::new(agent).lines() }
    }

    fn message(&self, method: &str) -> Value {
        json!({"serverId": self.server["serverId"], "requestId": "logical", "method": method,
            "params": {"_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientCapabilities": {}}}})
    }

    fn call(&self, args: Value) -> Value {
        let mut request = self.message("tools/call");
        request["params"]["name"] = json!("pi_mcp__docs__search");
        request["params"]["arguments"] = args;
        request
    }

    fn send(&self, id: Option<Value>, params: Value) {
        self.proxy.handle(&self.connection, Incoming { id, method: "mcp/message".into(), params });
    }

    async fn receive(&mut self) -> Value {
        let line = timeout(WAIT, self.lines.next_line()).await.unwrap().unwrap().unwrap();
        serde_json::from_str(&line).unwrap()
    }

    async fn reply(&mut self, id: Value) -> Value {
        let response = self.receive().await;
        assert_eq!(response["id"], id);
        response
    }

    async fn request(&mut self, params: Value) -> Value {
        self.send(Some(json!(20)), params);
        self.reply(json!(20)).await
    }
}

#[tokio::test]
async fn setup_discovers_private_tools_and_refresh_updates_the_same_registration() {
    let host = Arc::new(Host::default());
    let mut peer = Peer::new(host.session("claude", "a")).await;
    let discover = peer.request(peer.message("server/discover")).await;
    let result = &discover["result"]["result"];
    assert_eq!(result["supportedVersions"], json!(["2026-07-28"]));
    assert_eq!(result["capabilities"], json!({"tools": {}}));
    assert_eq!(result["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], PROXY_NAME);
    assert_eq!(result["cacheScope"], "private");
    assert_eq!(result["ttlMs"], 0);

    host.refreshed.store(true, Ordering::Relaxed);
    peer.proxy.refresh("b").await;
    let list = peer.request(peer.message("tools/list")).await;
    let result = &list["result"]["result"];
    assert_eq!(result["resultType"], "complete");
    assert_eq!(result["cacheScope"], "private");
    assert_eq!(result["ttlMs"], 0);
    assert_eq!(result["tools"][0]["name"], "pi_mcp__docs__search");
    assert_eq!(result["tools"][0]["description"], "claude/a");
    assert_eq!(result["tools"][0]["inputSchema"]["properties"]["query"]["type"], "string");

    peer.proxy.refresh("a").await;
    let removed = peer.request(peer.call(json!({}))).await;
    assert_eq!(removed["result"]["error"]["code"], -32602);
    let mut call = peer.call(json!({"fail": true}));
    call["params"]["name"] = json!("pi_read");
    let reply = peer.request(call).await;
    assert_eq!(reply["result"]["result"]["isError"], true);
    assert_eq!(reply["result"]["result"]["resultType"], "complete");
    assert_eq!(reply["result"]["result"]["content"][0]["text"], "read");
    assert_eq!(host.calls.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn overlapping_ids_and_cancellation_are_private_to_the_registration() {
    let host = Arc::new(Host::default());
    let mut a = Peer::new(host.session("claude", "a")).await;
    let mut b = Peer::new(host.session("codex", "b")).await;
    assert_ne!(a.server["serverId"], b.server["serverId"]);
    a.send(Some(json!(20)), a.call(json!({"wait": true})));
    timeout(WAIT, host.started.notified()).await.unwrap();
    a.proxy.cancel(&json!({"requestId": "logical"}));
    b.proxy.cancel(&json!({"requestId": 20}));
    a.send(Some(json!(21)), a.call(json!({})));
    assert_eq!(a.reply(json!(21)).await["error"]["code"], -32602);
    assert_eq!(b.request(a.call(json!({}))).await["error"]["code"], -32002);

    let mut call = b.call(json!({"query": "hello"}));
    call["sessionId"] = json!("a");
    call["toolCallId"] = json!("child-call");
    let reply = b.request(call).await;
    assert_eq!(
        reply["result"]["result"]["structuredContent"],
        json!({"provider":"codex", "session":"b", "args":{"query":"hello"}})
    );
    assert!(!host.dropped.is_cancelled());
    a.proxy.cancel(&json!({"requestId":20}));
    assert_eq!(a.reply(json!(20)).await["error"]["code"], -32800);
    assert!(host.dropped.is_cancelled());
    let reply = a.request(a.call(json!({}))).await;
    assert_eq!(reply["result"]["result"]["structuredContent"]["session"], "a");
}

#[tokio::test]
async fn invalid_envelopes_and_inner_errors_never_invoke_the_host() {
    let host = Arc::new(Host::default());
    let mut peer = Peer::new(host.session("test", "one")).await;
    peer.send(None, peer.call(json!({})));
    let mut malformed = peer.call(json!({}));
    malformed["params"] = json!([]);
    assert_eq!(peer.request(malformed).await["error"]["code"], -32602);
    let mut missing = peer.call(json!({}));
    missing["_meta"] = missing["params"]["_meta"].take();
    assert_eq!(peer.request(missing).await["result"]["error"]["code"], -32602);
    let mut invalid_caps = peer.call(json!({}));
    invalid_caps["params"]["_meta"]["io.modelcontextprotocol/clientCapabilities"] = json!([]);
    assert_eq!(peer.request(invalid_caps).await["result"]["error"]["code"], -32602);
    let mut version = peer.call(json!({}));
    version["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!("2025-11-25");
    let reply = peer.request(version).await;
    assert_eq!(reply["result"]["error"]["code"], -32022);
    assert_eq!(reply["result"]["error"]["data"], json!({"requested":"2025-11-25", "supported":["2026-07-28"]}));
    assert_eq!(peer.request(peer.message("initialize")).await["result"]["error"]["code"], -32601);
    assert_eq!(peer.request(peer.call(json!([]))).await["result"]["error"]["code"], -32602);
    assert_eq!(host.calls.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn cancelling_before_execution_does_not_start_the_tool_or_block_a_sibling() {
    let host = Arc::new(Host::default());
    let mut peer = Peer::new(host.session("test", "one")).await;
    peer.send(Some(json!("outer")), peer.call(json!({})));
    peer.proxy.cancel(&json!({"requestId": "outer"}));
    let mut sibling = peer.call(json!({}));
    sibling["requestId"] = json!("sibling");
    peer.send(Some(json!(23)), sibling);
    let mut replies = [peer.receive().await, peer.receive().await];
    if replies[0]["id"] == 23 {
        replies.swap(0, 1);
    }
    assert_eq!(replies[0]["id"], "outer");
    assert_eq!(replies[0]["error"]["code"], -32800);
    assert_eq!(replies[1]["id"], 23);
    assert_eq!(replies[1]["result"]["result"]["resultType"], "complete");
    assert_eq!(host.calls.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn dropping_the_registration_stops_its_calls() {
    let host = Arc::new(Host::default());
    let peer = Peer::new(host.session("test", "one")).await;
    peer.send(Some(json!("outer")), peer.call(json!({"wait": true})));
    timeout(WAIT, host.started.notified()).await.unwrap();
    drop(peer.proxy);
    timeout(WAIT, host.dropped.cancelled()).await.unwrap();
}

#[tokio::test]
async fn http_fallback_requires_an_explicit_capability() {
    let session = Arc::new(Host::default()).session("test", "one");
    assert!(session.clone().start(&json!({}), "Test").await.is_err());
    let caps = json!({"mcpCapabilities": {"http": true, "acp": false}});
    let (declaration, _proxy) = session.start(&caps, "Test").await.unwrap().unwrap();
    assert_eq!(declaration["type"], "http");
    assert_eq!(declaration["headers"][0]["name"], "Authorization");
    assert!(declaration.get("serverId").is_none());
}
