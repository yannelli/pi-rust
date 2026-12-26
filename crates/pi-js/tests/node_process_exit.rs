//! `process.exit` ends JavaScript for good, also when the embedder's `on_exit` callback returns instead
//! of ending the host process. Each case is a script with the stdout and exit code Node 22 produced for it.

use crate::common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use pi_js::JsRuntime;

struct Case {
    name: &'static str,
    script: &'static str,
    stdout: &'static str,
    code: i32,
}

const CASES: &[Case] = &[
    Case {
        name: "exit_in_stack_getter",
        script: r#"process.on("unhandledRejection",()=>{throw {get stack(){process.exit(7)}}});Promise.reject(1);"#,
        stdout: "",
        code: 7,
    },
    Case {
        name: "exit_in_rejection",
        script: r#"process.on("unhandledRejection", () => process.exit(5)); Promise.reject(1)"#,
        stdout: "",
        code: 5,
    },
    Case {
        name: "exit_in_uncaught",
        script: r#"process.on("uncaughtException", () => process.exit(6)); setImmediate(() => {throw Error("failed")});"#,
        stdout: "",
        code: 6,
    },
    Case {
        name: "exit_stack_hook",
        script: r#"Error.prepareStackTrace = () => { Error.prepareStackTrace = undefined; console.log("ran"); process.exit(9); }; process.exit(3);"#,
        stdout: "",
        code: 3,
    },
    Case {
        name: "try_finally",
        script: r#"process.on('exit', (c) => console.log('exit', c));
try { process.exit(5); } catch (e) { console.log('caught'); } finally { console.log('finally'); }
console.log('after');"#,
        stdout: "exit 5\n",
        code: 5,
    },
    Case {
        name: "queued_work",
        script: r#"process.on('exit', (c) => console.log('exit', c));
process.nextTick(() => console.log('tick'));
Promise.resolve().then(() => console.log('microtask'));
setTimeout(() => console.log('timer'), 0);
setImmediate(() => console.log('immediate'));
process.exit(4);"#,
        stdout: "exit 4\n",
        code: 4,
    },
    Case {
        name: "async_function",
        script: r#"process.on('exit', (c) => console.log('exit', c));
(async () => { try { await null; process.exit(7); } catch { console.log('caught'); } finally { console.log('finally'); } })().then(() => console.log('resolved'), () => console.log('rejected'));"#,
        stdout: "exit 7\n",
        code: 7,
    },
    Case {
        name: "promise_executor",
        script: r#"process.on('exit', (c) => console.log('exit', c));
new Promise(() => { new Promise(() => process.exit(3)); console.log('inner after'); }).catch(() => console.log('caught'));
console.log('after');"#,
        stdout: "exit 3\n",
        code: 3,
    },
    Case {
        name: "vm_promise_executor",
        script: r#"process.on('exit', c => console.log('exit', c));
try {
  require('vm').runInNewContext('new Promise(() => process.exit(12)); console.log("inner");', { process, console });
} catch { console.log('caught'); }
console.log('outer');"#,
        stdout: "exit 12\n",
        code: 12,
    },
    Case {
        name: "spin_after_swallow",
        script: r#"process.on('exit', (c) => console.log('exit', c));
try { new Promise(() => process.exit(6)); } catch {}
for (;;) {}"#,
        stdout: "exit 6\n",
        code: 6,
    },
    Case {
        name: "exit_in_exit_listener",
        script: r#"process.on('exit', (c) => { console.log('exit', c); process.exit(9); console.log('after inner'); });
process.exit(1);"#,
        stdout: "exit 1\n",
        code: 9,
    },
    Case {
        name: "really_exit",
        script: r#"process.on('exit', (c) => console.log('exit', c));
try { process.reallyExit(8); } catch { console.log('caught'); }
console.log('after');"#,
        stdout: "",
        code: 8,
    },
    Case {
        name: "exit_code_rules",
        script: r#"process.on('exit', (c) => console.log('exit', c, process.exitCode));
const d = Object.getOwnPropertyDescriptor(process, 'exitCode');
console.log(typeof d.get, typeof d.set, d.enumerable, d.configurable);
for (const v of ['abc', 1.5, {}, 2n]) { try { process.exitCode = v; } catch (e) { console.log(e.code, e.message); } }
try { process.exit('x'); } catch (e) { console.log(e.code, e.message); }
process.exitCode = '12'; console.log(typeof process.exitCode, process.exitCode);
process.exitCode = 3;
process.exit(undefined);"#,
        stdout: "function function true false\nERR_INVALID_ARG_TYPE The \"code\" argument must be of type number. Received type string ('abc')\nERR_OUT_OF_RANGE The value of \"code\" is out of range. It must be an integer. Received 1.5\nERR_INVALID_ARG_TYPE The \"code\" argument must be of type number. Received an instance of Object\nERR_INVALID_ARG_TYPE The \"code\" argument must be of type number. Received type bigint (2n)\nERR_INVALID_ARG_TYPE The \"code\" argument must be of type number. Received type string ('x')\nnumber 12\nexit 0 undefined\n",
        code: 0,
    },
    Case {
        name: "exit_string",
        script: r#"process.on('exit', (c) => console.log('exit', c, typeof c));
process.exit('2');"#,
        stdout: "exit 2 number\n",
        code: 2,
    },
    Case {
        name: "exit_null_keeps_code",
        script: r#"process.on('exit', (c) => console.log('exit', c));
process.exitCode = 4;
process.exit(null);"#,
        stdout: "exit 0\n",
        code: 0,
    },
];

/// Runs `case` as a CommonJS main module with an `on_exit` callback that returns, then waits for the
/// event loop, so anything that still runs after `process.exit` shows up in stdout or the exit codes.
async fn run(case: &Case) -> (String, Vec<i32>) {
    let (_dir, root) = tempdir();
    let capture = Arc::new(Capture::default());
    let exits: Arc<Mutex<Vec<i32>>> = Arc::default();
    let mut options = options(&root, &capture);
    let sink = exits.clone();
    options.on_exit = Some(Arc::new(move |code| sink.lock().unwrap().push(code)));
    let runtime = JsRuntime::new(options).unwrap();
    write(&root, "main.cjs", case.script);
    let finished = tokio::time::timeout(Duration::from_secs(20), async {
        let _ = runtime.import(root.join("main.cjs").display().to_string()).await;
        let _ = runtime.idle().await;
    })
    .await;
    assert!(finished.is_ok(), "{}: still running after process.exit", case.name);
    let exits = exits.lock().unwrap().clone();
    let uncaught = capture.uncaught.lock().unwrap();
    assert!(uncaught.is_empty(), "{} leaked an exception: {uncaught:?}", case.name);
    assert_eq!(capture.stderr(), "", "{} leaked stderr", case.name);
    (capture.stdout(), exits)
}

#[tokio::test]
async fn nothing_runs_after_process_exit_when_on_exit_returns() {
    let mut differences: Vec<String> = Vec::new();
    for case in CASES {
        let (stdout, exits) = run(case).await;
        if stdout != case.stdout || exits != [case.code] {
            differences.push(format!(
                "{}: stdout {stdout:?}, exits {exits:?}; Node stdout {:?}, code {}",
                case.name, case.stdout, case.code
            ));
        }
    }
    assert!(differences.is_empty(), "differs from Node 22:\n{}", differences.join("\n"));
}
