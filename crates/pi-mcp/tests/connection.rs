//! Server connections: reconnects, retries, sign-in states, and logs. Ported from the
//! "MCP connections" cases of coding-agent's mcp-extension.test.ts.

use crate::common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use common::http::{Response, serve};
use common::{TestServer, create_server, settle, wait_until};
use futures::FutureExt;
use pi_mcp::runtime::{
    ConnectionOptions, InMemoryAuthStorageBackend, McpOAuthCredentialStore, McpServerConnection, ServerState,
    TransportFactory,
};
use pi_mcp::{
    InMemoryTransport, JsonRpcMessage, McpError, McpServerConfig, McpServerEntry, McpServerLog, McpTransport,
    RequestOptions, SharedTransport, TransportSink,
};
use serde_json::{Value, json};

type SendHook = Arc<dyn Fn(&JsonRpcMessage) -> Option<McpError> + Send + Sync>;

/// An in-memory transport whose sends can fail, like an HTTP transport would.
struct Hooked {
    inner: Arc<InMemoryTransport>,
    hook: SendHook,
}

#[async_trait]
impl McpTransport for Hooked {
    async fn start(&self, sink: TransportSink) -> Result<(), McpError> {
        self.inner.start(sink).await
    }

    async fn send(&self, message: &JsonRpcMessage) -> Result<(), McpError> {
        match (self.hook)(message) {
            Some(error) => Err(error),
            None => self.inner.send(message).await,
        }
    }

    async fn close(&self) {
        self.inner.close().await;
    }
}

fn http_error(status: u16, message: &str) -> McpError {
    McpError::Http { status, message: message.into(), body: String::new() }
}

/// A server answering tools/list with no tools, tools/call with "ok", and resources/read.
async fn fake_server() -> (Arc<InMemoryTransport>, TestServer) {
    let (transport, server) = create_server().await;
    server.set_result("tools/list", json!({ "tools": [] }));
    server.set_result("tools/call", json!({ "content": [{ "type": "text", "text": "ok" }] }));
    server.set_result("resources/read", json!({ "contents": [{ "uri": "docs://a", "text": "ok" }] }));
    (transport, server)
}

fn entry(config: Value) -> McpServerEntry {
    McpServerEntry::new("fake", serde_json::from_value::<McpServerConfig>(config).unwrap(), "test")
}

fn credentials() -> McpOAuthCredentialStore {
    McpOAuthCredentialStore::with_backend(Arc::new(InMemoryAuthStorageBackend::default()), None)
}

type Opener = Box<dyn Fn() -> SharedTransport + Send + Sync>;

/// A connection whose n-th connect uses the n-th transport.
fn connect_with(entry: McpServerEntry, transports: Vec<Opener>) -> (McpServerConnection, Arc<AtomicUsize>) {
    let opened = Arc::new(AtomicUsize::new(0));
    let count = opened.clone();
    let factory: TransportFactory = Arc::new(move |_, _, _| Ok(transports[count.fetch_add(1, Ordering::SeqCst)]()));
    let mut options = ConnectionOptions::new(entry, std::env::current_dir().unwrap(), credentials());
    options.create_transport = factory;
    (McpServerConnection::new(options), opened)
}

fn stdio() -> McpServerEntry {
    entry(json!({ "command": "unused" }))
}

fn opener(transport: Arc<InMemoryTransport>) -> Opener {
    let transport = Mutex::new(Some(transport));
    Box::new(move || transport.lock().unwrap().take().unwrap() as SharedTransport)
}

fn hooked(
    transport: Arc<InMemoryTransport>,
    hook: impl Fn(&JsonRpcMessage) -> Option<McpError> + Send + Sync + 'static,
) -> Opener {
    let transport = Mutex::new(Some(transport));
    let hook: SendHook = Arc::new(hook);
    Box::new(move || Arc::new(Hooked { inner: transport.lock().unwrap().take().unwrap(), hook: hook.clone() }))
}

fn ok_text() -> Value {
    json!({ "content": [{ "type": "text", "text": "ok" }] })
}

async fn call(connection: &McpServerConnection) -> Result<Value, McpError> {
    let result = connection.call_tool("echo", json!({}), RequestOptions::default()).await?;
    Ok(serde_json::to_value(result).unwrap())
}

