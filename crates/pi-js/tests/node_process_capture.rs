//! `process.setUncaughtExceptionCaptureCallback`, `'uncaughtException'` listeners, unhandled rejections and the
//! domain module route errors as in Node 22. Each case is a script body and the JSON Node 22 returned for it.

use crate::common;

use common::*;
use serde_json::Value;

/// Runs `body` in a fresh runtime, since the capture callback and the domain module are process-wide.
async fn check(name: &str, body: &str, golden: &str) {
    let (_dir, root) = tempdir();
    let (runtime, capture) = runtime(&root);
    let actual = run_cjs_within(&runtime, &root, body, 20).await;
    let expected: Value = serde_json::from_str(golden).unwrap();
    assert_eq!(actual, expected, "{name} differs from Node 22");
    assert!(capture.uncaught.lock().unwrap().is_empty(), "{name}: {:?}", capture.uncaught.lock().unwrap());
}

const BASIC: &str = r#"
const out = [];
const log = (...args) => out.push(args.map(String).join(" "));
let finish;
const done = new Promise((resolve) => { finish = resolve; });
log(process.hasUncaughtExceptionCaptureCallback());
process.on("uncaughtExceptionMonitor", (error, origin) => log("monitor", error?.message ?? error, origin));
process.on("uncaughtException", (error, origin) => {
  log("listener", error.message, origin);
  if (error.message === "after") finish();
});
process.setUncaughtExceptionCaptureCallback(function (error) {
  log("capture", error?.message ?? error, this === undefined, arguments.length);
});
log(process.hasUncaughtExceptionCaptureCallback());
for (const value of [() => {}, 5, undefined]) {
  try { process.setUncaughtExceptionCaptureCallback(value); } catch (error) { log(error.name, error.code, error.message); }
}
setTimeout(() => { throw new Error("boom"); });
setTimeout(() => { Promise.reject(new Error("rejected")); });
setTimeout(() => { throw "text"; });
setTimeout(() => {
  process.setUncaughtExceptionCaptureCallback(null);
  log(process.hasUncaughtExceptionCaptureCallback());
  throw new Error("after");
});
await done;
return out;
"#;

const BASIC_NODE: &str = r##"[
 "false",
 "true",
 "Error ERR_UNCAUGHT_EXCEPTION_CAPTURE_ALREADY_SET `process.setupUncaughtExceptionCapture()` was called while a capture callback was already active",
 "TypeError ERR_INVALID_ARG_TYPE The \"fn\" argument must be of type function or null. Received type number (5)",
 "TypeError ERR_INVALID_ARG_TYPE The \"fn\" argument must be of type function or null. Received undefined",
 "monitor boom uncaughtException",
 "capture boom false 1",
 "monitor rejected unhandledRejection",
 "capture rejected false 1",
 "monitor text uncaughtException",
 "capture text false 1",
 "false",
 "monitor after uncaughtException",
 "listener after uncaughtException"
]"##;

/// The capture callback validates its argument, sees thrown values and rejections after the monitor, and
/// hands back to listeners once cleared.
#[tokio::test]
async fn capture_callback_takes_errors_before_listeners_like_node() {
    check("basic", BASIC, BASIC_NODE).await;
}

const REJECTIONS: &str = r#"
const out = [];
let finish;
const done = new Promise((resolve) => { finish = resolve; });
class MyError extends Error {}
const captured = {};
Error.captureStackTrace(captured);
const values = ["str", 5, null, undefined, { a: 1 }, [1, 2], Symbol("s"), 10n, () => 1, new Map(), Object.create(null),
  { message: "m" }, true, new MyError("mine"), captured, Object.create(Error.prototype)];
