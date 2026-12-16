//! The stateless revision (MCP 2026-07-28) against an in-memory server, ported from the
//! "McpClient on the stateless revision" and "McpClient subscriptions" cases of
//! `packages/mcp/test/client.test.ts`.

use crate::common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use common::{TestServer, connect, create_server, wait_until};
use pi_mcp::{
    InMemoryTransport, JsonRpcMessage, McpClient, McpClientOptions, McpError, McpProtocolMode, McpTransport,
    RequestOptions, Root, SubscriptionFilter, TransportSink,
};
use serde_json::{Value, json};

type Sent = Arc<Mutex<Vec<(String, Vec<(String, String)>)>>>;

fn stateless_meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": { "name": "test-client", "version": "1.0.0" },
        "io.modelcontextprotocol/clientCapabilities": { "roots": {} }
    })
}

/// A server that only speaks MCP 2026-07-28: it rejects `initialize` as SDK servers without legacy support do.
async fn create_stateless_server() -> (Arc<InMemoryTransport>, TestServer) {
    let (transport, server) = create_server().await;
    server.set_handler("initialize", |_| async {
        Err(McpError::Rpc {
            code: -32022,
            message: "Unsupported protocol version: 2025-11-25".into(),
            data: Some(json!({ "supported": ["2026-07-28"], "requested": "2025-11-25" })),
        })
    });
    server.set_result(
        "server/discover",
        json!({
            "supportedVersions": ["2026-07-28"],
            "capabilities": { "tools": {} },
            "instructions": "Stateless tools.",
            "resultType": "complete",
            "_meta": { "io.modelcontextprotocol/serverInfo": { "name": "stateless-server", "version": "3.0.0" } }
        }),
    );
    (transport, server)
}

fn requests_of(server: &TestServer) -> Vec<(Value, String, Option<Value>)> {
    server
        .messages()
        .into_iter()
        .filter_map(|message| match message {
            JsonRpcMessage::Request { id, method, params } => Some((id.to_value(), method, params)),
            _ => None,
        })
        .collect()
}

fn methods_of(server: &TestServer) -> Vec<String> {
    requests_of(server).into_iter().map(|(_, method, _)| method).collect()
}

/// Stands in for HTTP when `sends_headers` is set, and records the headers the client asks for.
struct Recording {
    inner: Arc<InMemoryTransport>,
    sends_headers: bool,
    sent: Sent,
}

impl Recording {
    fn record(&self, message: &JsonRpcMessage, headers: &[(String, String)]) {
        if let Some(method) = message.method() {
            self.sent.lock().unwrap().push((method.to_string(), headers.to_vec()));
        }
    }
}

#[async_trait]
impl McpTransport for Recording {
    async fn start(&self, sink: TransportSink) -> Result<(), McpError> {
        self.inner.start(sink).await
    }

    async fn send(&self, message: &JsonRpcMessage) -> Result<(), McpError> {
        self.record(message, &[]);
        self.inner.send(message).await
    }

    async fn send_with_headers(&self, message: &JsonRpcMessage, headers: &[(String, String)]) -> Result<(), McpError> {
        self.record(message, headers);
        self.inner.send(message).await
    }

    async fn close(&self) {
        self.inner.close().await;
    }

    fn sends_headers(&self) -> bool {
        self.sends_headers
    }
}

#[derive(Default)]
struct StatelessOptions {
    protocol: Option<McpProtocolMode>,
    log_level: Option<&'static str>,
    no_headers: bool,
    capabilities: Option<Value>,
}

fn client_options() -> McpClientOptions {
    McpClientOptions::new("test-client", "1.0.0")
}

async fn connect_stateless(options: StatelessOptions) -> (McpClient, TestServer, Sent) {
    let (inner, server) = create_stateless_server().await;
    let sent: Sent = Arc::default();
    let transport = Arc::new(Recording { inner, sends_headers: !options.no_headers, sent: sent.clone() });
    let client = McpClient::new(McpClientOptions {
        roots: Some(vec![Root { uri: "file:///workspace".into(), name: Some("workspace".into()) }]),
        protocol: options.protocol,
        log_level: options.log_level.map(str::to_string),
        capabilities: options.capabilities.and_then(|value| value.as_object().cloned()).unwrap_or_default(),
        ..client_options()
    });
    client.connect(transport).await.unwrap();
    (client, server, sent)
}