#[tokio::test]
async fn starts_a_new_session_and_retries_once_when_the_session_expired() {
    let (first, _a) = fake_server().await;
    let (second, _b) = fake_server().await;
    let expire = |message: &JsonRpcMessage| {
        (message.method() == Some("tools/call")).then(|| McpError::SessionExpired { body: "gone".into() })
    };
    let (connection, opened) = connect_with(stdio(), vec![hooked(first, expire), opener(second)]);
    let (a, b) = futures::join!(call(&connection), call(&connection));
    assert_eq!(a.unwrap(), ok_text());
    assert_eq!(b.unwrap(), ok_text());
    assert_eq!(opened.load(Ordering::SeqCst), 2);
    connection.close().await;
}

#[tokio::test]
async fn connects_to_servers_without_the_tools_capability_without_listing_tools() {
    let (transport, server) = fake_server().await;
    server.set_result(
        "initialize",
        json!({ "protocolVersion": "2025-06-18", "capabilities": { "prompts": {} }, "serverInfo": { "name": "fake", "version": "1" } }),
    );
    let (connection, _) = connect_with(stdio(), vec![opener(transport)]);
    connection.get_client().await.unwrap();
    assert_eq!(connection.state(), ServerState::Connected);
    assert!(connection.tools().is_empty());
    let requests: Vec<_> = server
        .messages()
        .iter()
        .filter(|message| message.id().is_some())
        .filter_map(|message| message.method().map(str::to_string))
        .collect();
    assert_eq!(requests, ["initialize"]);
    connection.close().await;
}

#[tokio::test]
async fn marks_a_dropped_connection_and_reconnects_on_the_next_call() {
    let (first, first_server) = fake_server().await;
    let (second, _b) = fake_server().await;
    let (connection, opened) = connect_with(stdio(), vec![opener(first), opener(second)]);
    connection.get_client().await.unwrap();
    first_server.transport.close().await;
    wait_until(|| connection.state() == ServerState::Disconnected).await;
    assert_eq!(connection.error().as_deref(), Some("Connection closed"));
    assert_eq!(call(&connection).await.unwrap(), ok_text());
    assert_eq!(connection.state(), ServerState::Connected);
    assert_eq!(opened.load(Ordering::SeqCst), 2);
    connection.close().await;
}

fn http_entry() -> McpServerEntry {
    entry(json!({ "url": "http://unused.invalid", "headers": { "Authorization": "x" } }))
}

