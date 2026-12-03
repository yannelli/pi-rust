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
