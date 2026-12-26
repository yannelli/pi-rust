//! Asynchronous module.register hooks against Node 22.22.2.
use crate::common::{run_cjs_within, runtime, tempdir, write};
use serde_json::json;

#[tokio::test]
async fn registration_waits_for_initialize_but_import_keeps_the_event_loop_running() {
    let (_dir, root) = tempdir();
    write(&root, "part.txt", "export const answer = 42;");
    write(
        &root,
        "gate.mjs",
        r#"
import { isMainThread, isInternalThread, threadId, parentPort, workerData } from "node:worker_threads";
import { readFile } from "node:fs/promises";
import { setTimeout as delay } from "node:timers/promises";
await delay(1);
let port, loads = 0;
export async function initialize(data) {
  await delay(1);
  globalThis.hookOnly = true;
  port = data.port;
  Atomics.store(data.flag, 0, 1);
}
export async function resolve(specifier, context, next) {
  if (!specifier.startsWith("gate:")) return next(specifier, context);
  await delay(1);
  if (specifier === "gate:resolve") throw new RangeError("bad specifier");
  return { url: specifier, format: "module", shortCircuit: true };
}
export async function load(url, context, next) {
  if (!url.startsWith("gate:")) return next(url, context);
  if (url === "gate:fail") throw Object.assign(new TypeError("stop"), { code: "E_HOOK" });
  if (url === "gate:child") {
    const source = await readFile(new URL("./part.txt", import.meta.url), "utf8");
    return { format: "module", shortCircuit: true, source };
  }
  const info = [isMainThread, isInternalThread, threadId > 0, parentPort === null, workerData === null, ++loads, context.format];
  const reply = new Promise(resolve => port.once("message", resolve));
  port.postMessage("ready");
  const value = await reply;
  port.close();
  return { format: "module", shortCircuit: true, source:
    'export {answer} from "gate:child"; export const info=' + JSON.stringify([...info, value]) };
}
"#,
    );
    let (runtime, capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const stage = step => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
const flag = new Int32Array(new SharedArrayBuffer(4));
const { port1, port2 } = new MessageChannel();
stage("register");
require("module").register("./gate.mjs", { parentURL: require("url").pathToFileURL(__filename),
  data: { flag, port: port2 }, transferList: [port2] });
const initialized = flag[0];
port1.once("message", message => {
  stage("reply");
  setImmediate(() => { port1.postMessage(message); port1.close(); });
});
stage("load");
let turn = 0;
const first = import("gate:root").then(m => [m, turn]);
const second = import("gate:root");
while (turn < 32) { await 0; turn++; }
const [[a, at], b] = await Promise.all([first, second]);
stage("failure");
const fail = s => import(s).catch(e => e);
const err = await fail("gate:fail");
const [x, y] = await Promise.all([fail("gate:resolve"), fail("gate:resolve")]);
return [initialized, globalThis.hookOnly === undefined, at, a === b, a.info, a.answer,
  err.name, err.code, err === await fail("gate:fail"), x.name, x === y];
"#,
        20,
    )
    .await;
    assert_eq!(
        actual,
        json!([
            1,
            true,
            32,
            true,
            [false, true, true, true, true, 1, "module", "ready"],
            42,
            "TypeError",
            "E_HOOK",
            true,
            "RangeError",
            false
        ])
    );
    tokio::time::timeout(std::time::Duration::from_secs(10), runtime.idle())
        .await
        .expect("loader kept the runtime alive")
        .unwrap();
    assert!(capture.uncaught.lock().unwrap().is_empty());
}

#[tokio::test]
async fn concurrent_imports_can_start_at_opposite_ends_of_a_cycle() {
    let (_dir, root) = tempdir();
    write(
        &root,
        "cycle-loader.mjs",
        r#"
import { setImmediate } from "node:timers/promises";
export async function resolve(name, context, next) {
  if (!name.startsWith("cycle:")) return next(name, context);
  await setImmediate();
  return { url: name, format: "module", shortCircuit: true };
}
export async function load(url, context, next) {
  if (!url.startsWith("cycle:")) return next(url, context);
  const source = url === "cycle:a"
    ? 'import { read } from "cycle:b"; export const token = {}; export { read }; export const resolved = import.meta.resolve("cycle:b");'
    : 'import { token } from "cycle:a"; export function read() { return token; }';
  return { format: "module", source, shortCircuit: true };
}
"#,
    );
    let (runtime, capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const stage = step => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("register");
const { register } = require("module");
register("./cycle-loader.mjs", require("url").pathToFileURL(__filename));
stage("cycle");
const [a, b] = await Promise.all([import("cycle:a"), import("cycle:b")]);
return [a.resolved, a.read === b.read, b.read() === a.token, a === await import("cycle:a")];
"#,
        20,
    )
    .await;
    assert_eq!(actual, json!(["cycle:b", true, true, true]));
    tokio::time::timeout(std::time::Duration::from_secs(10), runtime.idle())
        .await
        .expect("loader kept the runtime alive")
        .unwrap();
    assert!(capture.uncaught.lock().unwrap().is_empty());
}

#[tokio::test]
async fn termination_interrupts_registration_waiting_for_an_initializer() {
    let (_dir, root) = tempdir();
    write(
        &root,
        "block.mjs",
        r#"
export async function initialize(port) {
  port.postMessage("waiting");
  await new Promise(resolve => port.on("message", resolve));
}
"#,
    );
    let (runtime, capture) = runtime(&root);
    let actual = run_cjs_within(&runtime, &root, r#"
const stage = step => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("start");
const { Worker, MessageChannel } = require("worker_threads");
const { port1, port2 } = new MessageChannel();
const worker = new Worker(`
  const { workerData } = require("worker_threads");
  require("module").register(workerData.url, { data: workerData.port, transferList: [workerData.port] });
`, { eval: true, workerData: { url: require("url").pathToFileURL(require.resolve("./block.mjs")).href, port: port2 }, transferList: [port2] });
const ready = await new Promise((resolve, reject) => { port1.once("message", resolve); worker.once("error", reject); });
stage("terminate");
port1.close();
return [ready, await worker.terminate()];
"#, 20).await;
    assert_eq!(actual, json!(["waiting", 1]));
    tokio::time::timeout(std::time::Duration::from_secs(10), runtime.idle())
        .await
        .expect("loader kept the runtime alive")
        .unwrap();
    assert!(capture.uncaught.lock().unwrap().is_empty());
}