#[tokio::test]
async fn retries_http_connections_that_fail_with_a_transient_error() {
    let (first, _a) = fake_server().await;
    let (second, _b) = fake_server().await;
    let unavailable = |_: &JsonRpcMessage| Some(http_error(503, "MCP HTTP request failed with status 503"));
    let (connection, opened) = connect_with(http_entry(), vec![hooked(first, unavailable), opener(second)]);
    connection.get_client().await.unwrap();
    assert_eq!(connection.state(), ServerState::Connected);
    assert_eq!(opened.load(Ordering::SeqCst), 2);
    connection.close().await;

    let (third, _c) = fake_server().await;
    let bad = |_: &JsonRpcMessage| Some(http_error(400, "MCP HTTP request failed with status 400: bad"));
    let (failing, opened) = connect_with(http_entry(), vec![hooked(third, bad)]);
    let error = failing.get_client().await.unwrap_err().to_string();
    assert!(error.contains("status 400: bad"), "{error}");
    assert_eq!(failing.state(), ServerState::Failed);
    assert_eq!(opened.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn closes_a_connection_that_is_still_initializing_before_close_returns() {
    let (transport, server) = create_server().await;
    server.set_handler("initialize", |_| futures::future::pending::<Result<Value, McpError>>());
    let client_transport = transport.clone();
    let (connection, _) = connect_with(stdio(), vec![opener(transport)]);
    let opening = tokio::spawn({
        let connection = connection.clone();
        async move { connection.get_client().await.map(|_| ()) }
    });
    wait_until(|| server.methods().contains(&"initialize".to_string())).await;
    connection.close().await;
    assert!(client_transport.is_closed());
    let error = opening.await.unwrap().unwrap_err().to_string();
    assert!(error.contains("failed to connect"), "{error}");
    assert_eq!(connection.state(), ServerState::Closed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closes_a_transport_created_after_close_started() {
    // The factory waits until `close` cancelled the connection; the unbiased select then picks either
    // branch, and the transport must end closed in every round.
    for round in 0..32 {
        let (transport, _server) = fake_server().await;
        let created = transport.clone();
        let (entered, factory_entered) = tokio::sync::oneshot::channel::<()>();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let gate = Mutex::new((Some(entered), released));
        let opener: Opener = Box::new(move || {
            let mut gate = gate.lock().unwrap();
            if let Some(entered) = gate.0.take() {
                let _ = entered.send(());
            }
            let _ = tokio::task::block_in_place(|| gate.1.recv());
            transport.clone() as SharedTransport
        });
        let (connection, _) = connect_with(stdio(), vec![opener]);
        let opening = tokio::spawn({
            let connection = connection.clone();
            async move { connection.get_client().await.map(|_| ()) }
        });
        factory_entered.await.unwrap();
        let closing = tokio::spawn({
            let connection = connection.clone();
            async move { connection.close().await }
        });
        wait_until(|| connection.state() == ServerState::Closed).await;
        release.send(()).unwrap();
        closing.await.unwrap();
        assert!(opening.await.unwrap().is_err(), "round {round}");
        assert!(created.is_closed(), "round {round}: the transport is still open");
    }
}

#[tokio::test]
async fn stops_waiting_to_retry_a_connection_when_closed() {
    let (transport, _server) = fake_server().await;
    let unavailable = |_: &JsonRpcMessage| Some(http_error(503, "MCP HTTP request failed with status 503"));
    let (connection, _) = connect_with(http_entry(), vec![hooked(transport, unavailable)]);
    let opening = tokio::spawn({
        let connection = connection.clone();
        async move { connection.get_client().await.map(|_| ()) }
    });
    // The first try failed; the retry is 250 ms away.
    tokio::time::sleep(Duration::from_millis(30)).await;
    let started = std::time::Instant::now();
    connection.close().await;
    assert!(started.elapsed() < Duration::from_millis(200));
    let error = opening.await.unwrap().unwrap_err().to_string();
    assert!(error.contains("status 503"), "{error}");
}

#[tokio::test]
async fn retries_resource_reads_but_not_tool_calls_after_a_transient_http_error() {
    let (transport, _server) = fake_server().await;
    let failed = Mutex::new(Vec::<String>::new());
    let flaky = move |message: &JsonRpcMessage| {
        let method = message.method().unwrap_or_default().to_string();
        let mut failed = failed.lock().unwrap();
        if (method == "resources/read" || method == "tools/call") && !failed.contains(&method) {
            failed.push(method);
            return Some(http_error(502, "MCP HTTP request failed with status 502"));
        }
        None
    };
    let (connection, _) = connect_with(stdio(), vec![hooked(transport, flaky)]);
    let read = connection.read_resource("docs://a", RequestOptions::default()).await.unwrap();
    assert_eq!(serde_json::to_value(read).unwrap(), json!({ "contents": [{ "uri": "docs://a", "text": "ok" }] }));
    let error = call(&connection).await.unwrap_err().to_string();
    assert!(error.contains("status 502"), "{error}");
    connection.close().await;
}

#[tokio::test]
async fn asks_oauth_servers_that_keep_rejecting_requests_for_a_new_sign_in() {
    let (transport, _server) = fake_server().await;
    let rejected = |_: &JsonRpcMessage| Some(McpError::AuthRequired { body: String::new(), www_authenticate: None });
    let (connection, _) =
        connect_with(entry(json!({ "url": "http://unused.invalid" })), vec![hooked(transport, rejected)]);
    let error = connection.get_client().await.unwrap_err().to_string();
    assert_eq!(error, "MCP server \"fake\" requires sign-in. Run /mcp to sign in.");
    assert_eq!(connection.state(), ServerState::NeedsAuth);
    connection.close().await;
}

#[tokio::test]
async fn sends_the_provider_token_and_asks_for_the_provider_login_when_the_server_rejects_it() {
    let authorizations = Arc::new(Mutex::new(Vec::new()));
    let seen = authorizations.clone();
    let origin = serve(move |request, _| {
        seen.lock().unwrap().push(request.header("authorization").map(str::to_string));
        async { Response::status(401) }
    })
    .await;
    let config = json!({ "url": format!("{origin}/mcp"), "auth": { "provider": "radius" } });
    let entry = McpServerEntry::new("radius", serde_json::from_value(config).unwrap(), "test");
    let mut options = ConnectionOptions::new(entry, std::env::current_dir().unwrap(), credentials());
    options.provider_token =
        Some(Arc::new(|provider: String| async move { (provider == "radius").then(|| "tok".to_string()) }.boxed()));
    let connection = McpServerConnection::new(options);
    assert_eq!(connection.oauth_url(), None);
    let error = connection.get_client().await.unwrap_err().to_string();
    assert_eq!(error, "MCP server \"radius\" requires sign-in. Run /login radius to sign in.");
    assert_eq!(connection.state(), ServerState::NeedsAuth);
    assert_eq!(*authorizations.lock().unwrap(), [Some("Bearer tok".to_string())]);
    connection.close().await;
}

#[tokio::test]
async fn appends_server_log_messages_to_the_log_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mcp.log");
    let (transport, server) = fake_server().await;
    let opened = Arc::new(AtomicUsize::new(0));
    let factory_transport = Mutex::new(Some(transport));
    let mut options = ConnectionOptions::new(stdio(), dir.path().into(), credentials());
    let count = opened.clone();
    options.create_transport = Arc::new(move |_, _, _| {
        count.fetch_add(1, Ordering::SeqCst);
        Ok(factory_transport.lock().unwrap().take().unwrap() as SharedTransport)
    });
    options.log = Some(Arc::new(McpServerLog::new(&path)));
    let connection = McpServerConnection::new(options);
    connection.get_client().await.unwrap();
    let params = json!({ "level": "warning", "logger": "db", "data": "slow\nquery" });
    server.send(JsonRpcMessage::notification("notifications/message", Some(params))).await;
    let params = json!({ "level": "error", "data": { "code": 7 } });
    server.send(JsonRpcMessage::notification("notifications/message", Some(params))).await;
    wait_until(|| std::fs::read_to_string(&path).is_ok_and(|text| text.lines().count() == 3)).await;
    let text = std::fs::read_to_string(&path).unwrap();
    let lines: Vec<_> = text
        .lines()
        .map(|line| line.split_once(' ').map_or(line, |(first, rest)| if first.ends_with('Z') { rest } else { line }))
        .collect();
    assert_eq!(lines, ["[fake] warning db: slow", "    query", "[fake] error {\"code\":7}"]);
    connection.close().await;
}

#[tokio::test]
async fn resolves_the_oauth_client_secret_lazily() {
    let (transport, _server) = fake_server().await;
    let config = json!({ "url": "http://unused.invalid", "oauth": { "clientSecret": "!exit 1" } });
    let (connection, _) = connect_with(entry(config), vec![opener(transport)]);
    assert_eq!(call(&connection).await.unwrap(), ok_text());
    let error = connection.oauth_settings().unwrap_err();
    assert!(error.contains("oauth.clientSecret"), "{error}");
    connection.close().await;
}

#[tokio::test]
async fn refreshes_tools_when_the_server_says_they_changed() {
    let (transport, server) = fake_server().await;
    server.set_result(
        "initialize",
        json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": {}, "resources": {} }, "serverInfo": { "name": "fake", "version": "1" }, "instructions": "  Docs server.  " }),
    );
    let tool_updates = Arc::new(AtomicUsize::new(0));
    let updates = tool_updates.clone();
    let mut options = ConnectionOptions::new(stdio(), std::env::current_dir().unwrap(), credentials());
    let factory_transport = Mutex::new(Some(transport));
    options.create_transport =
        Arc::new(move |_, _, _| Ok(factory_transport.lock().unwrap().take().unwrap() as SharedTransport));
    options.on_tools = Some(Arc::new(move |_| {
        updates.fetch_add(1, Ordering::SeqCst);
    }));
    let connection = McpServerConnection::new(options);
    connection.get_client().await.unwrap();
    assert!(connection.has_resources());
    assert_eq!(connection.instructions().as_deref(), Some("Docs server."));
    assert_eq!(tool_updates.load(Ordering::SeqCst), 1);

    server.set_result("tools/list", json!({ "tools": [{ "name": "echo", "inputSchema": { "type": "object" } }] }));
    server.send(JsonRpcMessage::notification("notifications/tools/list_changed", None)).await;
    wait_until(|| connection.tools().len() == 1).await;
    settle().await;
    assert_eq!(tool_updates.load(Ordering::SeqCst), 2);
    // A change of the resources is no reason to list them.
    server.send(JsonRpcMessage::notification("notifications/resources/list_changed", None)).await;
    settle().await;
    assert_eq!(tool_updates.load(Ordering::SeqCst), 2);
    assert!(!server.methods().iter().any(|method| method.starts_with("resources/")));
    connection.close().await;
}

// #10526: listing every resource can take long (a large drive), so connecting must not wait for it.
#[tokio::test]
async fn connects_to_servers_with_resources_without_listing_them() {
    let (transport, server) = fake_server().await;
    server.set_result(
        "initialize",
        json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": {}, "resources": {} }, "serverInfo": { "name": "fake", "version": "1" } }),
    );
    let (connection, _) = connect_with(stdio(), vec![opener(transport)]);
    connection.get_client().await.unwrap();
    assert_eq!(connection.state(), ServerState::Connected);
    assert!(connection.has_resources());
    let requests: Vec<String> =
        server.methods().into_iter().filter(|method| !method.starts_with("notifications/")).collect();
    assert_eq!(requests, ["initialize", "tools/list"]);
    connection.close().await;
}

#[tokio::test]
async fn runs_stdio_servers_in_the_configured_working_directory() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("work")).unwrap();
    let config = json!({ "command": env!("CARGO_BIN_EXE_mcp_fake_server"), "cwd": "work" });
    let options = ConnectionOptions::new(entry(config), dir.path().into(), credentials());
    let connection = McpServerConnection::new(options);
    let result = connection.call_tool("cwd", json!({}), RequestOptions::default()).await.unwrap();
    let text = serde_json::to_value(&result).unwrap()["content"][0]["text"].as_str().unwrap().to_string();
    assert_eq!(std::fs::canonicalize(text).unwrap(), std::fs::canonicalize(dir.path().join("work")).unwrap());
    assert_eq!(connection.state(), ServerState::Connected);
    connection.close().await;
    assert_eq!(connection.state(), ServerState::Closed);
    let error = connection.get_client().await.unwrap_err().to_string();
    assert_eq!(error, "MCP server \"fake\" is shut down");
}

/// What an in-memory MCP 2026-07-28 server does with requests after it rejected `initialize`:
/// `Exit`: it is gone, as rmcp servers are; `Refuse`: it refuses them on that connection, as Python
/// servers tie a process to the revision of its first message; `Ignore`: it does not answer them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
    Stay,
    Exit,
    Refuse,
    Ignore,
}

