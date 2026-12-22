//! A small stdio MCP server for tests. By default it answers `initialize`, `tools/list`, `tools/call`,
//! and `ping`; `--stubborn` ignores stdin EOF and SIGTERM and starts a grandchild that does the same.
//! `--stateless` speaks only MCP 2026-07-28: it rejects `initialize` and answers `server/discover`;
//! `--stateless-exit` also exits after rejecting `initialize`, as rmcp servers do.
//! `--exiting-wrapper`, `--exiting-parent` and `--escaping-launcher` start a helper and exit before it.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

fn reply(id: &Value, result: Value) {
    write(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
}

fn write(message: &Value) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{message}");
    let _ = stdout.flush();
}

fn initialize_result(name: &str, tools: bool) -> Value {
    let capabilities = if tools { json!({ "tools": {} }) } else { json!({}) };
    json!({ "protocolVersion": "2025-06-18", "capabilities": capabilities, "serverInfo": { "name": name, "version": "1.0.0" } })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Classic,
    Stateless,
    StatelessExit,
}

fn serve(mode: Mode) {
    eprintln!("stdio fixture ready");
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let Some(id) = message.get("id").cloned() else { continue };
        let method = message.get("method").and_then(Value::as_str).unwrap_or_default();
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        match method {
            "initialize" if mode != Mode::Classic => {
                let error = json!({ "code": -32022, "message": "Unsupported protocol version", "data": { "supported": ["2026-07-28"] } });
                write(&json!({ "jsonrpc": "2.0", "id": id, "error": error }));
                if mode == Mode::StatelessExit {
                    std::process::exit(0);
                }
            }
            "server/discover" if mode != Mode::Classic => reply(
                &id,
                json!({
                    "supportedVersions": ["2026-07-28"],
                    "capabilities": { "tools": {} },
                    "_meta": { "io.modelcontextprotocol/serverInfo": { "name": "stateless-fixture", "version": "1.0.0" } }
                }),
            ),
            "initialize" => reply(&id, initialize_result("stdio-fixture", true)),
            "tools/list" => reply(
                &id,
                json!({ "tools": [
                    { "name": "echo", "inputSchema": { "type": "object" } },
                    { "name": "cwd", "inputSchema": { "type": "object" } },
                    { "name": "log", "inputSchema": { "type": "object" } }
                ] }),
            ),
            "tools/call" => {
                let arguments = &params["arguments"];
                let text = match params["name"].as_str().unwrap_or_default() {
                    "env" => std::env::var(arguments["name"].as_str().unwrap_or_default()).unwrap_or_default(),
                    "cwd" => std::env::current_dir().map(|dir| dir.display().to_string()).unwrap_or_default(),
                    "meta" => params["_meta"].to_string(),
                    "log" => {
                        let data = arguments.get("data").cloned().unwrap_or(json!("log line"));
                        write(
                            &json!({ "jsonrpc": "2.0", "method": "notifications/message", "params": { "level": "info", "data": data } }),
                        );
                        "logged".into()
                    }
                    _ => match &arguments["text"] {
                        Value::String(text) => text.clone(),
                        Value::Null => "undefined".into(),
                        other => other.to_string(),
                    },
                };
                reply(&id, json!({ "content": [{ "type": "text", "text": text }] }));
            }
            "ping" => reply(&id, json!({})),
            _ => write(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "not found" } })),
        }
    }
}

fn ignore_sigterm_forever() -> ! {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
    runtime.block_on(async {
        #[cfg(unix)]
        let _signal = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate());
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    })
}

fn stubborn() {
    #[cfg(unix)]
    let _sigterm = {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
        let signal =
            runtime.block_on(async { tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) });
        (runtime, signal)
    };
    let exe = std::env::current_exe().expect("current exe");
    let grandchild = std::process::Command::new(exe)
        .arg("--grandchild")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn grandchild");
    eprintln!("grandchild {}", grandchild.id());
    // The grandchild outlives this process on purpose.
    std::mem::forget(grandchild);
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        if message.get("method").and_then(Value::as_str) == Some("initialize") {
            reply(&message["id"], initialize_result("stubborn-fixture", false));
        }
    }
    ignore_sigterm_forever();
}

/// Start a process that only sleeps and report its pid on stderr. With `share_pipes` it holds this
/// process's stdout and stderr, with `escape` it leaves the process group.
fn start_helper(share_pipes: bool, escape: bool) {
    use std::process::Stdio;
    let stdio = || if share_pipes { Stdio::inherit() } else { Stdio::null() };
    let mut command = std::process::Command::new(std::env::current_exe().expect("current exe"));
    command.arg("--helper").stdin(Stdio::null()).stdout(stdio()).stderr(stdio());
    #[cfg(unix)]
    if escape {
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
    }
    #[cfg(not(unix))]
    let _ = escape;
    let helper = command.spawn().expect("spawn helper");
    eprintln!("helper {}", helper.id());
    std::mem::forget(helper);
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--stubborn") => stubborn(),
        Some("--grandchild") => ignore_sigterm_forever(),
        Some("--helper") => std::thread::sleep(std::time::Duration::from_secs(60)),
        Some("--exiting-wrapper") => start_helper(false, false),
        Some("--exiting-parent") => start_helper(true, false),
        Some("--escaping-launcher") => {
            start_helper(true, true);
            for _ in std::io::stdin().lock().lines() {}
        }
        Some("--stateless") => serve(Mode::Stateless),
        Some("--stateless-exit") => serve(Mode::StatelessExit),
        _ => serve(Mode::Classic),
    }
}