fn headers(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()
}

#[tokio::test]
async fn asks_with_server_discover_only_when_the_server_rejects_initialize() {
    let (client, server, _) =
        connect_stateless(StatelessOptions { log_level: Some("info"), ..Default::default() }).await;
    assert_eq!(client.protocol_version().as_deref(), Some("2026-07-28"));
    assert_eq!(
        serde_json::to_value(client.server_info().unwrap()).unwrap(),
        json!({ "name": "stateless-server", "version": "3.0.0" })
    );
    assert_eq!(serde_json::to_value(client.server_capabilities().unwrap()).unwrap(), json!({ "tools": {} }));
    assert_eq!(client.instructions().as_deref(), Some("Stateless tools."));
    server.set_result("tools/list", json!({ "tools": [] }));
    client.list_tools(RequestOptions::default()).await.unwrap();
    let requests = requests_of(&server);
    assert_eq!(methods_of(&server), ["initialize", "server/discover", "tools/list"]);
    // No handshake notification; every request names the version, the client, and the log level.
    assert_eq!(server.messages().len(), requests.len());
    let mut meta = stateless_meta();
    meta["io.modelcontextprotocol/logLevel"] = json!("info");
    assert_eq!(requests[1].2, Some(json!({ "_meta": meta })));
    assert_eq!(requests[2].2, Some(json!({ "_meta": meta })));
    client.close().await;
}

#[tokio::test]
async fn speaks_only_the_stateless_revision_when_pinned() {
    let pinned = StatelessOptions { protocol: Some(McpProtocolMode::Stateless), ..Default::default() };
    let (client, server, _) = connect_stateless(pinned).await;
    assert_eq!(client.protocol_version().as_deref(), Some("2026-07-28"));
    assert_eq!(methods_of(&server), ["server/discover"]);
    client.close().await;

    let (transport, legacy) = create_server().await;
    let client = McpClient::new(McpClientOptions { protocol: Some(McpProtocolMode::Stateless), ..client_options() });
    let error = client.connect(transport).await.unwrap_err();
    assert_eq!(error.to_string(), "Method not found: server/discover");
    assert_eq!(methods_of(&legacy), ["server/discover"]);
}

#[tokio::test]
async fn reports_the_initialize_error_when_server_discover_fails_too() {
    let (transport, server) = create_server().await;
    server.set_handler("initialize", |_| async { Err(McpError::rpc(-32600, "bad initialize")) });
    let error = McpClient::new(client_options()).connect(transport).await.unwrap_err();
    assert_eq!(error.to_string(), "bad initialize");
    assert!(matches!(error, McpError::InitializeRejected { .. }));
    assert_eq!(methods_of(&server), ["initialize", "server/discover"]);

    // A server that ignores the request does not hold up the error for longer than the request timeout.
    let (transport, silent) = create_server().await;
    silent.set_handler("initialize", |_| async { Err(McpError::rpc(-32600, "bad initialize")) });
    silent.set_handler("server/discover", |_| futures::future::pending());
    let waiting =
        McpClient::new(McpClientOptions { request_timeout: Some(Duration::from_millis(20)), ..client_options() });
    assert_eq!(waiting.connect(transport).await.unwrap_err().to_string(), "bad initialize");
}

#[tokio::test]
async fn asks_with_server_discover_when_initialize_is_answered_with_the_stateless_revision() {
    let (transport, server) = create_stateless_server().await;
    server.set_result(
        "initialize",
        json!({ "protocolVersion": "2026-07-28", "capabilities": {}, "serverInfo": { "name": "stateless-server", "version": "3.0.0" } }),
    );
    let client = McpClient::new(client_options());
    client.connect(transport).await.unwrap();
    assert_eq!(client.protocol_version().as_deref(), Some("2026-07-28"));
    assert_eq!(server.methods(), ["initialize", "server/discover"]);
    client.close().await;
}

#[tokio::test]
async fn reports_the_server_discover_error_when_the_rejection_proved_a_stateless_server() {
    let (transport, server) = create_stateless_server().await;
    server.set_handler("server/discover", |_| async {
        Err(McpError::rpc(-32021, "Missing required client capability: elicitation"))
    });
    let error = McpClient::new(client_options()).connect(transport).await.unwrap_err();
    assert_eq!(error.to_string(), "Missing required client capability: elicitation");
}