type Recorded = Arc<Mutex<Vec<(String, Option<Value>)>>>;

fn recorded_methods(requests: &Recorded) -> Vec<String> {
    requests.lock().unwrap().iter().map(|(method, _)| method.clone()).collect()
}

/// In-memory server that only speaks MCP 2026-07-28 and records requests: it rejects `initialize`.
/// `list_changed` advertises tool list changes.
async fn stateless_server(
    requests: Recorded,
    after: After,
    list_changed: bool,
) -> (Arc<InMemoryTransport>, TestServer) {
    let (transport, server) = create_server().await;
    let rejected = Arc::new(std::sync::atomic::AtomicBool::new(false));
    for method in ["initialize", "server/discover", "subscriptions/listen", "tools/list", "tools/call"] {
        let (requests, rejected, handle) = (requests.clone(), rejected.clone(), server.clone());
        server.set_handler(method, move |params| {
            requests.lock().unwrap().push((method.to_string(), params));
            let was_rejected = rejected.load(Ordering::SeqCst);
            if method == "initialize" {
                rejected.store(true, Ordering::SeqCst);
            }
            let server = handle.clone();
            async move {
                match after {
                    After::Exit if was_rejected => {
                        server.transport.close().await;
                        return futures::future::pending().await;
                    }
                    After::Refuse if was_rejected => {
                        return Err(McpError::rpc(-32600, "This connection serves the handshake protocol era"));
                    }
                    After::Ignore if was_rejected => return futures::future::pending().await,
                    _ => {}
                }
                match method {
                    "initialize" => Err(McpError::Rpc {
                        code: -32022,
                        message: "Unsupported protocol version".into(),
                        data: Some(json!({ "supported": ["2026-07-28"] })),
                    }),
                    "server/discover" => Ok(
                        json!({ "supportedVersions": ["2026-07-28"], "capabilities": { "tools": { "listChanged": list_changed } } }),
                    ),
                    "subscriptions/listen" => {
                        let id = server
                            .messages()
                            .into_iter()
                            .filter_map(|message| match message {
                                JsonRpcMessage::Request { id, method, .. } if method == "subscriptions/listen" => Some(id),
                                _ => None,
                            })
                            .next_back()
                            .unwrap();
                        let meta = json!({ "io.modelcontextprotocol/subscriptionId": id.to_value() });
                        let params = json!({ "_meta": meta, "notifications": { "toolsListChanged": true } });
                        let ack = JsonRpcMessage::notification("notifications/subscriptions/acknowledged", Some(params));
                        server.send(ack).await;
                        futures::future::pending().await
                    }
                    "tools/list" => Ok(json!({ "tools": [{ "name": "echo", "inputSchema": { "type": "object" } }] })),
                    _ => Ok(json!({ "resultType": "complete", "content": [{ "type": "text", "text": "ok" }] })),
                }
            }
        });
    }
    (transport, server)
}

