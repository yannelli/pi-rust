//! Worker lifetime and heap limits.

use crate::common::*;
use serde_json::json;

#[tokio::test]
async fn workers_stop_when_an_exception_handler_throws() {
    let (_dir, root) = tempdir();
    let (runtime, capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { Worker } = require("node:worker_threads");
const out = [];
for (const [handler, trigger] of [
  ["capture", "tick"], ["monitor", "sync"], ["listener", "promise"],
  ["handled", "sync"], ["rejection", "promise"], ["wrapped", "primitive"]
]) {
  require("fs").appendFileSync(require("path").join(__dirname, "stage"), handler + "\n");
  const worker = new Worker(`
    const { parentPort, workerData: [handler, trigger] } = require("node:worker_threads");
    process.on("exit", code => parentPort.postMessage("exit:" + code));
    const fail = () => { throw new Error("handler"); };
    if (handler === "capture") process.setUncaughtExceptionCaptureCallback(fail);
    if (handler === "monitor") process.on("uncaughtExceptionMonitor", fail);
    if (handler === "wrapped") process.on("uncaughtExceptionMonitor", e => parentPort.postMessage(e.code));
    if (handler === "listener") process.on("uncaughtException", fail);
    if (handler === "rejection") process.on("unhandledRejection", fail);
    if (handler === "handled") process.setUncaughtExceptionCaptureCallback(e => parentPort.postMessage(e.message));
    setImmediate(() => parentPort.postMessage("continued"));
    const error = new Error("original");
    if (trigger === "tick") process.nextTick(() => { throw error; });
    if (trigger === "promise") Promise.reject(error);
    if (trigger === "primitive") Promise.reject("bad");
    if (trigger === "sync") throw error;
  `, { eval: true, workerData: [handler, trigger] });
  const seen = [];
  worker.on("message", m => seen.push(m));
  worker.on("error", e => seen.push(e.code ? [e instanceof Error, e.name, e.code] : "error:" + e.message));
  seen.push(await new Promise(resolve => worker.once("exit", resolve)));
  out.push(seen);
}
return out;
"#,
        20,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(
        actual,
        json!([
            ["error:handler", 1],
            ["error:handler", 1],
            ["error:handler", 1],
            ["original", "continued", "exit:0", 0],
            ["exit:1", "error:handler", 1],
            ["ERR_UNHANDLED_REJECTION", "exit:1", [true, "UnhandledPromiseRejection", "ERR_UNHANDLED_REJECTION"], 1]
        ])
    );
    assert!(capture.uncaught.lock().unwrap().is_empty());
}

#[tokio::test]
async fn workers_wait_for_referenced_work() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { Worker, postMessageToThread } = require("node:worker_threads");
const run = async (source, options = {}, start) => {
  const worker = new Worker('const {parentPort,workerData}=require("worker_threads");' + source, { eval: true, ...options });
  const log = [];
  const done = new Promise((resolve,reject) => {
    worker.on("error", reject);
    worker.on("message", message => { log.push(message); start?.(worker,message); });
    worker.on("exit", code => { log.push(["exit", code]); resolve(log); });
  });
  return done;
};
const out = {};
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("stdin");
out.stdin = await run(`
  process.stdin.setEncoding("utf8").on("data", s => parentPort.postMessage(s));
  process.stdin.on("end", () => parentPort.postMessage("ended"));
  parentPort.postMessage("ready");
`, { stdin: true }, (worker,msg) => {
  if (msg === "ready") setImmediate(() => worker.stdin.end("input"));
});
stage("unread");
out.unread = await run("void process.stdin", { stdin:true });
stage("before");
out.before = await run(`
  let n = 0;
  process.on("beforeExit", code => {
    parentPort.postMessage(["before", code, ++n]);
    if (n === 1) setImmediate(() => { process.exitCode = 7; });
    if (n === 2) Promise.resolve().then(() => setImmediate(() => parentPort.postMessage("again")));
    if (n === 3) process.nextTick(() => parentPort.postMessage("tick"));
  });
  process.on("exit", code => parentPort.postMessage(["exit-handler", code]));
`);
stage("heap");
out.heap = await run(`
  const large = new ArrayBuffer(24 * 1024 * 1024);
  const grow = new ArrayBuffer(8, {maxByteLength: large.byteLength});
  new Uint8Array(grow)[0] = 23;
  grow.resize(large.byteLength);
  const moved = grow.transfer(large.byteLength - 1);
  parentPort.postMessage([large.byteLength, grow.detached, moved.byteLength, new Uint8Array(moved)[0]]);
`, { resourceLimits: {maxOldGenerationSizeMb:16, maxYoungGenerationSizeMb:4, stackSizeMb: 16} });
stage("waiter");
const waiter = new Worker(`
  const {parentPort,workerData}=require("worker_threads");
  const a=new Int32Array(workerData);
  parentPort.postMessage("ready");
  Atomics.wait(a,0,0);
`, { eval: true, workerData:new SharedArrayBuffer(4) });
await new Promise(resolve=>waiter.once("message",resolve));
stage("terminated");
out.terminated = await waiter.terminate();
stage("idle");
const idle = new Worker(`
  const {parentPort}=require("worker_threads");
  parentPort.on("message", () => parentPort.postMessage("awake"));
  parentPort.postMessage("ready");
`, {eval:true});
await new Promise(resolve=>idle.once("message",resolve));
const read = () => idle.performance.eventLoopUtilization();
stage("idle sample");
const first = read();
let sample;
do { await new Promise(setImmediate); sample = read(); } while (sample.idle - first.idle < 2);
stage("idle.postMessage");
idle.postMessage("wake");
await new Promise(resolve=>idle.once("message",resolve));
const awake=read();
out.waiting=[sample.idle > first.idle, awake.active >= sample.active, awake.idle >= sample.idle];
await idle.terminate();
stage("target");
const target = new Worker(`
  const {parentPort}=require("worker_threads");
  process.on("workerMessage", b => parentPort.postMessage(b.byteLength));
  parentPort.on("message", ()=>{});
  parentPort.postMessage("ready");
`, {eval:true});
await new Promise(resolve=>target.once("message",resolve));
const reply=new Promise(resolve=>target.once("message",resolve));
const b=new ArrayBuffer(8);
stage("postMessageToThread");
await postMessageToThread(target.threadId,b,{transfer:[b]},5000);
out.target=[b.detached,await reply];
await target.terminate();
return out;
"#,
        30,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(
        actual,
        json!({
            "stdin": ["ready", "input", "ended", ["exit", 0]],
            "unread": [["exit", 0]],
            "before": [["before", 0, 1], ["before", 7, 2], "again", ["before", 7, 3], "tick", ["exit-handler", 7], ["exit", 7]],
            "heap": [[25165824, true, 25165823, 23], ["exit", 0]],
            "terminated": 1,
            "waiting": [true, true, true],
            "target": [true, 8]
        })
    );
}

