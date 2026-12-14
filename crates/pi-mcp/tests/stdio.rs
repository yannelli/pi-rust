//! Stdio transport tests against the fake server binary, ported from `packages/mcp/test/stdio.test.ts`.

use crate::common;

use std::sync::{Arc, Mutex};
#[cfg(unix)]
use std::time::{Duration, Instant};

use pi_mcp::runtime::{ConnectionOptions, InMemoryAuthStorageBackend, McpOAuthCredentialStore, McpServerConnection};
use pi_mcp::{
    ClientState, McpClient, McpClientOptions, McpProtocolMode, McpServerConfig, McpServerEntry, RequestOptions,
    StdioTransport, StdioTransportOptions,
};
use serde_json::json;

const SERVER: &str = env!("CARGO_BIN_EXE_mcp_fake_server");

#[tokio::test]
async fn connects_to_a_newline_delimited_server_and_captures_stderr() {
    let chunks = Arc::new(Mutex::new(String::new()));
    let sink = chunks.clone();
    let mut options = StdioTransportOptions::new(SERVER, Vec::new());
    options.on_stderr = Some(Arc::new(move |chunk: &str| sink.lock().unwrap().push_str(chunk)));
    let transport = Arc::new(StdioTransport::new(options));
    let client = McpClient::new(McpClientOptions::new("stdio-test", "1.0.0"));
    client.connect(transport.clone()).await.unwrap();
    let tools = client.list_tools(RequestOptions::default()).await.unwrap();
    assert_eq!(tools[0].name, "echo");
    let result = client.call_tool("echo", Some(json!({ "text": "hello" })), RequestOptions::default()).await.unwrap();
    assert_eq!(serde_json::to_value(result).unwrap(), json!({ "content": [{ "type": "text", "text": "hello" }] }));
    assert!(transport.pid().is_some());
    common::wait_until(|| transport.stderr_text().contains("stdio fixture ready")).await;
    assert!(chunks.lock().unwrap().contains("stdio fixture ready"));
    client.close().await;
    assert_eq!(client.connection_state(), ClientState::Closed);
}

#[tokio::test]
async fn servers_see_the_child_process_environment_overlay() {
    pi_ai::env::set_child_process_env("PI_MCP_STDIO_OVERLAY_TEST", "from-overlay");
    let transport = Arc::new(StdioTransport::new(StdioTransportOptions::new(SERVER, Vec::new())));
    let client = McpClient::new(McpClientOptions::new("stdio-test", "1.0.0"));
    client.connect(transport).await.unwrap();
    let arguments = json!({ "name": "PI_MCP_STDIO_OVERLAY_TEST" });
    let result = client.call_tool("env", Some(arguments), RequestOptions::default()).await.unwrap();
    let text = serde_json::to_value(result).unwrap()["content"][0]["text"].clone();
    assert_eq!(text, json!("from-overlay"));
    client.close().await;
}

#[tokio::test]
async fn reports_a_missing_command_like_node() {
    let transport = Arc::new(StdioTransport::new(StdioTransportOptions::new("pi-test-missing-mcp-server", Vec::new())));
    let client = McpClient::new(McpClientOptions::new("stdio-test", "1.0.0"));
    let error = client.connect(transport).await.unwrap_err();
    assert_eq!(error.to_string(), "spawn pi-test-missing-mcp-server ENOENT");
}

#[tokio::test]
async fn falls_back_to_server_discover_when_a_stdio_server_rejects_initialize() {
    let transport = Arc::new(StdioTransport::new(StdioTransportOptions::new(SERVER, vec!["--stateless".into()])));
    let client = McpClient::new(McpClientOptions::new("stdio-test", "1.0.0"));
    client.connect(transport).await.unwrap();
    assert_eq!(client.protocol_version().as_deref(), Some("2026-07-28"));
    assert_eq!(client.server_info().unwrap().name, "stateless-fixture");
    let result = client.call_tool("meta", Some(json!({})), RequestOptions::default()).await.unwrap();
    let text = serde_json::to_value(result).unwrap()["content"][0]["text"].as_str().unwrap().to_string();
    let meta: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(meta["io.modelcontextprotocol/protocolVersion"], "2026-07-28");
    assert_eq!(meta["io.modelcontextprotocol/clientInfo"], json!({ "name": "stdio-test", "version": "1.0.0" }));
    client.close().await;
}

#[tokio::test]
async fn starts_a_stdio_server_again_with_mcp_2026_07_28_when_it_exits_after_rejecting_initialize() {
    let config = McpServerConfig::stdio(SERVER, vec!["--stateless-exit".into()]);
    let credentials = McpOAuthCredentialStore::with_backend(Arc::new(InMemoryAuthStorageBackend::default()), None);
    let options =
        ConnectionOptions::new(McpServerEntry::new("fake", config, "test"), std::env::temp_dir(), credentials);
    let connection = McpServerConnection::new(options);
    let client = connection.get_client().await.unwrap();
    assert_eq!(client.protocol_version().as_deref(), Some("2026-07-28"));
    assert_eq!(connection.tools()[0].name, "echo");
    let result = connection.call_tool("echo", json!({ "text": "again" }), RequestOptions::default()).await.unwrap();
    assert_eq!(serde_json::to_value(result).unwrap(), json!({ "content": [{ "type": "text", "text": "again" }] }));
    connection.close().await;

    // Without a restart, the rejection is the error.
    let mut config = McpServerConfig::stdio(SERVER, vec!["--stateless-exit".into()]);
    config.protocol = Some(McpProtocolMode::Auto);
    let credentials = McpOAuthCredentialStore::with_backend(Arc::new(InMemoryAuthStorageBackend::default()), None);
    let options =
        ConnectionOptions::new(McpServerEntry::new("fake", config, "test"), std::env::temp_dir(), credentials);
    let connection = McpServerConnection::new(options);
    let error = connection.get_client().await.unwrap_err().to_string();
    assert!(error.starts_with("MCP server \"fake\" failed to connect: Unsupported protocol version"), "{error}");
    connection.close().await;
}

#[cfg(unix)]
#[tokio::test]
async fn kills_a_server_that_ignores_shutdown_including_its_children() {
    let mut options = StdioTransportOptions::new(SERVER, vec!["--stubborn".into()]);
    options.close_timeout = Duration::from_millis(100);
    let transport = Arc::new(StdioTransport::new(options));
    let client = McpClient::new(McpClientOptions::new("stdio-test", "1.0.0"));
    client.connect(transport.clone()).await.unwrap();
    common::wait_until(|| transport.stderr_text().contains("grandchild ")).await;
    let grandchild: i32 = transport
        .stderr_text()
        .split("grandchild ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();

    let started = Instant::now();
    client.close().await;
    assert!(started.elapsed() < Duration::from_secs(5));
    // Decide once per poll: a killed process passes through zombie (Z) and dead (X) before /proc drops it.
    let mut alive = true;
    for _ in 0..100 {
        alive = is_running(grandchild);
        if !alive {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    if cfg!(target_os = "linux") {
        assert!(!alive, "grandchild {grandchild} survived");
    }
}

#[cfg(unix)]
fn is_running(pid: i32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .map(|stat| !matches!(stat.rsplit(')').next().unwrap_or_default().trim_start().chars().next(), Some('Z' | 'X')))
        .unwrap_or(false)
}