#[tokio::test]
async fn reports_the_initialize_rejection_when_the_server_is_gone_after_it() {
    let (transport, server) = create_stateless_server().await;
    let closing = server.clone();
    server.set_handler("server/discover", move |_| {
        let closing = closing.clone();
        async move {
            closing.transport.close().await;
            futures::future::pending().await
        }
    });
    let error = McpClient::new(client_options()).connect(transport).await.unwrap_err();
    let McpError::InitializeRejected { message, rejection, discover_error } = error else {
        panic!("expected an initialize rejection, got {error:?}")
    };
    assert_eq!(message, "Unsupported protocol version: 2025-11-25");
    assert!(matches!(*rejection, McpError::Rpc { code: -32022, .. }));
    assert!(matches!(*discover_error, McpError::ConnectionClosed(_)));
}

#[tokio::test]
async fn bounds_the_request_that_opens_the_connection_with_connect_timeout() {
    let (transport, server) = create_stateless_server().await;
    server.set_handler("server/discover", |_| futures::future::pending());
    let client = McpClient::new(McpClientOptions {
        protocol: Some(McpProtocolMode::Stateless),
        request_timeout: Some(Duration::from_secs(60)),
        connect_timeout: Some(Duration::from_millis(20)),
        ..client_options()
    });
    assert_eq!(client.connect(transport).await.unwrap_err().to_string(), "MCP request timed out after 20ms");
}

#[tokio::test]
async fn does_not_ask_with_server_discover_when_initialize_fails_without_an_answer() {
    let (transport, server) = create_server().await;
    server.set_handler("initialize", |_| futures::future::pending());
    let client =
        McpClient::new(McpClientOptions { request_timeout: Some(Duration::from_millis(5)), ..client_options() });
    assert!(matches!(client.connect(transport).await.unwrap_err(), McpError::Timeout(5)));
    assert_eq!(methods_of(&server), ["initialize"]);
}

#[tokio::test]
async fn rejects_a_discover_result_without_this_clients_version() {
    let (transport, server) = create_stateless_server().await;
    server.set_result("server/discover", json!({ "supportedVersions": ["2027-01-01"], "capabilities": {} }));
    let client = McpClient::new(McpClientOptions { protocol: Some(McpProtocolMode::Stateless), ..client_options() });
    assert_eq!(
        client.connect(transport).await.unwrap_err().to_string(),
        "MCP server supports none of this client's protocol versions: 2027-01-01"
    );
}

#[tokio::test]
async fn answers_input_requests_and_sends_the_request_again_until_it_completes() {
    let (client, server, _) = connect_stateless(StatelessOptions::default()).await;
    server.set_handler("tools/call", |params| async move {
        let params = params.unwrap_or_default();
        Ok(match params.get("requestState") {
            None => json!({
                "resultType": "input_required",
                "inputRequests": { "roots": { "method": "roots/list" } },
                "requestState": "state-1"
            }),
            Some(_) => json!({
                "resultType": "complete",
                "content": [{ "type": "text", "text": params["inputResponses"].to_string() }]
            }),
        })
    });
    let result = client.call_tool("needs-roots", Some(json!({ "a": 1 })), RequestOptions::default()).await.unwrap();
    let roots = json!({ "roots": { "roots": [{ "uri": "file:///workspace", "name": "workspace" }] } });
    assert_eq!(
        serde_json::to_value(&result).unwrap()["content"],
        json!([{ "type": "text", "text": roots.to_string() }])
    );
    let calls: Vec<_> = requests_of(&server).into_iter().filter(|(_, method, _)| method == "tools/call").collect();
    let params: Vec<Option<Value>> = calls.iter().map(|(_, _, params)| params.clone()).collect();
    assert_eq!(
        params,
        [
            Some(json!({ "name": "needs-roots", "arguments": { "a": 1 }, "_meta": stateless_meta() })),
            Some(json!({
                "name": "needs-roots",
                "arguments": { "a": 1 },
                "inputResponses": roots,
                "requestState": "state-1",
                "_meta": stateless_meta()
            })),
        ]
    );
    // Every attempt is a new request.
    assert_ne!(calls[0].0, calls[1].0);
    client.close().await;
}

