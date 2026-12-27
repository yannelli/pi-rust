//! A worker's output streams, event loop utilization, and growable shared memory.

use crate::common;

use common::*;
use serde_json::json;

/// Worker output reaches the parent through worker.stdout and worker.stderr.
#[tokio::test]
async fn worker_output_flows_through_the_parent_streams() {
    let (_dir, root) = tempdir();
    let (runtime, capture) = runtime(&root);
    // Expected output from Node 22.22.2.
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { Worker } = require("worker_threads");
const { Readable } = require("stream");
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("default streams");
console.log("main start");
const worker = new Worker(`
console.log("worker log 1");
process.stdout.write("worker write\\n");
console.error("worker error 1");
console.log("worker log 2");
`, { eval: true });
const streams = [worker.stdout instanceof Readable, worker.stderr instanceof Readable, worker.stdin];
const code = await new Promise((resolve) => worker.on("exit", resolve));
console.log("main exit", code);
stage("piped output");
const piped = new Worker(`console.log("to stream"); console.error("err stream");`, { eval: true, stdout: true, stderr: true });
const chunks = [];
await Promise.all([piped.stdout, piped.stderr].map((stream, index) => new Promise((resolve) => {
  stream.on("data", (chunk) => chunks.push(`${index}:${chunk}`)).on("end", resolve);
})));
// process.stdin is made when first read; what the parent wrote before then still arrives.
stage("piped input");
const reader = new Worker(`
const { parentPort } = require("worker_threads");
const descriptor = Object.getOwnPropertyDescriptor(process, "stdin");
const shape = [typeof descriptor.get, typeof descriptor.set, descriptor.enumerable, descriptor.configurable];
parentPort.once("message", () => {
  let text = "";
  process.stdin.setEncoding("utf8").on("data", (chunk) => (text += chunk)).on("end", () => {
    parentPort.postMessage({ shape, text, same: process.stdin === process.stdin });
  });
});
`, { eval: true, stdin: true });
reader.stdin.write("a");
reader.stdin.end("b");
await new Promise((resolve) => reader.stdin.on("finish", resolve));
reader.postMessage("read");
const fromReader = await new Promise((resolve) => reader.once("message", resolve));
stage("closed input");
const closed = new Worker(`process.stdin.on("end", () => require("worker_threads").parentPort.postMessage("ended")).resume();`, { eval: true });
const ended = await new Promise((resolve) => closed.once("message", resolve));
// The streams are accessors on the prototype, as in Node.
const accessors = ["stdin", "stdout", "stderr"].map((name) => typeof Object.getOwnPropertyDescriptor(Worker.prototype, name)?.get);
return { streams, chunks: chunks.sort(), fromReader, ended, accessors };
"#,
        30,
    )
    .await;
    assert_eq!(
        actual,
        json!({
            "streams": [true, true, null],
            "chunks": ["0:to stream\n", "1:err stream\n"],
            "fromReader": {"shape": ["function", "undefined", true, true], "text": "ab", "same": true},
            "ended": "ended",
            "accessors": ["function", "function", "function"]
        })
    );
    assert_eq!(capture.stdout(), "main start\nworker log 1\nworker write\nworker log 2\nmain exit 0\n");
    assert_eq!(capture.stderr(), "worker error 1\n");
}

/// worker.performance.eventLoopUtilization() reads the worker's own loop.
#[tokio::test]
async fn worker_event_loop_utilization_like_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    // Expected output from Node 22.22.2.
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { Worker } = require("worker_threads");
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("worker startup");
// Whether the worker has idled at a given moment is a race in Node too, so idle time is only a number.
const shape = (value) => Object.fromEntries(Object.entries(value).map(([key, number]) => {
  if (typeof number !== "number" || number < 0 || (key === "utilization" && number > 1)) return [key, number];
  return [key, key === "idle" ? "number" : number > 0 ? "positive" : 0];
}));
const worker = new Worker(`
const { parentPort } = require("worker_threads");
parentPort.on("message", (message) => {
  if (message === "exit") process.exit(0);
  let sum = 0;
  for (let i = 0; i < 2e6; i++) sum += i;
  parentPort.postMessage(sum);
});
parentPort.postMessage("ready");
`, { eval: true });
const out = {};
out.keys = Object.keys(worker.performance);
out.before = worker.performance.eventLoopUtilization();
await new Promise((resolve) => worker.once("message", resolve));
const first = worker.performance.eventLoopUtilization();
out.first = shape(first);
stage("worker activity");
worker.postMessage("work");
await new Promise((resolve) => worker.once("message", resolve));
const second = worker.performance.eventLoopUtilization();
out.second = shape(second);
out.grew = second.active > first.active && second.idle >= first.idle;
const delta = worker.performance.eventLoopUtilization(second, first);
out.delta = shape(delta);
out.deltaMatches = Math.abs(delta.active - (second.active - first.active)) < 1e-9;
out.since = Object.keys(worker.performance.eventLoopUtilization(first));
stage("worker exit");
worker.postMessage("exit");
await new Promise((resolve) => worker.once("exit", resolve));
out.after = worker.performance.eventLoopUtilization();
return out;
"#,
        30,
    )
    .await;
    assert_eq!(
        actual,
        json!({
            "keys": ["eventLoopUtilization"],
            "before": {"idle": 0, "active": 0, "utilization": 0},
            "first": {"idle": "number", "active": "positive", "utilization": "positive"},
            "second": {"idle": "number", "active": "positive", "utilization": "positive"},
            "grew": true,
            "delta": {"idle": "number", "active": "positive", "utilization": "positive"},
            "deltaMatches": true,
            "since": ["idle", "active", "utilization"],
            "after": {"idle": 0, "active": 0, "utilization": 0}
        })
    );
}