#[tokio::test]
async fn nested_worker_stops_when_its_parent_exits() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { Worker, MessageChannel, postMessageToThread } = require("worker_threads");
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("start parent worker");
const { port1, port2 } = new MessageChannel();
const ready = new Promise(resolve => port1.once("message", resolve));
const closed = new Promise(resolve => port1.once("close", () => resolve(port1.hasRef())));
const parent = new Worker(`
  const { Worker, parentPort, workerData } = require("worker_threads");
  const nested = new Worker(\`
    const { workerData } = require("worker_threads");
    workerData.on("message", () => {});
    workerData.postMessage(require("worker_threads").threadId);
  \`, { eval: true, workerData, transferList: [workerData] });
  nested.unref();
  parentPort.once("message", () => process.exit(0));
`, { eval: true, workerData: port2, transferList: [port2] });
const exited = new Promise(resolve => parent.once("exit", resolve));
const nestedId = await ready;
stage("stop parent worker");
parent.postMessage("exit");
const code = await exited;
stage("nested port close");
const ref = await closed;
stage("post after nested shutdown");
const failure = await postMessageToThread(nestedId, "late").catch(error => error.code);
return [nestedId > 0, code, ref, failure];
"#,
        30,
    )
    .await;
    // Node 22.22.2 leaves this untimed send pending. Don't retain an orphaned registration.
    assert_eq!(actual, json!([true, 0, false, "ERR_WORKER_MESSAGING_FAILED"]));
}

#[tokio::test]
async fn termination_skips_jobs_and_error_listeners() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { Worker } = require("worker_threads");
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
const out = [];
for (const schedule of ["direct", "setImmediate", "process.nextTick", "queueMicrotask"]) {
  stage(schedule);
  const flags = new Int32Array(new SharedArrayBuffer(16));
  const block = `(() => {
    process.on("uncaughtException", () => Atomics.store(flags, 1, 1));
    process.nextTick(() => Atomics.store(flags, 2, 1));
    queueMicrotask(() => Atomics.store(flags, 3, 1));
    parentPort.postMessage("ready");
    Atomics.wait(flags, 0, 0);
  })`;
  const worker = new Worker(`
    const { workerData: flags, parentPort } = require("worker_threads");
    ${schedule === "direct" ? block + "()" : schedule + "(" + block + ")"};
  `, { eval: true, workerData: flags });
  await new Promise(resolve => worker.once("message", resolve));
  stage("terminate " + schedule);
  out.push([await worker.terminate(), ...flags.slice(1)]);
}
return out;
"#,
        30,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(actual, json!(vec![json!([1, 0, 0, 0]); 4]));
}

#[tokio::test]
async fn atomics_wait_preserves_notifications_and_timeouts() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { Worker } = require("worker_threads");
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
const shared = new SharedArrayBuffer(4);
const array = new Int32Array(shared);
stage("start waiter");
const worker = new Worker(`
  const { parentPort, workerData } = require("worker_threads");
  const array = new Int32Array(workerData);
  parentPort.postMessage("ready");
  const first = Atomics.wait(array, 0, 0);
  const second = Atomics.wait(array, 0, 0, 75);
  parentPort.postMessage([first, second, Atomics.wait(array, 0, 1)]);
`, { eval: true, workerData: shared });
await new Promise(resolve => worker.once("message", resolve));
stage("notify waiter");
const reply = new Promise(resolve => worker.once("message", resolve));
while (Atomics.notify(array, 0) === 0) await new Promise(setImmediate);
stage("receive timeout");
return await reply;
"#,
        30,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(actual, json!(["ok", "timed-out", "not-equal"]));
}