#[tokio::test]
async fn fails_requests_that_ask_for_input_the_client_does_not_provide_or_that_never_complete() {
    let (client, server, _) = connect_stateless(StatelessOptions::default()).await;
    server.set_handler("tools/call", |params| async move {
        Ok(if params.unwrap_or_default()["name"] == "form" {
            json!({ "resultType": "input_required", "inputRequests": { "form": { "method": "elicitation/create", "params": {} } } })
        } else {
            json!({ "resultType": "input_required", "requestState": "again" })
        })
    });
    let call = |name: &'static str| client.call_tool(name, None, RequestOptions::default());
    assert_eq!(
        call("form").await.unwrap_err().to_string(),
        "MCP server asked for input this client does not provide: elicitation/create"
    );
    assert_eq!(call("loop").await.unwrap_err().to_string(), "MCP tools/call still asks for input after 16 rounds");
    server.set_result("tools/list", json!({ "resultType": "input_required", "requestState": "x" }));
    assert_eq!(
        client.list_tools(RequestOptions::default()).await.unwrap_err().to_string(),
        "MCP tools/list result asks for input, which it may not"
    );
    server.set_result("tools/list", json!({ "resultType": "task", "tools": [] }));
    assert_eq!(
        client.list_tools(RequestOptions::default()).await.unwrap_err().to_string(),
        "Unsupported MCP tools/list result type: task"
    );
    server.set_result("tools/list", json!({ "resultType": 1, "tools": [] }));
    assert_eq!(
        client.list_tools(RequestOptions::default()).await.unwrap_err().to_string(),
        "Unsupported MCP tools/list result type: 1"
    );
    server.set_result("tools/call", json!({ "resultType": "upload_required", "uploads": [], "requestState": "s" }));
    assert_eq!(
        call("upload").await.unwrap_err().to_string(),
        "Unsupported MCP tools/call result type: upload_required"
    );
    client.close().await;
}

#[tokio::test]
async fn declares_extensions_and_reads_the_servers() {
    let extensions = json!({ "io.modelcontextprotocol/files": { "upload": {} } });
    let capabilities = Some(json!({ "extensions": extensions }));
    let (client, server, _) = connect_stateless(StatelessOptions { capabilities, ..Default::default() }).await;
    server.set_result("tools/list", json!({ "tools": [] }));
    client.list_tools(RequestOptions::default()).await.unwrap();
    let (_, _, params) = requests_of(&server).pop().unwrap();
    let mut meta = stateless_meta();
    meta["io.modelcontextprotocol/clientCapabilities"] = json!({ "extensions": extensions, "roots": {} });
    assert_eq!(params, Some(json!({ "_meta": meta })));
    client.close().await;

    let (transport, advertising) = create_stateless_server().await;
    advertising.set_result(
        "server/discover",
        json!({
            "supportedVersions": ["2026-07-28"],
            "capabilities": { "tools": {}, "extensions": { "io.modelcontextprotocol/files": { "maxInlineBytes": 1024 } } }
        }),
    );
    let discovering =
        McpClient::new(McpClientOptions { protocol: Some(McpProtocolMode::Stateless), ..client_options() });
    discovering.connect(transport).await.unwrap();
    assert_eq!(
        discovering.server_capabilities().unwrap().0.get("extensions"),
        Some(&json!({ "io.modelcontextprotocol/files": { "maxInlineBytes": 1024 } }))
    );
    discovering.close().await;
}

fn answering(seen: Arc<Mutex<Vec<Value>>>, request_state: Result<&'static str, &'static str>) -> RequestOptions {
    RequestOptions {
        on_extension_result: Some(Arc::new(move |result, _| {
            seen.lock().unwrap().push(result);
            Box::pin(async move { request_state.map(str::to_string).map_err(McpError::other) })
        })),
        ..RequestOptions::default()
    }
}