process.on("uncaughtException", (error, origin) => {
  out.push([error?.constructor?.name, error?.name, error?.code, typeof error?.message === "string"
    ? error.message.replace(/^.*reason "/, "") : String(error?.message), origin, error === captured]);
  if (out.length === values.length) finish();
});
for (const value of values) Promise.reject(value);
await done;
const unhandled = [];
process.removeAllListeners("uncaughtException");
process.on("unhandledRejection", (reason, promise) => unhandled.push([String(reason), promise instanceof Promise]));
process.on("uncaughtException", (error) => unhandled.push(["uncaught", error.message]));
Promise.reject(new Error("handled by unhandledRejection"));
await new Promise((resolve) => setTimeout(resolve));
return { out, unhandled };
"#;

const REJECTIONS_NODE: &str = r##"{
 "out": [
  [
   "UnhandledPromiseRejection",
   "UnhandledPromiseRejection",
   "ERR_UNHANDLED_REJECTION",
   "str\".",
   "unhandledRejection",
   false
  ],
  [
   "UnhandledPromiseRejection",
   "UnhandledPromiseRejection",
   "ERR_UNHANDLED_REJECTION",
   "5\".",
   "unhandledRejection",
   false
  ],
  [
   "UnhandledPromiseRejection",
   "UnhandledPromiseRejection",
   "ERR_UNHANDLED_REJECTION",
   "null\".",
   "unhandledRejection",
   false
  ],
  [
   "UnhandledPromiseRejection",
   "UnhandledPromiseRejection",
   "ERR_UNHANDLED_REJECTION",
   "undefined\".",
   "unhandledRejection",
   false
  ],
  [
   "UnhandledPromiseRejection",
   "UnhandledPromiseRejection",
   "ERR_UNHANDLED_REJECTION",
   "#<Object>\".",
   "unhandledRejection",
   false
  ],
  [
   "UnhandledPromiseRejection",
   "UnhandledPromiseRejection",
   "ERR_UNHANDLED_REJECTION",
   "[object Array]\".",
   "unhandledRejection",
   false
  ],
  [
   "UnhandledPromiseRejection",
   "UnhandledPromiseRejection",
   "ERR_UNHANDLED_REJECTION",
   "Symbol(s)\".",
   "unhandledRejection",
   false
  ],
  [
   "UnhandledPromiseRejection",
   "UnhandledPromiseRejection",
   "ERR_UNHANDLED_REJECTION",
   "10\".",
   "unhandledRejection",
   false
  ],
  [
   "UnhandledPromiseRejection",
   "UnhandledPromiseRejection",
   "ERR_UNHANDLED_REJECTION",
   "() => 1\".",
   "unhandledRejection",
   false
  ],
  [
   "UnhandledPromiseRejection",
   "UnhandledPromiseRejection",
   "ERR_UNHANDLED_REJECTION",
   "#<Map>\".",
   "unhandledRejection",
   false
  ],
  [
   "UnhandledPromiseRejection",
   "UnhandledPromiseRejection",
   "ERR_UNHANDLED_REJECTION",
   "[object Object]\".",
   "unhandledRejection",
   false
  ],
  [
   "UnhandledPromiseRejection",
   "UnhandledPromiseRejection",
   "ERR_UNHANDLED_REJECTION",
   "#<Object>\".",
   "unhandledRejection",
   false
  ],
  [
   "UnhandledPromiseRejection",
   "UnhandledPromiseRejection",
   "ERR_UNHANDLED_REJECTION",
   "true\".",
   "unhandledRejection",
   false
  ],
  [
   "MyError",
   "Error",
   null,
   "mine",
   "unhandledRejection",
   false
  ],
  [
   "Object",
   null,
   null,
   "undefined",
   "unhandledRejection",
   true
  ],
  [
   "UnhandledPromiseRejection",
   "UnhandledPromiseRejection",
   "ERR_UNHANDLED_REJECTION",
   "Error\".",
   "unhandledRejection",
   false
  ]
 ],
 "unhandled": [
  [
   "Error: handled by unhandledRejection",
   true
  ]
 ]
}"##;

/// Non-error rejection reasons arrive wrapped in `UnhandledPromiseRejection`; error-like ones arrive as they are.
#[tokio::test]
async fn unhandled_rejections_reach_uncaught_exception_like_node() {
    check("rejections", REJECTIONS, REJECTIONS_NODE).await;
}

const DOMAIN_FIRST: &str = r#"
const out = [];
const log = (...args) => out.push(args.map(String).join(" "));
let finish;
const done = new Promise((resolve) => { finish = resolve; });
const domain = require("domain");
log(process.hasUncaughtExceptionCaptureCallback());
try {
  process.setUncaughtExceptionCaptureCallback(() => {});
} catch (error) {
  log(error.name, error.code, error.message, error.stack.includes("require(`domain`) at this point"),
    error.stack.includes(`\n${"-".repeat(40)}\n`));
}
try { process.setUncaughtExceptionCaptureCallback(null); log("null accepted"); } catch (error) { log("null", error.code); }
const d = domain.create();
log("created", process.hasUncaughtExceptionCaptureCallback());
d.on("error", (error) => { log("domain error", error.message); finish(); });
log("listener", process.hasUncaughtExceptionCaptureCallback());
d.enter();
log("entered", process.hasUncaughtExceptionCaptureCallback());
d.exit();
log("exited", process.hasUncaughtExceptionCaptureCallback());
process.on("uncaughtException", (error) => log("process listener", error.message));
d.run(() => {
  log("in run", process.hasUncaughtExceptionCaptureCallback());
  setTimeout(() => {
    log("in timer", process.hasUncaughtExceptionCaptureCallback());
    throw new Error("thrown in domain");
  });
});
await done;
const bare = domain.create();
let second;
const secondDone = new Promise((resolve) => { second = resolve; });
process.removeAllListeners("uncaughtException");
process.on("uncaughtException", (error) => {
  log("bare domain", error.message, process.domain === null, domain.active === null);
  second();
});
bare.run(() => setTimeout(() => { throw new Error("no domain listener"); }));
await secondDone;
return out;
"#;

const DOMAIN_FIRST_NODE: &str = r##"[
 "false",
 "Error ERR_DOMAIN_CANNOT_SET_UNCAUGHT_EXCEPTION_CAPTURE The `domain` module is in use, which is mutually exclusive with calling process.setUncaughtExceptionCaptureCallback() true true",
 "null ERR_DOMAIN_CANNOT_SET_UNCAUGHT_EXCEPTION_CAPTURE",
 "created false",
 "listener false",
 "entered true",
 "exited false",
 "in run true",
 "in timer true",
 "domain error thrown in domain",
 "bare domain no domain listener true true"
]"##;

/// Loading `domain` reserves the capture callback; a domain error handler takes errors thrown inside it.
#[tokio::test]
async fn domain_module_blocks_the_capture_callback_like_node() {
    check("domain_first", DOMAIN_FIRST, DOMAIN_FIRST_NODE).await;
}

const CAPTURE_FIRST: &str = r#"
const out = [];
process.setUncaughtExceptionCaptureCallback(() => {});
try { require("domain"); } catch (error) { out.push([error.name, error.code, error.message]); }
process.setUncaughtExceptionCaptureCallback(null);
try { require("domain"); out.push("loaded after clearing"); } catch (error) { out.push(["second", error.code]); }
try { process.setUncaughtExceptionCaptureCallback(() => {}); } catch (error) { out.push([error.code]); }
return out;
"#;

const CAPTURE_FIRST_NODE: &str = r##"[
 [
  "Error",
  "ERR_DOMAIN_CALLBACK_NOT_AVAILABLE",
  "A callback was registered through process.setUncaughtExceptionCaptureCallback(), which is mutually exclusive with using the `domain` module"
 ],
 "loaded after clearing",
 [
  "ERR_DOMAIN_CANNOT_SET_UNCAUGHT_EXCEPTION_CAPTURE"
 ]
]"##;

/// A capture callback set before `require("domain")` makes the require fail until it is cleared.
#[tokio::test]
async fn capture_callback_blocks_the_domain_module_like_node() {
    check("capture_first", CAPTURE_FIRST, CAPTURE_FIRST_NODE).await;
}