/// Growing a SharedArrayBuffer in one thread changes its length in the others.
#[tokio::test]
async fn growable_shared_array_buffers_grow_in_every_thread() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    // Expected output from Node 22.22.2.
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { Worker } = require("worker_threads");
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("worker growth");
const sab = new SharedArrayBuffer(4, { maxByteLength: 64 });
const view = new Uint8Array(sab);
const fixed = new Uint8Array(sab, 0, 2);
const data = new DataView(sab);
const gate = new Int32Array(new SharedArrayBuffer(8));
const out = [];
const worker = new Worker(`
const { parentPort } = require("worker_threads");
parentPort.once("message", ({ sab, tiny, gate }) => {
  const before = [sab.byteLength, sab.growable, sab.maxByteLength, tiny.growable, tiny.maxByteLength, Object.prototype.toString.call(gate.buffer)];
  const view = new Uint8Array(sab);
  sab.grow(16);
  view[10] = 7;
  let error;
  try { sab.grow(8); } catch (e) { error = e.constructor.name; }
  parentPort.postMessage({ before, after: sab.byteLength, length: view.length, error });
  Atomics.wait(gate, 0, 0);
  parentPort.postMessage({ seen: sab.byteLength, view: new Uint8Array(sab).length, value: new Uint8Array(sab)[20], gate: Atomics.load(gate, 1) });
});
`, { eval: true });
const first = new Promise((resolve) => worker.once("message", resolve));
worker.postMessage({ sab, tiny: new SharedArrayBuffer(4, { maxByteLength: 4 }), gate });
out.push(await first);
out.push({ main: sab.byteLength, view: view.length, fixed: fixed.length, value: view[10], data: data.byteLength, beyond: view[12] });
stage("parent growth");
sab.grow(32);
view[20] = 1;
const second = new Promise((resolve) => worker.once("message", resolve));
Atomics.store(gate, 1, 42);
Atomics.store(gate, 0, 1);
Atomics.notify(gate, 0);
out.push(await second);
await worker.terminate();
return out;
"#,
        30,
    )
    .await;
    assert_eq!(
        actual,
        json!([
            {
                "before": [4, true, 64, true, 4, "[object SharedArrayBuffer]"],
                "after": 16,
                "length": 16,
                "error": "RangeError"
            },
            {"main": 16, "view": 16, "fixed": 2, "value": 7, "data": 16, "beyond": 0},
            {"seen": 32, "view": 32, "value": 1, "gate": 42}
        ])
    );
}

#[tokio::test]
async fn shared_buffer_clones_keep_zero_and_unaligned_maxima() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { MessageChannel, receiveMessageOnPort } = require("node:worker_threads");
const { port1, port2 } = new MessageChannel();
const list = [new SharedArrayBuffer(0), new SharedArrayBuffer(0, { maxByteLength: 0 }),
              new SharedArrayBuffer(0, { maxByteLength: 5 }), new SharedArrayBuffer(5, { maxByteLength: 5 })];
const info = (value) => [value.byteLength, value.maxByteLength, value.growable];
const clones = structuredClone(list);
port1.postMessage(list);
const received = receiveMessageOnPort(port2).message;
port1.close();
port2.close();
return [clones.map(info), received.map(info)];
"#,
        10,
    )
    .await;
    // Node 22.22.2 distinguishes a growable maximum of zero from a fixed buffer.
    let expected = json!([[0, 0, false], [0, 0, true], [0, 5, true], [5, 5, true]]);
    assert_eq!(actual, json!([expected, expected]));
}

/// Each operation must see growth without an earlier byteLength read refreshing the view.
#[tokio::test]
async fn shared_views_observe_growth_on_first_access() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs(
        &runtime,
        &root,
        r#"
const checks = [
  (b) => new DataView(b, 3).byteLength,
  (_, a) => Object.keys(a).join(),
  (_, a) => Object.hasOwn(a, 3),
  (_, a) => 3 in a,
  (_, a) => Object.getOwnPropertyDescriptor(a, 3)?.value,
  (_, a) => Reflect.defineProperty(a, 3, { value: 10 }),
  (_, a) => Reflect.deleteProperty(a, 3),
  (_, a) => new Uint8Array(a).length,
  (_, a) => { const keys = []; for (const k in a) keys.push(k); return keys.join(); },
];
return checks.map((check) => {
  const b = new SharedArrayBuffer(2, { maxByteLength: 7 });
  const a = new Uint8Array(b);
  const other = structuredClone(b);
  other.grow(5);
  new Uint8Array(other)[3] = 8;
  return check(b, a);
});
"#,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(actual, json!([2, "0,1,2,3,4", true, true, 8, true, false, 5, "0,1,2,3,4"]));
}

/// A growable SharedArrayBuffer keeps its length on a runtime without pi's shared allocator.
#[test]
fn growable_shared_array_buffers_work_without_the_shared_allocator() {
    use pi_js::rquickjs::{Context, Runtime};

    let runtime = Runtime::new().unwrap();
    let context = Context::full(&runtime).unwrap();
    // Expected output from Node 22.22.2.
    let actual: String = context
        .with(|ctx| {
            ctx.eval(
                r#"
const sab = new SharedArrayBuffer(8, { maxByteLength: 8 });
const view = new Uint8Array(sab);
view[7] = 1;
sab.grow(8);
[sab.byteLength, view.length, sab.growable, sab.maxByteLength, view[7]].join()
"#,
            )
        })
        .unwrap();
    assert_eq!(actual, "8,8,true,8,1");
}