#[tokio::test]
async fn connects_to_servers_that_only_speak_mcp_2026_07_28_asking_for_log_messages() {
    let dir = tempfile::tempdir().unwrap();
    let requests: Recorded = Arc::default();
    let (transport, _server) = stateless_server(requests.clone(), After::Stay, false).await;
    let factory_transport = Mutex::new(Some(transport));
    let mut options = ConnectionOptions::new(stdio(), dir.path().into(), credentials());
    options.create_transport =
        Arc::new(move |_, _, _| Ok(factory_transport.lock().unwrap().take().unwrap() as SharedTransport));
    options.log = Some(Arc::new(McpServerLog::new(dir.path().join("mcp.log"))));
    let connection = McpServerConnection::new(options);
    assert_eq!(connection.get_client().await.unwrap().protocol_version().as_deref(), Some("2026-07-28"));
    assert_eq!(connection.tools().iter().map(|tool| tool.name.as_str()).collect::<Vec<_>>(), ["echo"]);
    assert_eq!(
        call(&connection).await.unwrap(),
        json!({ "resultType": "complete", "content": [{ "type": "text", "text": "ok" }] })
    );
    assert_eq!(recorded_methods(&requests), ["initialize", "server/discover", "tools/list", "tools/call"]);
    let meta = requests.lock().unwrap()[1].1.clone().unwrap()["_meta"].clone();
    assert_eq!(meta["io.modelcontextprotocol/protocolVersion"], "2026-07-28");
    assert_eq!(meta["io.modelcontextprotocol/clientInfo"]["name"], "pi");
    assert_eq!(meta["io.modelcontextprotocol/clientCapabilities"]["roots"], json!({}));
    assert_eq!(meta["io.modelcontextprotocol/logLevel"], "info");
    connection.close().await;

    // Pinned, the server is not asked to initialize.
    let requests: Recorded = Arc::default();
    let (transport, _server) = stateless_server(requests.clone(), After::Stay, false).await;
    let pinned = entry(json!({ "command": "unused", "protocol": "2026-07-28" }));
    let (connection, _) = connect_with(pinned, vec![opener(transport)]);
    connection.get_client().await.unwrap();
    assert_eq!(recorded_methods(&requests), ["server/discover", "tools/list"]);
    connection.close().await;
}

