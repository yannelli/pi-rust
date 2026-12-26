//! worker_threads resourceLimits, running out of memory, and postMessageToThread.

use crate::common;

use common::*;
use serde_json::json;

/// Limits as the worker and its parent report them, and a worker that outgrows its heap.
#[tokio::test]
async fn resource_limits_and_out_of_memory_like_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    // Expected output from Node 22.22.2.
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { Worker } = require("worker_threads");
const out = [];
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("worker limits");
const cases = [
  { maxOldGenerationSizeMb: 64 },
  { maxYoungGenerationSizeMb: 4, maxOldGenerationSizeMb: 64, codeRangeSizeMb: 8, stackSizeMb: 2 },
  { maxYoungGenerationSizeMb: 100, maxOldGenerationSizeMb: 32, codeRangeSizeMb: 0, stackSizeMb: 0.5 },
  { maxYoungGenerationSizeMb: 1.5, maxOldGenerationSizeMb: 300, stackSizeMb: 5.5 },
];
for (const resourceLimits of cases) {
  const worker = new Worker(`
const { parentPort, resourceLimits } = require("worker_threads");
parentPort.postMessage(resourceLimits);
parentPort.once("message", () => process.exit(0));
`, { eval: true, resourceLimits });
  const inner = await new Promise((resolve) => worker.once("message", resolve));
  const during = worker.resourceLimits;
  worker.postMessage("exit");
  const code = await new Promise((resolve) => worker.once("exit", resolve));
  // Without maxYoungGenerationSizeMb the young generation follows the machine's memory, as in V8.
  if (resourceLimits.maxYoungGenerationSizeMb === undefined) {
    for (const limits of [inner, during]) limits.maxYoungGenerationSizeMb = limits.maxYoungGenerationSizeMb > 0;
  }
  out.push({ resourceLimits, inner, during, code, after: worker.resourceLimits });
}
const worker = new Worker(`
const { parentPort } = require("worker_threads");
const keep = [];
process.on("exit", (code) => parentPort.postMessage("exit handler " + code));
try {
  for (;;) keep.push(new Array(1e4).fill(Math.random()));
} catch (error) {
  parentPort.postMessage("caught " + error);
}
`, { eval: true, resourceLimits: { maxOldGenerationSizeMb: 16 } });
stage("out of memory");
const events = [];
worker.on("message", (message) => events.push(["message", message]));
worker.on("error", (error) => events.push(["error", error.name, error.code, error.message, Object.keys(error), error instanceof Error]));
const code = await new Promise((resolve) => worker.on("exit", resolve));
events.push(["exit", code, worker.resourceLimits]);
out.push(events);
return out;
"#,
        60,
    )
    .await;
    assert_eq!(
        actual,
        json!([
            {
                "resourceLimits": {"maxOldGenerationSizeMb": 64},
                "inner": {
                    "maxYoungGenerationSizeMb": true,
                    "maxOldGenerationSizeMb": 64,
                    "codeRangeSizeMb": 0,
                    "stackSizeMb": 4
                },
                "during": {
                    "maxYoungGenerationSizeMb": true,
                    "maxOldGenerationSizeMb": 64,
                    "codeRangeSizeMb": 0,
                    "stackSizeMb": 4
                },
                "code": 0,
                "after": {}
            },
            {
                "resourceLimits": {
                    "maxYoungGenerationSizeMb": 4,
                    "maxOldGenerationSizeMb": 64,
                    "codeRangeSizeMb": 8,
                    "stackSizeMb": 2
                },
                "inner": {
                    "maxYoungGenerationSizeMb": 4,
                    "maxOldGenerationSizeMb": 64,
                    "codeRangeSizeMb": 8,
                    "stackSizeMb": 2
                },
                "during": {
                    "maxYoungGenerationSizeMb": 4,
                    "maxOldGenerationSizeMb": 64,
                    "codeRangeSizeMb": 8,
                    "stackSizeMb": 2
                },
                "code": 0,
                "after": {}
            },
            {
                "resourceLimits": {
                    "maxYoungGenerationSizeMb": 100,
                    "maxOldGenerationSizeMb": 32,
                    "codeRangeSizeMb": 0,
                    "stackSizeMb": 0.5
                },
                "inner": {
                    "maxYoungGenerationSizeMb": 100,
                    "maxOldGenerationSizeMb": 32,
                    "codeRangeSizeMb": 0,
                    "stackSizeMb": 0.5
                },
                "during": {
                    "maxYoungGenerationSizeMb": 100,
                    "maxOldGenerationSizeMb": 32,
                    "codeRangeSizeMb": 0,
                    "stackSizeMb": 0.5
                },
                "code": 0,
                "after": {}
            },
            {
                "resourceLimits": {"maxYoungGenerationSizeMb": 1.5, "maxOldGenerationSizeMb": 300, "stackSizeMb": 5.5},
                "inner": {
                    "maxYoungGenerationSizeMb": 1.5,
                    "maxOldGenerationSizeMb": 300,
                    "codeRangeSizeMb": 0,
                    "stackSizeMb": 5.5
                },
                "during": {
                    "maxYoungGenerationSizeMb": 1.5,
                    "maxOldGenerationSizeMb": 300,
                    "codeRangeSizeMb": 0,
                    "stackSizeMb": 5.5
                },
                "code": 0,
                "after": {}
            },
            [
                [
                    "error",
                    "Error",
                    "ERR_WORKER_OUT_OF_MEMORY",
                    "Worker terminated due to reaching memory limit: JS heap out of memory",
                    ["code"],
                    true
                ],
                ["exit", 1, {}]
            ]
        ])
    );
}

