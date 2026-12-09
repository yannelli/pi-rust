//! `process.kill(pid, 0)` and `child.kill(0)` check that a process is alive without signalling it.

use crate::common;

use common::*;

const SCRIPT: &str = r#"
const cp = require("node:child_process");
const [command, args] = process.platform === "win32" ? ["ping", ["-n", "30", "127.0.0.1"]] : ["sleep", ["30"]];
const child = cp.spawn(command, args, { stdio: "ignore" });
await new Promise((resolve) => child.on("spawn", resolve));
const self = process.kill(process.pid, 0);
const probe = process.kill(child.pid, 0);
const childProbe = child.kill(0);
await new Promise((resolve) => setTimeout(resolve, 200));
const alive = child.exitCode === null && child.signalCode === null;
const closed = new Promise((resolve) => child.on("close", resolve));
const terminated = process.kill(child.pid, "SIGTERM");
await closed;
let after;
try { process.kill(child.pid, 0); after = "alive"; } catch (error) { after = [error.code, error.syscall]; }
return { self, probe, childProbe, alive, terminated, after };
"#;

#[tokio::test]
async fn signal_zero_checks_that_a_process_is_alive_without_ending_it() {
    let (_dir, root) = tempdir();
    let (runtime, capture) = runtime(&root);
    let actual = run_cjs_within(&runtime, &root, SCRIPT, 20).await;
    assert_eq!(
        actual,
        serde_json::json!({
            "self": true,
            "probe": true,
            "childProbe": true,
            "alive": true,
            "terminated": true,
            "after": ["ESRCH", "kill"]
        })
    );
    assert!(capture.uncaught.lock().unwrap().is_empty());
}

/// A live process of another user fails with EPERM, as Node reports, not ESRCH.
#[cfg(unix)]
#[tokio::test]
async fn kill_reports_eperm_and_einval_like_node() {
    const PROBE: &str = r#"
const fs = require("node:fs");
const code = (run) => { try { run(); return "ok"; } catch (error) { return [error.code, error.syscall]; } };
let owner = 0;
try { owner = fs.statSync("/proc/1").uid; } catch {}
const foreign = process.getuid() === 0 || owner === process.getuid() ? "skipped" : code(() => process.kill(1, 0));
return { foreign, invalid: code(() => process.kill(process.pid, 999)) };
"#;
    let (_dir, root) = tempdir();
    let (runtime, capture) = runtime(&root);
    let actual = run_cjs_within(&runtime, &root, PROBE, 20).await;
    assert_eq!(actual["invalid"], serde_json::json!(["EINVAL", "kill"]));
    if actual["foreign"] != "skipped" {
        assert_eq!(actual["foreign"], serde_json::json!(["EPERM", "kill"]));
    }
    assert!(capture.uncaught.lock().unwrap().is_empty());
}