#[tokio::test]
async fn starts_a_stdio_server_again_with_mcp_2026_07_28_when_it_is_gone_after_rejecting_initialize() {
    let requests: Recorded = Arc::default();
    let (first, _a) = stateless_server(requests.clone(), After::Exit, false).await;
    let (second, _b) = stateless_server(requests.clone(), After::Exit, false).await;
    let (connection, opened) = connect_with(stdio(), vec![opener(first), opener(second)]);
    assert_eq!(connection.get_client().await.unwrap().protocol_version().as_deref(), Some("2026-07-28"));
    assert_eq!(opened.load(Ordering::SeqCst), 2);
    assert_eq!(recorded_methods(&requests), ["initialize", "server/discover", "server/discover", "tools/list"]);
    connection.close().await;

    // Only once, and not for servers that answer `initialize`.
    let (transport, _server) = fake_server().await;
    let (legacy, opened) = connect_with(stdio(), vec![opener(transport)]);
    legacy.get_client().await.unwrap();
    assert_eq!(opened.load(Ordering::SeqCst), 1);
    legacy.close().await;
}

#[tokio::test]
async fn starts_a_stdio_server_again_with_mcp_2026_07_28_when_it_refuses_it_after_rejecting_initialize() {
    let requests: Recorded = Arc::default();
    let (first, _a) = stateless_server(requests.clone(), After::Refuse, false).await;
    let (second, _b) = stateless_server(requests.clone(), After::Refuse, false).await;
    let (connection, opened) = connect_with(stdio(), vec![opener(first), opener(second)]);
    assert_eq!(connection.get_client().await.unwrap().protocol_version().as_deref(), Some("2026-07-28"));
    assert_eq!(opened.load(Ordering::SeqCst), 2);
    assert_eq!(recorded_methods(&requests), ["initialize", "server/discover", "server/discover", "tools/list"]);
    connection.close().await;
}

