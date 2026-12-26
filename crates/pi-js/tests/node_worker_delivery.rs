//! Port queues and ownership across threads and vm contexts.

use crate::common::*;
use serde_json::json;

#[tokio::test]
async fn port_delivery_and_close_order() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { MessageChannel, Worker, receiveMessageOnPort } = require("worker_threads");
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
const out = {};
stage("one listener");
{
  const { port1, port2 } = new MessageChannel();
  port1.postMessage(1);
  port1.postMessage(2);
  const first = await new Promise(resolve => port2.once("message", resolve));
  await new Promise(setImmediate);
  out.once = [first, receiveMessageOnPort(port2)?.message];
  port1.close();
  port2.close();
}
stage("ticks between deliveries");
{
  const { port1, port2 } = new MessageChannel();
  const log = out.checkpoints = [];
  port1.postMessage(1);
  port1.postMessage(2);
  const received = new Promise(resolve => port2.on("message", value => {
    log.push("message" + value);
    process.nextTick(() => log.push("tick" + value));
    queueMicrotask(() => {
      log.push("micro" + value);
      if (value === 2) resolve();
    });
  }));
  queueMicrotask(() => log.push("before"));
  await received;
  port1.close();
  port2.close();
}
stage("transfer close");
{
  const { port1, port2 } = new MessageChannel();
  const log = out.transfer = [];
  const closed = new Promise(resolve => port2.on("close", () => {
    log.push("close");
    resolve();
  }));
  const next = structuredClone(port2, { transfer: [port2] });
  log.push("sync");
  queueMicrotask(() => log.push("micro"));
  await new Promise(setImmediate);
  log.push("immediate");
  port1.postMessage("received");
  log.push(receiveMessageOnPort(next)?.message);
  port2.close();
  await closed;
  port1.close();
  next.close();
}
stage("worker shutdown");
{
  const { port1, port2 } = new MessageChannel();
  const log = out.worker = [];
  const worker = new Worker("void 0", { eval: true, workerData: port2, transferList: [port2] });
  port1.on("message", () => {});
  port1.on("close", () => log.push(["close", port1.hasRef()]));
  await new Promise(resolve => worker.once("exit", () => {
    log.push("exit");
    resolve();
  }));
  await new Promise(setImmediate);
  out.hasRef = port1.hasRef();
  port1.close();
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
            "once": [1, 2],
            "checkpoints": ["before", "message1", "tick1", "micro1", "message2", "tick2", "micro2"],
            "transfer": ["sync", "micro", "immediate", "received", "close"],
            "worker": [["close", false], "exit"],
            "hasRef": false
        })
    );
}

#[tokio::test]
async fn moved_ports_preserve_buffer_views() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { MessageChannel, moveMessagePortToContext, receiveMessageOnPort } = require("worker_threads");
const vm = require("vm");
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("receive in context");
const { port1, port2 } = new MessageChannel();
const context = vm.createContext({});
context.port = moveMessagePortToContext(port2, context);
port1.postMessage("received");
const sync = receiveMessageOnPort(context.port).message;
const detached = vm.runInContext("const b = new ArrayBuffer(8); port.postMessage(b, [b]); b.detached", context);
const length = receiveMessageOnPort(port1).message.byteLength;
stage("context buffer views");
const reply = new Promise(resolve => port1.once("message", resolve));
vm.runInContext(`
  port.onmessage = ({data: {shared, view, fixed, other}}) => {
    shared.grow(10);
    other.resize(11);
    port.postMessage([shared instanceof SharedArrayBuffer, view instanceof Uint16Array,
      view.buffer === shared, view.length, fixed.byteLength, other instanceof ArrayBuffer,
      other.maxByteLength, new Uint8Array([9])]);
  };
  port.start();
`, context);
const shared = new SharedArrayBuffer(4, { maxByteLength: 12 });
port1.postMessage({ shared, view: new Uint16Array(shared), fixed: new DataView(shared, 0, 4),
  other: new ArrayBuffer(4, {maxByteLength: 15}) });