#[tokio::test]
async fn answers_extension_results_with_on_extension_result_and_sends_the_same_request_again() {
    let (client, server, sent) = connect_stateless(StatelessOptions::default()).await;
    server.set_result(
        "tools/list",
        json!({ "tools": [
            { "name": "save", "inputSchema": { "type": "object", "properties": { "folder": { "type": "string", "x-mcp-header": "Folder" } } } }
        ] }),
    );
    client.list_tools(RequestOptions::default()).await.unwrap();
    let upload =
        json!({ "resultType": "upload_required", "uploads": [{ "fileId": "f1" }], "requestState": "uploaded" });
    let first = upload.clone();
    server.set_handler("tools/call", move |params| {
        let first = first.clone();
        async move {
            Ok(match params.unwrap_or_default().get("requestState").and_then(Value::as_str) {
                None => first,
                // A later round of the same request may still ask for input.
                Some("uploaded") => json!({
                    "resultType": "input_required",
                    "inputRequests": { "roots": { "method": "roots/list" } },
                    "requestState": "r"
                }),
                Some(_) => json!({ "content": [{ "type": "text", "text": "saved" }] }),
            })
        }
    });
    let args = json!({ "folder": "docs", "file": { "id": "f1", "mimeType": "text/plain", "size": 3 } });
    let seen = Arc::new(Mutex::new(Vec::new()));
    let result = client.call_tool("save", Some(args.clone()), answering(seen.clone(), Ok("uploaded"))).await.unwrap();
    assert_eq!(serde_json::to_value(&result).unwrap()["content"], json!([{ "type": "text", "text": "saved" }]));
    assert_eq!(*seen.lock().unwrap(), [upload]);

    let calls: Vec<_> = requests_of(&server).into_iter().filter(|(_, method, _)| method == "tools/call").collect();
    let params: Vec<Option<Value>> = calls.iter().map(|(_, _, params)| params.clone()).collect();
    assert_eq!(
        params,
        [
            Some(json!({ "name": "save", "arguments": args, "_meta": stateless_meta() })),
            Some(json!({ "name": "save", "arguments": args, "requestState": "uploaded", "_meta": stateless_meta() })),
            Some(json!({
                "name": "save",
                "arguments": args,
                "inputResponses": { "roots": { "roots": [{ "uri": "file:///workspace", "name": "workspace" }] } },
                "requestState": "r",
                "_meta": stateless_meta()
            })),
        ]
    );
    let ids: std::collections::HashSet<String> = calls.iter().map(|(id, _, _)| id.to_string()).collect();
    assert_eq!(ids.len(), 3);
    let sent = sent.lock().unwrap().clone();
    let last: Vec<_> = sent[sent.len() - 3..].iter().map(|(_, headers)| headers.clone()).collect();
    assert_eq!(last, vec![headers(&[("Mcp-Param-Folder", "docs")]); 3]);
    client.close().await;
}

#[tokio::test]
async fn does_not_send_the_request_again_when_the_handler_fails_or_the_next_attempt_does() {
    let (client, server, _) = connect_stateless(StatelessOptions::default()).await;
    server.set_handler("tools/call", |params| async move {
        if params.unwrap_or_default().get("requestState").is_none() {
            return Ok(json!({ "resultType": "upload_required", "uploads": [], "requestState": "s" }));
        }
        std::future::pending().await
    });
    let tool_calls = || methods_of(&server).iter().filter(|method| *method == "tools/call").count();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let error = client.call_tool("save", Some(json!({})), answering(seen.clone(), Err("upload failed"))).await;
    assert_eq!(error.unwrap_err().to_string(), "upload failed");
    assert_eq!(tool_calls(), 1);

    // The outcome of an attempt that gets no answer is unknown: the tool may have run.
    let options = RequestOptions { timeout: Some(Duration::from_millis(20)), ..answering(seen, Ok("s")) };
    let error = client.call_tool("save", Some(json!({})), options).await.unwrap_err();
    assert!(matches!(error, McpError::Timeout(_)), "{error:?}");
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(tool_calls(), 3);
    client.close().await;
}

#[tokio::test]
async fn mirrors_x_mcp_header_arguments_into_headers_and_leaves_out_tools_with_invalid_annotations() {
    let (client, server, sent) = connect_stateless(StatelessOptions::default()).await;
    let errors = Arc::new(Mutex::new(Vec::new()));
    let recorded = errors.clone();
    client.on_error(move |error| recorded.lock().unwrap().push(error.to_string()));
    server.set_result(
        "tools/list",
        json!({ "tools": [
            { "name": "deploy", "inputSchema": { "type": "object", "properties": { "region": { "type": "string", "x-mcp-header": "Region" } } } },
            { "name": "broken", "inputSchema": { "type": "object", "properties": { "data": { "type": "object", "x-mcp-header": "Data" } } } }
        ] }),
    );
    let tools = client.list_tools(RequestOptions::default()).await.unwrap();
    assert_eq!(tools.iter().map(|tool| tool.name.as_str()).collect::<Vec<_>>(), ["deploy"]);
    assert_eq!(
        *errors.lock().unwrap(),
        ["Excluded MCP tool \"broken\": x-mcp-header \"Data\" must be on a string, integer, or boolean property"]
    );

    server.set_result("tools/call", json!({ "content": [] }));
    client.call_tool("deploy", Some(json!({ "region": "us-west1" })), RequestOptions::default()).await.unwrap();
    let last = sent.lock().unwrap().last().cloned().unwrap();
    assert_eq!(last, ("tools/call".to_string(), headers(&[("Mcp-Param-Region", "us-west1")])));
    client.close().await;
}