#[tokio::test]
async fn reports_the_first_failure_when_starting_the_server_again_does_not_help_and_not_after_a_timeout() {
    let requests: Recorded = Arc::default();
    let (refusing_transport, _a) = stateless_server(requests.clone(), After::Refuse, false).await;
    let (legacy_transport, legacy) = create_server().await;
    legacy.set_result(
        "initialize",
        json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "fake", "version": "1" } }),
    );
    let (refusing, opened) = connect_with(stdio(), vec![opener(refusing_transport), opener(legacy_transport)]);
    // The rejection proved a server of 2026-07-28, so its refusal of server/discover is the error.
    assert_eq!(
        refusing.get_client().await.unwrap_err().to_string(),
        "MCP server \"fake\" failed to connect: This connection serves the handshake protocol era"
    );
    assert_eq!(opened.load(Ordering::SeqCst), 2);

    let (ignoring_transport, _b) = stateless_server(requests.clone(), After::Ignore, false).await;
    let (ignoring, opened) =
        connect_with(entry(json!({ "command": "unused", "timeout": 0.05 })), vec![opener(ignoring_transport)]);
    let error = ignoring.get_client().await.unwrap_err().to_string();
    assert!(error.contains("MCP request timed out after 50ms"), "{error}");
    assert_eq!(opened.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn follows_tool_changes_of_mcp_2026_07_28_servers_through_a_subscription() {
    let requests: Recorded = Arc::default();
    let (transport, server) = stateless_server(requests.clone(), After::Stay, true).await;
    let pinned = entry(json!({ "command": "unused", "protocol": "2026-07-28" }));
    let (connection, _) = connect_with(pinned, vec![opener(transport)]);
    connection.get_client().await.unwrap();
    wait_until(|| recorded_methods(&requests).iter().any(|method| method == "subscriptions/listen")).await;
    let listen = requests.lock().unwrap().iter().find(|(method, _)| method == "subscriptions/listen").cloned().unwrap();
    assert_eq!(listen.1.unwrap()["notifications"], json!({ "toolsListChanged": true }));

    server.send(JsonRpcMessage::notification("notifications/tools/list_changed", Some(json!({})))).await;
    wait_until(|| recorded_methods(&requests).iter().filter(|method| *method == "tools/list").count() == 2).await;
    connection.close().await;
}
