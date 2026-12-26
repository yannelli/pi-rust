//! Worker teardown during callbacks, transfers, and startup.

use crate::common::*;
use serde_json::json;

#[tokio::test]
async fn self_posting_ports_yield_to_immediates() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { MessageChannel } = require("worker_threads");
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("starvation");
const run = initial => new Promise(resolve => {
  const { port1, port2 } = new MessageChannel();
  stage("backlog " + initial);
  let n = 0;
  port1.on("message", () => {
    if (++n === 1) setImmediate(() => {
      port1.close(); port2.close();
      resolve(n);
    });
    if (n < 2000) port2.postMessage(n);
  });
  for (let i = 0; i < initial; ++i) port2.postMessage(i);
});
return [await run(1), await run(1500)];
"#,
        30,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(actual, json!([1000, 1500]));
}

#[tokio::test]
async fn posting_the_destination_discards_transfers() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { MessageChannel } = require("worker_threads");
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("circular");
const a = new MessageChannel(), b = new MessageChannel();
const warnings = [];
process.on("warning", e => warnings.push(e.message));
const closed = new Promise(resolve => b.port1.on("close", () => resolve(b.port1.hasRef())));
b.port1.ref();
a.port1.postMessage(null, [a.port2, b.port2]);
a.port1.close();
stage("sibling close");
return [await closed, warnings];
"#,
        30,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(
        actual,
        json!([false, ["The target port was posted to itself, and the communication channel was lost"]])
    );
}

#[tokio::test]
async fn worker_option_errors_preserve_unposted_transfers() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { Worker, MessageChannel } = require("worker_threads");
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("startup");
const out = [];
for (const when of [2, 3]) {
  const { port1, port2 } = new MessageChannel();
  stage("stdin read " + when);
  let reads = 0;
  const options = {
    eval: true, workerData: port2, transferList: [port2],
    get stdin() {
      if (++reads === when) throw new Error("input");
      return false;
    }
  };
  let worker;
  try {
    worker = new Worker("require('worker_threads').workerData.close()", options);
  } catch (error) {
    out.push([error.message, reads]);
  }
  if (worker) out.push([await new Promise(resolve => worker.once("exit", resolve)), reads]);
  else {
    structuredClone(port2, { transfer: [port2] }).close();
    out.push("retained");
  }
  port1.close();
}
return out;
"#,
        30,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(actual, json!([["input", 2], "retained", [0, 2]]));
}

#[tokio::test]
async fn fatal_heap_errors_stop_queued_callbacks() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { Worker } = require("worker_threads");
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
const out = [];
for (const schedule of ["queueMicrotask", "setImmediate", "setTimeout", "direct"]) {
  stage(schedule);
  const log = [];
  const worker = new Worker(`
    const { parentPort, workerData } = require("worker_threads");
    const exhaust = () => {
      process.nextTick(() => parentPort.postMessage("tick"));
      setImmediate(() => parentPort.postMessage("immediate"));
      const keep = [];
      for (;;) keep.push(new Array(1e4).fill(Math.random()));
    };
    parentPort.on("message", () => {
      if (workerData === "direct") exhaust();
      else globalThis[workerData](exhaust);
    });
    parentPort.postMessage("ready");
  `, { eval: true, workerData: schedule, resourceLimits: { maxOldGenerationSizeMb: 16, maxYoungGenerationSizeMb: 4 } });
  worker.on("error", error => log.push(error.code));
  worker.on("message", value => {
    stage(value);
    log.push(value);
    if (value === "ready") setImmediate(() => worker.postMessage("oom"));
  });
  log.push(await new Promise(resolve => worker.once("exit", resolve)));
  out.push(log);
}
return out;
"#,
        30,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(actual, json!(vec![json!(["ready", "ERR_WORKER_OUT_OF_MEMORY", 1]); 4]));
}

#[tokio::test]
async fn each_port_yields_before_idle_and_worker_exit() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
const { Worker, MessageChannel, MessagePort } = require("worker_threads");
const counts = async (fill) => {
  const channels = [new MessageChannel(), new MessageChannel()];
  const received = [0, 0];
  return new Promise(resolve => {
    for (const [i, { port1, port2 }] of channels.entries()) {
      port1.on("message", () => {
        if (++received[i] === 1 && i === 0) setImmediate(() => {
          for (const pair of channels) {
            pair.port1.close();
            pair.port2.close();
          }
          resolve(received);
        });
        if (!fill && received[i] < 2500) port2.postMessage(0);
      });
      for (let j = 0; j < (fill || 1); ++j) port2.postMessage(0);
    }
  });
};
const out = {};
stage("two queues");
out.queues = await counts(700);
stage("two chains");
out.chains = await counts(0);
stage("unref");
const worker = new Worker(`
  const { MessageChannel, parentPort } = require("worker_threads");
  const { port1, port2 } = new MessageChannel();
  let n = 0;
  process.on("beforeExit", () => parentPort.postMessage(n));
  process.on("exit", () => parentPort.postMessage(n));
  port1.on("message", () => {
    if (++n === 1) port1.unref();
    if (n < 3000) port2.postMessage(n);
  });
  port2.postMessage(0);
`, { eval: true });
out.unref = [];
worker.on("message", n => out.unref.push(n));
await new Promise(resolve => worker.once("exit", resolve));
stage("final message");
const last = new Worker(`
  const { parentPort } = require("worker_threads");
  for (let n = 0; n < 3000; ++n) parentPort.postMessage(n);
`, { eval: true });
let count = 0;
last.on("message", n => {
  if (count === n) ++count;
});
out.exit = [await new Promise(resolve => last.once("exit", resolve)), count];
stage("listener setup");
const data = new ArrayBuffer(8);
const original = MessagePort.prototype.on;
try {
  MessagePort.prototype.on = function(type, ...args) {
    if (type === "message") throw new Error("failed to start listening");
    return original.call(this, type, ...args);
  };
  new Worker("void 0", { eval: true, workerData: data, transferList: [data] });
} catch (e) {
  out.setup = [e.message, data.detached];
} finally {
  MessagePort.prototype.on = original;
}
return out;
"#,
        30,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(
        actual,
        json!({
            "queues": [700, 700], "chains": [1000, 1000], "unref": [1000, 1000], "exit": [0, 3000],
            "setup": ["failed to start listening", false]
        })
    );
}