#[tokio::test]
async fn keeps_tools_with_invalid_x_mcp_header_annotations_on_transports_without_headers() {
    let (client, server, sent) = connect_stateless(StatelessOptions { no_headers: true, ..Default::default() }).await;
    server.set_result(
        "tools/list",
        json!({ "tools": [{ "name": "broken", "inputSchema": { "type": "object", "properties": { "data": { "type": "object", "x-mcp-header": "Data" } } } }] }),
    );
    let tools = client.list_tools(RequestOptions::default()).await.unwrap();
    assert_eq!(tools.iter().map(|tool| tool.name.as_str()).collect::<Vec<_>>(), ["broken"]);
    server.set_result("tools/call", json!({ "content": [] }));
    client.call_tool("broken", Some(json!({ "data": {} })), RequestOptions::default()).await.unwrap();
    assert_eq!(sent.lock().unwrap().last().cloned().unwrap(), ("tools/call".to_string(), Vec::new()));
    client.close().await;
}

#[tokio::test]
async fn pings_with_server_discover_as_the_stateless_revision_has_no_ping() {
    let (client, server, _) = connect_stateless(StatelessOptions::default()).await;
    client.ping(RequestOptions::default()).await.unwrap();
    assert_eq!(methods_of(&server).last().map(String::as_str), Some("server/discover"));
    client.close().await;
}

#[tokio::test]
async fn lists_the_tools_again_and_retries_once_when_the_server_reports_mismatching_headers() {
    let (client, server, sent) = connect_stateless(StatelessOptions::default()).await;
    server.set_result(
        "tools/list",
        json!({ "tools": [{ "name": "deploy", "inputSchema": { "type": "object", "properties": { "region": { "type": "string", "x-mcp-header": "Region" } } } }] }),
    );
    let calls = Arc::new(AtomicUsize::new(0));
    server.set_handler("tools/call", move |_| {
        let first = calls.fetch_add(1, Ordering::SeqCst) == 0;
        async move {
            if first {
                return Err(McpError::rpc(-32020, "Header mismatch: Mcp-Param-Region"));
            }
            Ok(json!({ "content": [{ "type": "text", "text": "ok" }] }))
        }
    });
    // Called before the tools were listed: no bindings yet.
    let result = client.call_tool("deploy", Some(json!({ "region": "eu" })), RequestOptions::default()).await.unwrap();
    assert_eq!(serde_json::to_value(result).unwrap(), json!({ "content": [{ "type": "text", "text": "ok" }] }));
    let last: Vec<_> = sent.lock().unwrap().iter().rev().take(3).rev().cloned().collect();
    assert_eq!(
        last,
        [
            ("tools/call".to_string(), Vec::new()),
            ("tools/list".to_string(), Vec::new()),
            ("tools/call".to_string(), headers(&[("Mcp-Param-Region", "eu")])),
        ]
    );

    server.set_handler("tools/call", |_| async { Err(McpError::rpc(-32020, "Header mismatch")) });
    let error = client.call_tool("deploy", Some(json!({ "region": "eu" })), RequestOptions::default()).await;
    assert_eq!(error.unwrap_err().to_string(), "Header mismatch");
    client.close().await;
}

/// The id of the latest `subscriptions/listen` request.
fn last_listen(server: &TestServer) -> Value {
    let mut listens = requests_of(server).into_iter().filter(|(_, method, _)| method == "subscriptions/listen");
    listens.next_back().map(|(id, _, _)| id).unwrap_or_default()
}

/// A stateless server whose `subscriptions/listen` acknowledges with `agreed` and stays open.
async fn listening(agreed: Value) -> (McpClient, TestServer) {
    let (client, server, _) = connect_stateless(StatelessOptions::default()).await;
    let acknowledging = server.clone();
    server.set_handler("subscriptions/listen", move |_| {
        let (server, agreed) = (acknowledging.clone(), agreed.clone());
        async move {
            let meta = json!({ "io.modelcontextprotocol/subscriptionId": last_listen(&server) });
            let params = json!({ "_meta": meta, "notifications": agreed });
            server.send(JsonRpcMessage::notification("notifications/subscriptions/acknowledged", Some(params))).await;
            futures::future::pending().await
        }
    });
    (client, server)
}

