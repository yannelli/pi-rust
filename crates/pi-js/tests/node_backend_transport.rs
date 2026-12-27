//! The Node backend's transport: raw output on the child's stdout, shutdown with grandchildren
//! holding stdout, a killed child, and the bootstrap directory.

use crate::common;
use crate::node_common;

use std::time::{Duration, Instant};

use common::*;
use node_common::*;
use pi_js::HostFunction;
use serde_json::json;

async fn within<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(15), future).await.expect("the call returned in time")
}

#[cfg(unix)]
#[tokio::test]
async fn startup_tracking_preserves_the_foreground_group() {
    use std::sync::{Arc, Mutex};

    fn group(pid: u32) -> String {
        let output = std::process::Command::new("ps").args(["-o", "pgid=", "-p", &pid.to_string()]).output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    let (_dir, root) = tempdir();
    let tracked = Arc::new(Mutex::new(Vec::new()));
    let mut opts = options(&root, &Arc::new(Capture::default()));
    let children = Arc::clone(&tracked);
    opts.track_node_start = Some(Arc::new(move |pid| {
        children.lock().unwrap().push(pid);
        Box::new(())
    }));
    let Some(runtime) = node_runtime_with(opts) else { return };
    let pid = within(runtime.eval("process.pid")).await.unwrap().into_json().as_u64().unwrap() as u32;
    let children = tracked.lock().unwrap();
    assert_eq!(children.len(), 2, "the probe and the handshake");
    assert_eq!(children[1], pid);
    assert_eq!(group(pid), group(std::process::id()));
}

#[tokio::test]
async fn raw_writes_to_stdout_do_not_break_calls() {
    let (_dir, root) = tempdir();
    let Some((runtime, capture)) = node_runtime(&root) else { return };
    let spawned = r#"process.getBuiltinModule("node:child_process")
  .spawnSync("sh", ["-c", "printf garbage; printf oops >&2"], { stdio: "inherit" }).status"#;
    assert_eq!(within(runtime.eval(spawned)).await.unwrap().into_json(), json!(0));
    let direct = r#"process.getBuiltinModule("node:fs").writeSync(1, "direct{\"t\":\"res\"}\n")"#;
    within(runtime.eval(direct)).await.unwrap();
    assert_eq!(within(runtime.eval("1 + 1")).await.unwrap().into_json(), json!(2));
    within(wait_for(|| capture.stdout().contains("garbage") && capture.stdout().contains("direct{"))).await;
    within(wait_for(|| capture.stderr().contains("oops"))).await;
}

#[tokio::test]
async fn large_host_replies_preserve_content_and_following_frames() {
    let (_dir, root) = tempdir();
    let Some((runtime, _capture)) = node_runtime(&root) else { return };
    let text = "😀é\n\"\\".repeat(500_000);
    let expected = text.clone();
    runtime.register_host_function("large", HostFunction::sync(move |_| Ok(json!(text).into())));
    runtime.register_host_function("later", HostFunction::asynchronous(|_| async { Ok(json!("after 😀").into()) }));
    let value = within(runtime.eval(
        r#"(async () => {
  const host = (await import("pi:host")).default;
  const text = host.call("large");
  return [text.length, text === "😀é\n\"\\".repeat(500000), await host.call("later")];
})()"#,
    ))
    .await
    .unwrap();
    assert_eq!(value.into_json(), json!([expected.encode_utf16().count(), true, "after 😀"]));
}

#[tokio::test]
async fn drop_does_not_wait_for_a_grandchild_holding_stdout() {
    let (_dir, root) = tempdir();
    let Some((runtime, _capture)) = node_runtime(&root) else { return };
    let spawn = r#"const child = process.getBuiltinModule("node:child_process")
  .spawn("sleep", ["30"], { stdio: "inherit", detached: true });
child.unref();
child.pid"#;
    let pid = within(runtime.eval(spawn)).await.unwrap().into_json();
    let started = Instant::now();
    drop(runtime);
    let elapsed = started.elapsed();
    let _ = std::process::Command::new("kill").arg(pid.to_string()).status();
    // Far below the grandchild's 30 s; Node can take over a second to exit on a loaded runner.
    assert!(elapsed < Duration::from_secs(5), "drop took {elapsed:?}");
}

fn kill_node(pid: &serde_json::Value) {
    let pid = pid.to_string();
    #[cfg(unix)]
    let status = std::process::Command::new("kill").args(["-9", &pid]).status().unwrap();
    #[cfg(windows)]
    let status = std::process::Command::new("taskkill").args(["/F", "/PID", &pid]).status().unwrap();
    assert!(status.success());
}

#[tokio::test]
async fn killing_node_fails_async_and_blocking_calls() {
    let (_dir, root) = tempdir();
    let Some((runtime, _capture)) = node_runtime(&root) else { return };
    let pid = within(runtime.eval("process.pid")).await.unwrap().into_json();
    let source = "export default { spin() { const end = Date.now() + 30000; while (Date.now() < end) {} } };";
    within(runtime.eval_module("busy.mjs", source)).await.unwrap();
    let busy = within(runtime.import_default("./busy.mjs")).await.unwrap();
    let pending = runtime.eval("new Promise(() => {})");
    let blocking = std::thread::spawn(move || busy.blocking_call_method("spin", vec![]));
    let killer = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        kill_node(&pid);
    };
    let (pending, ()) = within(async { tokio::join!(pending, killer) }).await;
    assert_eq!(pending.unwrap_err().code.as_deref(), Some("ERR_PI_NODE_EXITED"));
    let error = blocking.join().unwrap().unwrap_err();
    assert_eq!(error.code.as_deref(), Some("ERR_PI_NODE_EXITED"), "{error:?}");
    assert!(within(runtime.eval("1")).await.is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn bootstrap_directory_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, root) = tempdir();
    let capture = std::sync::Arc::new(Capture::default());
    let mut options = options(&root, &capture);
    let cache = root.join("agent/cache/pi-js-node");
    options.cache_dir = Some(cache.clone());
    options.tokio = Some(tokio::runtime::Handle::current());
    let Some(runtime) = node_runtime_with(options.clone()) else { return };
    assert_eq!(within(runtime.eval("1")).await.unwrap().into_json(), json!(1));
    drop(runtime);
    let mode = |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&cache), 0o700);
    let scripts = std::fs::read_dir(&cache).unwrap().map(|entry| entry.unwrap().path());
    let scripts: Vec<_> =
        scripts.filter(|path| path.file_name().unwrap().to_string_lossy().starts_with("node-")).collect();
    assert_eq!(scripts.len(), 1);
    assert_eq!(mode(&scripts[0]), 0o700);

    std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o777)).unwrap();
    options.backend = pi_js::JsBackend::Node { executable: node().unwrap() };
    let error = pi_js::JsRuntime::new(options).err().expect("a shared bootstrap directory is refused");
    assert_eq!(error.code.as_deref(), Some("ERR_PI_NODE_START"));
    assert!(error.message.contains("permissions"), "{error:?}");
}