/// postMessageToThread routing, its errors, and its timeout while the target thread is blocked.
#[tokio::test]
async fn post_message_to_thread_like_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    // Expected output from Node 22.22.2.
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { Worker, postMessageToThread, threadId, MessageChannel } = require("worker_threads");
const out = {};
const settle = (label, promise) => promise.then(
  (value) => { out[label] = ["ok", value]; },
  (error) => { out[label] = ["err", error.name, error.code, error.message, Object.keys(error)]; },
);
const received = [];
process.on("workerMessage", (value, source) => {
  received.push([value, source]);
  if (value === "throw") throw new Error("boom");
});
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("invalid destinations");
out.fn = [typeof postMessageToThread, postMessageToThread.length, postMessageToThread.name];
await settle("same", postMessageToThread(threadId, "x"));
await settle("missing", postMessageToThread(999, "x"));
await settle("missing timeout", postMessageToThread(999, "x", 10));
for (const bad of ["1", -1, NaN, Infinity, null]) await settle(`bad timeout ${bad}`, postMessageToThread(999, "x", [], bad));
await settle("bad transfer", postMessageToThread(999, "x", 5));
const gate = new Int32Array(new SharedArrayBuffer(4));
const worker = new Worker(`
const { postMessageToThread, parentPort, workerData, threadId, Worker } = require("worker_threads");
let nested;
process.on("workerMessage", (value, source) => {
  parentPort.postMessage(["worker got", value && value.port ? "port" : value, source === 0 ? 0 : source === nested?.threadId ? "nested" : source]);
  if (value === "throw") throw new Error("worker boom");
  if (value && value.port) {
    value.port.postMessage("via transferred port");
    value.port.close();
  }
});
parentPort.on("message", async (message) => {
  if (message === "to main") {
    const results = [];
    for (const value of ["hi", "throw"]) await postMessageToThread(0, value).then(() => results.push("ok"), (error) => results.push(error.code));
    parentPort.postMessage(["worker results", results]);
  } else if (message === "block") {
    parentPort.postMessage(["blocking"]);
    Atomics.wait(workerData, 0, 0);
  } else if (message === "nested") {
    nested = new Worker(\`
      const { postMessageToThread, parentPort, workerData } = require("worker_threads");
      process.on("workerMessage", (value, source) => {
        parentPort.postMessage(["nested got", value, source === 0 ? "main" : source === workerData ? "parent" : source]);
      });
      const report = (label) => (result) => parentPort.postMessage([label, result && result.code ? result.code : "ok"]);
      postMessageToThread(0, "from nested").then(report("nested to main"), report("nested to main"));
      postMessageToThread(workerData, "from nested").then(report("nested to parent"), report("nested to parent"));
      parentPort.on("message", () => postMessageToThread(12345, "x").then(report("nested to missing"), report("nested to missing")));
    \`, { eval: true, workerData: threadId });
    nested.on("message", (message) => parentPort.postMessage(message));
    nested.once("online", () => parentPort.postMessage(["nested id", nested.threadId]));
  } else if (message === "nested missing") nested.postMessage("go");
  else if (message === "nested exit") nested.terminate().then(() => parentPort.postMessage(["nested gone"]));
  else if (message === "exit") process.exit(0);
});
`, { eval: true, workerData: gate });
const fromWorker = [];
const waiters = [];
worker.on("message", (message) => {
  fromWorker.push(message);
  for (const waiter of waiters.splice(0)) waiter(message);
});
const nextMessage = (label, value) => new Promise(function wait(resolve) {
  if (fromWorker.some((message) => message[0] === label && (value === undefined || message[1] === value))) resolve();
  else waiters.push(() => wait(resolve));
});
stage("early message");
const early = settle("early", postMessageToThread(worker.threadId, { early: 1 }));
await new Promise((resolve) => worker.once("online", resolve));
await early;
await settle("main to worker", postMessageToThread(worker.threadId, { a: 1 }));
await settle("main to worker throw", postMessageToThread(worker.threadId, "throw"));
const { port1, port2 } = new MessageChannel();
stage("port transfer");
const viaPort = new Promise((resolve) => port1.once("message", resolve));
await settle("transfer", postMessageToThread(worker.threadId, { port: port2 }, [port2]));
out.viaPort = await viaPort;
port1.close();
worker.postMessage("to main");
await nextMessage("worker results");
worker.postMessage("block");
stage("blocked worker");
await nextMessage("blocking");
await settle("timeout", postMessageToThread(worker.threadId, "late", 50));
Atomics.store(gate, 0, 1);
Atomics.notify(gate, 0);
// The worker still gets the message once it is free again.
await nextMessage("worker got", "late");
worker.postMessage("nested");
stage("nested worker");
await nextMessage("nested id");
const nestedId = fromWorker.find((message) => message[0] === "nested id")[1];
fromWorker.splice(fromWorker.findIndex((message) => message[0] === "nested id"), 1);
await nextMessage("nested to main");
await nextMessage("nested to parent");
out.nestedIsNew = nestedId !== worker.threadId && nestedId !== threadId;
await settle("main to nested", postMessageToThread(nestedId, "from main"));
worker.postMessage("nested missing");
await nextMessage("nested to missing");
worker.postMessage("nested exit");
await nextMessage("nested gone");
stage("worker exit");
const workerId = worker.threadId;
worker.postMessage("exit");
await new Promise((resolve) => worker.once("exit", resolve));
out.threadIdAfterExit = worker.threadId;
await settle("after exit", postMessageToThread(workerId, "x"));
out.received = received.map(([value, source]) => [value, source === workerId ? "worker" : source === nestedId ? "nested" : source]);
out.fromWorker = fromWorker.map((message) => JSON.stringify(message)).sort();
return out;
"#,
        60,
    )
    .await;
    assert_eq!(
        actual,
        json!({
            "fn": ["function", 4, "postMessageToThread"],
            "same": [
                "err",
                "Error",
                "ERR_WORKER_MESSAGING_SAME_THREAD",
                "Cannot sent a message to the same thread",
                ["code"]
            ],
            "missing": [
                "err",
                "Error",
                "ERR_WORKER_MESSAGING_FAILED",
                "Cannot find the destination thread or listener",
                ["code"]
            ],
            "missing timeout": [
                "err",
                "Error",
                "ERR_WORKER_MESSAGING_FAILED",
                "Cannot find the destination thread or listener",
                ["code"]
            ],
            "bad timeout 1": [
                "err",
                "TypeError",
                "ERR_INVALID_ARG_TYPE",
                "The \"timeout\" argument must be of type number. Received type string ('1')",
                ["code"]
            ],
            "bad timeout -1": [
                "err",
                "RangeError",
                "ERR_OUT_OF_RANGE",
                "The value of \"timeout\" is out of range. It must be >= 0. Received -1",
                ["code"]
            ],
            "bad timeout NaN": [
                "err",
                "RangeError",
                "ERR_OUT_OF_RANGE",
                "The value of \"timeout\" is out of range. It must be >= 0. Received NaN",
                ["code"]
            ],
            "bad timeout Infinity": [
                "err",
                "Error",
                "ERR_WORKER_MESSAGING_FAILED",
                "Cannot find the destination thread or listener",
                ["code"]
            ],
            "bad timeout null": [
                "err",
                "TypeError",
                "ERR_INVALID_ARG_TYPE",
                "The \"timeout\" argument must be of type number. Received null",
                ["code"]
            ],
            "bad transfer": [
                "err",
                "Error",
                "ERR_WORKER_MESSAGING_FAILED",
                "Cannot find the destination thread or listener",
                ["code"]
            ],
            "early": ["ok", null],
            "main to worker": ["ok", null],
            "main to worker throw": [
                "err",
                "Error",
                "ERR_WORKER_MESSAGING_ERRORED",
                "The destination thread threw an error while processing the message",
                ["code"]
            ],
            "transfer": ["ok", null],
            "viaPort": "via transferred port",
            "timeout": [
                "err",
                "Error",
                "ERR_WORKER_MESSAGING_TIMEOUT",
                "Sending a message to another thread timed out",
                ["code"]
            ],
            "nestedIsNew": true,
            "main to nested": ["ok", null],
            "threadIdAfterExit": -1,
            "after exit": [
                "err",
                "Error",
                "ERR_WORKER_MESSAGING_FAILED",
                "Cannot find the destination thread or listener",
                ["code"]
            ],
            "received": [["hi", "worker"], ["throw", "worker"], ["from nested", "nested"]],
            "fromWorker": [
                "[\"blocking\"]", "[\"nested gone\"]", "[\"nested got\",\"from main\",\"main\"]",
                "[\"nested to main\",\"ok\"]", "[\"nested to missing\",\"ERR_WORKER_MESSAGING_FAILED\"]",
                "[\"nested to parent\",\"ok\"]", "[\"worker got\",\"from nested\",\"nested\"]",
                "[\"worker got\",\"late\",0]", "[\"worker got\",\"port\",0]", "[\"worker got\",\"throw\",0]",
                "[\"worker got\",{\"a\":1},0]", "[\"worker got\",{\"early\":1},0]",
                "[\"worker results\",[\"ok\",\"ERR_WORKER_MESSAGING_ERRORED\"]]"
            ]
        })
    );
}