fn tools_filter() -> SubscriptionFilter {
    SubscriptionFilter { tools_list_changed: Some(true), ..SubscriptionFilter::default() }
}

#[tokio::test]
async fn opens_a_stream_delivers_its_notifications_and_ends_it_when_closed() {
    let (client, server) = listening(json!({ "toolsListChanged": true, "bogus": 1 })).await;
    let changed = Arc::new(Mutex::new(Vec::new()));
    let recorded = changed.clone();
    client.on_notification("notifications/tools/list_changed", move |params| {
        recorded.lock().unwrap().push(params.cloned());
    });
    let filter = SubscriptionFilter { prompts_list_changed: Some(true), ..tools_filter() };
    let subscription = client.listen(filter, None).await.unwrap();
    assert_eq!(subscription.notifications, tools_filter());
    let listen = requests_of(&server).into_iter().find(|(_, method, _)| method == "subscriptions/listen").unwrap();
    assert_eq!(
        listen.2,
        Some(json!({
            "notifications": { "toolsListChanged": true, "promptsListChanged": true },
            "_meta": stateless_meta()
        }))
    );

    let meta = json!({ "io.modelcontextprotocol/subscriptionId": listen.0 });
    let params = json!({ "_meta": meta });
    server.send(JsonRpcMessage::notification("notifications/tools/list_changed", Some(params.clone()))).await;
    wait_until(|| *changed.lock().unwrap() == [Some(params.clone())]).await;

    subscription.close();
    subscription.closed().await.unwrap();
    // Over stdio, a client ends a subscription with notifications/cancelled.
    wait_until(|| {
        server.messages().iter().any(|message| {
            matches!(message, JsonRpcMessage::Notification { method, params: Some(params) }
                if method == "notifications/cancelled" && params["requestId"] == listen.0)
        })
    })
    .await;
    client.close().await;
}

#[tokio::test]
async fn ends_when_the_server_ends_it_with_a_result_or_notifications_cancelled() {
    let (client, server) = listening(json!({ "toolsListChanged": true })).await;
    let first = client.listen(tools_filter(), None).await.unwrap();
    let id = serde_json::from_value(last_listen(&server)).unwrap();
    server.send(JsonRpcMessage::result(id, json!({ "resultType": "complete" }))).await;
    first.closed().await.unwrap();

    let second = client.listen(tools_filter(), None).await.unwrap();
    let id = last_listen(&server);
    let params = json!({ "requestId": id, "reason": "shutdown" });
    server.send(JsonRpcMessage::notification("notifications/cancelled", Some(params))).await;
    second.closed().await.unwrap();
    // The client does not cancel a subscription the server already ended.
    common::settle().await;
    let cancelled = server.messages().iter().any(|message| {
        matches!(message, JsonRpcMessage::Notification { method, params: Some(params) }
            if method == "notifications/cancelled" && params["requestId"] == id)
    });
    assert!(!cancelled);
    client.close().await;
}

#[tokio::test]
async fn fails_when_the_stream_ends_before_it_is_acknowledged_or_the_connection_closes() {
    let (client, server, _) = connect_stateless(StatelessOptions::default()).await;
    server.set_result("subscriptions/listen", json!({ "resultType": "complete" }));
    let error = client.listen(tools_filter(), None).await.err().unwrap();
    assert_eq!(error.to_string(), "MCP subscription ended before the server acknowledged it");

    let (open, open_server) = listening(json!({ "toolsListChanged": true })).await;
    let subscription = open.listen(tools_filter(), None).await.unwrap();
    open_server.transport.close().await;
    assert_eq!(subscription.closed().await.unwrap_err().to_string(), "MCP connection closed");
    client.close().await;
}

#[tokio::test]
async fn subscriptions_are_only_for_servers_on_the_stateless_revision() {
    let (client, _server) = connect().await;
    let error = client.listen(tools_filter(), None).await.err().unwrap();
    assert_eq!(error.to_string(), "subscriptions/listen needs a server on the stateless revision");
    client.close().await;
}
