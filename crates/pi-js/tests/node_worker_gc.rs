//! Node 22.22.2 collects cyclic buffers without charging their bytes to the worker heap.

use crate::common::{run_cjs_within, runtime, tempdir};
use serde_json::json;

#[tokio::test]
async fn external_buffer_pressure_reaches_the_current_observer() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { Worker } = require("worker_threads");
const stage = step => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
const out = [];
for (const op of ["allocate", "resize", "transfer"]) {
  stage(op);
  const w = new Worker(`
    const { parentPort, workerData } = require("worker_threads");
    const { PerformanceObserver } = require("perf_hooks");
    const seen = new Set();
    const observe = name => {
      const observer = new PerformanceObserver(() => seen.add(name));
      observer.observe({ type: "gc" });
      return observer;
    };
    const pool = workerData === "allocate" ? [] :
      Array.from({ length: 96 }, () => new ArrayBuffer(0, { maxByteLength: 1 << 20 }));
    const old = observe("old");
    for (let i = 0; i < 96; i++) {
      let b;
      if (workerData === "allocate") b = new ArrayBuffer(1 << 20);
      if (workerData === "resize") {
        b = pool.pop();
        b.resize(1 << 20);
      }
      if (workerData === "transfer") b = pool.pop().transfer(1 << 20);
      b.self = b;
    }
    old.disconnect();
    const current = observe("current");
    setImmediate(() => setImmediate(() => {
      current.disconnect();
      parentPort.postMessage([...seen]);
    }));
  `, {eval: true, workerData: op, resourceLimits: {maxOldGenerationSizeMb: 16, maxYoungGenerationSizeMb: 12}});
  const messages = [];
  w.on("message", m => messages.push(m));
  w.on("error", e => messages.push(e.code));
  out.push([op, await new Promise(r => w.on("exit",r)), messages]);
}
return out;
"#,
        30,
    )
    .await;
    assert_eq!(
        actual,
        json!([["allocate", 0, [["current"]]], ["resize", 0, [["current"]]], ["transfer", 0, [["current"]]]])
    );
}