const result = await reply;
const view = result.pop();
context.port.close();
port1.close();
return { sync, detached, length, realm: [...result, view instanceof Uint8Array, view[0], shared.byteLength] };
"#,
        30,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(
        actual,
        json!({
            "sync": "received", "detached": true, "length": 8,
            "realm": [true, true, true, 5, 4, true, 15, true, 9, 10]
        })
    );
}

#[tokio::test]
async fn transferred_ports_survive_moves_and_close_on_discard() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { MessageChannel, Worker, receiveMessageOnPort, moveMessagePortToContext } = require("worker_threads");
const vm = require("vm");
const out = {};
const stage = (name) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), name + "\n");
stage("queued port");
{
  const { port1: a, port2: b } = new MessageChannel();
  const child = new MessageChannel();
  const closed = new Promise(resolve => child.port1.once("close", () => resolve(child.port1.hasRef())));
  child.port1.ref();
  a.postMessage(child.port2, [child.port2]);
  b.close();
  out.droppedRef = await closed;
  a.close();
}
stage("moved port");
{
  const { port1: a, port2: b } = new MessageChannel();
  const inner = new MessageChannel();
  const c = vm.createContext({});
  const events = out.events = [];
  b.on("close", () => events.push("original closed"));
  c.p = moveMessagePortToContext(b,c);
  a.postMessage({inner:inner.port1},[inner.port1]);
  c.msg = receiveMessageOnPort(c.p).message;
  out.shape = vm.runInContext("[msg instanceof Object, msg.inner instanceof Object, typeof msg.inner.on, msg.inner.hasRef()]", c);
  vm.runInContext("p.postMessage(msg, { transfer: [msg.inner] })", c);
  const back = receiveMessageOnPort(a).message.inner;
  back.postMessage("ok");
  out.back = receiveMessageOnPort(inner.port2).message;
  const next = moveMessagePortToContext(c.p, vm.createContext({}));
  const original = structuredClone(next, {transfer:[next]});
  a.postMessage("moved twice");
  out.again = receiveMessageOnPort(original).message;
  c.msg.inner.close(); c.p.close(); next.close();
  back.close();
  original.close();
  inner.port2.close();
  a.close();
  await new Promise(setImmediate);
}
stage("closed transfer");
out.detached = [];
for (const move of [true,false]) {
  const { port1, port2 } = new MessageChannel();
  const next = move ? structuredClone(port1,{transfer:[port1]}) : port1.close();
  const buffer = new ArrayBuffer(8);
  port1.postMessage(buffer, [buffer]);
  try { port1.postMessage(() => {}); } catch (error) {
    out.detached.push([buffer.detached, error.name, receiveMessageOnPort(port2) === undefined]);
  }
  next?.close();
  port2.close();
}
stage("aborted bootstrap");
const child = new MessageChannel();
const closed = new Promise(resolve => child.port1.once("close", resolve));
child.port1.ref();
const w = new Worker("require('worker_threads').parentPort.on('message', () => {});", {eval:true, workerData:child.port2, transferList:[child.port2]});
await w.terminate();
await closed;
out.bootstrap = child.port1.hasRef();
return out;
"#,
        30,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(
        actual,
        json!({
            "droppedRef": false, "events": [], "shape": [true, true, "undefined", true],
            "back": "ok", "again": "moved twice",
            "detached": [[true, "DataCloneError", true], [true, "DataCloneError", true]],
            "bootstrap": false
        })
    );
}

#[tokio::test]
async fn out_of_bounds_views_do_not_detach_buffers() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const out = [];
for (const View of [DataView, Uint16Array]) {
  for (const length of [undefined, 1]) {
    const first = new ArrayBuffer(4);
    const buffer = new ArrayBuffer(8, { maxByteLength: 16 });
    const view = new View(buffer, 4, length);
    buffer.resize(1);
    try {
      structuredClone(view, { transfer: [first, buffer] });
    } catch (error) {
      out.push([error.name, error.message, first.detached, buffer.detached]);
    }
  }
}
return out;
"#,
        30,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(
        actual,
        json!([
            ["DataCloneError", "#<DataView> could not be cloned.", false, false],
            ["DataCloneError", "#<DataView> could not be cloned.", false, false],
            ["DataCloneError", "[object Object] could not be cloned.", false, false],
            ["DataCloneError", "[object Object] could not be cloned.", false, false]
        ])
    );
}
