//! Stdio transport tests against the fake server binary, ported from `packages/mcp/test/stdio.test.ts`.

use crate::common;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pi_mcp::runtime::{ConnectionOptions, InMemoryAuthStorageBackend, McpOAuthCredentialStore, McpServerConnection};
use pi_mcp::{
    ClientState, McpClient, McpClientOptions, McpProtocolMode, McpServerConfig, McpServerEntry, McpTransport,
    RequestOptions, StdioTransport, StdioTransportOptions, TransportEvent, TransportSink,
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
    let grandchild = reported_pid(&transport, "grandchild ").await;

    let started = Instant::now();
    client.close().await;
    assert!(started.elapsed() < Duration::from_secs(5));
    common::wait_until(|| !is_running(grandchild)).await;
}

/// Start the fake server with `mode` and return the pid of the helper it started.
async fn start_with_helper(
    mode: &str,
) -> (Arc<StdioTransport>, tokio::sync::mpsc::UnboundedReceiver<TransportEvent>, u32) {
    let mut options = StdioTransportOptions::new(SERVER, vec![mode.into()]);
    options.close_timeout = Duration::from_millis(100);
    let transport = Arc::new(StdioTransport::new(options));
    let (sink, events) = TransportSink::channel();
    transport.start(sink).await.unwrap();
    let helper = reported_pid(&transport, "helper ").await;
    (transport, events, helper)
}

async fn reported_pid(transport: &StdioTransport, label: &str) -> u32 {
    let pid = || {
        let text = transport.stderr_text();
        let (_, rest) = text.split_once(label)?;
        let (pid, _) = rest.split_once('\n')?;
        pid.trim().parse().ok()
    };
    common::wait_until(|| pid().is_some()).await;
    pid().unwrap()
}

#[cfg(unix)]
#[tokio::test]
async fn kills_the_children_of_a_server_that_exited_on_its_own_before_any_close() {
    let (_transport, mut events, helper) = start_with_helper("--exiting-wrapper").await;
    assert!(matches!(events.recv().await, Some(TransportEvent::Closed)));
    common::wait_until(|| !is_running(helper)).await;
}

#[cfg(unix)]
#[tokio::test]
async fn close_kills_children_still_holding_the_pipes_after_the_server_exited() {
    let (transport, mut events, helper) = start_with_helper("--exiting-parent").await;
    let server = transport.pid().unwrap();
    common::wait_until(|| !is_running(server)).await;
    assert!(is_running(helper));
    transport.close().await;
    common::wait_until(|| !is_running(helper)).await;
    assert!(matches!(events.try_recv(), Ok(TransportEvent::Closed)));
    assert!(events.try_recv().is_err());
}

#[tokio::test]
async fn close_ends_at_its_deadline_when_an_unreachable_helper_keeps_the_pipes_open() {
    let (transport, mut events, helper) = start_with_helper("--escaping-launcher").await;
    let started = Instant::now();
    tokio::time::timeout(Duration::from_secs(5), transport.close()).await.unwrap();
    assert!(started.elapsed() >= Duration::from_millis(200));
    assert!(matches!(events.try_recv(), Ok(TransportEvent::Closed)));
    #[cfg(unix)]
    {
        use rustix::process::{Pid, Signal, kill_process};
        assert!(is_running(helper));
        kill_process(Pid::from_raw(helper as i32).unwrap(), Signal::KILL).unwrap();
    }
    #[cfg(windows)]
    std::process::Command::new("taskkill").args(["/F", "/PID", &helper.to_string()]).output().unwrap();
}

/// A killed process passes through zombie (Z) and dead (X) before /proc drops it.
#[cfg(target_os = "linux")]
fn is_running(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .map(|stat| !matches!(stat.rsplit(')').next().unwrap_or_default().trim_start().chars().next(), Some('Z' | 'X')))
        .unwrap_or(false)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn is_running(pid: u32) -> bool {
    use rustix::process::{Pid, test_kill_process};
    test_kill_process(Pid::from_raw(pid as i32).unwrap()).is_ok()
}
