//! MessagePort as Node's NodeEventTarget, and ports moved into vm contexts.

use crate::common;

use common::*;
use serde_json::json;

/// EventEmitter methods and DOM events on one port, as in Node's internal/worker/io.js.
#[tokio::test]
async fn message_ports_are_node_event_targets() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    // Expected output from Node 22.22.2.
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { MessageChannel, MessagePort, BroadcastChannel, receiveMessageOnPort } = require("worker_threads");
const out = {};
const { port1, port2 } = new MessageChannel();
out.instanceofEventTarget = port1 instanceof EventTarget;
out.protoChain = [];
for (let proto = Object.getPrototypeOf(port1); proto; proto = Object.getPrototypeOf(proto)) {
  out.protoChain.push(`${proto.constructor.name}:${Object.getOwnPropertyNames(proto).filter((key) => key !== "constructor").sort().join(",")}`);
}
out.ownKeys = Reflect.ownKeys(port1).filter((key) => typeof key === "string");
out.tag = Object.prototype.toString.call(port1);
out.eventNames0 = port1.eventNames();
out.counts0 = [port1.listenerCount("message"), port1.listenerCount("newListener"), port1.getMaxListeners()];
out.refs0 = [port1.hasRef(), port2.hasRef()];
const log = [];
const describe = (value) => (value instanceof Event ? `${value.constructor.name}:${value.type}` : value);
const nodeStyle = function (value, extra) { log.push(["node", describe(value), extra, this === port1]); };
const dom = function (event) {
  log.push(["dom", event.constructor.name, event.type, event.data, event.target === port1, event.currentTarget === port1, this === port1, Array.isArray(event.ports), event.eventPhase]);
};
out.onReturns = port1.on("message", nodeStyle) === port1;
out.refs1 = [port1.hasRef(), port2.hasRef()];
port1.addEventListener("message", dom);
port1.onmessage = (event) => log.push(["onmessage", event.data]);
out.eventNames1 = port1.eventNames();
out.count1 = port1.listenerCount("message");
out.emitReturns = [port1.emit("message", "manual"), port1.emit("nothing", 1)];
port1.once("custom", (value) => log.push(["custom", value]));
port1.addEventListener("custom", (event) => log.push(["custom dom", event.constructor.name, event.detail]));
port1.emit("custom", 5);
port1.emit("custom", 6);
out.dispatchReturns = port1.dispatchEvent(new Event("message"));
const errors = [];
try { port1.on(1, () => {}); } catch (error) { errors.push(error.code || error.message); }
try { port1.emit(1); } catch (error) { errors.push(`${error.code} ${error.message}`); }
try { MessagePort.prototype.postMessage.call({}, 1); } catch (error) { errors.push(`${error.name} ${error.message}`); }
try { port2.postMessage(); } catch (error) { errors.push(`${error.name} ${error.code} ${error.message}`); }
try { new MessagePort(); } catch (error) { errors.push(`${error.name} ${error.code} ${error.message}`); }
out.errors = errors;
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("port delivery");
const delivered = new Promise((resolve) => port1.once("message", resolve));
port2.postMessage({ a: 1 });
await delivered;
port1.off("message", nodeStyle);
out.count2 = port1.listenerCount("message");
port1.removeAllListeners("message");
out.count3 = [port1.listenerCount("message"), port1.onmessage === null, typeof port1.onmessage];
out.eventNames3 = port1.eventNames();
out.refs3 = port1.hasRef();
port2.postMessage("queued");
out.receive = [receiveMessageOnPort(port1), receiveMessageOnPort(port1)];
stage("port close");
const closed = new Promise((resolve) => {
  port1.on("close", (...args) => log.push(["close", args.length, args[0] === undefined]));
  port1.addEventListener("close", (event) => { log.push(["close dom", event.constructor.name, event.type]); resolve(); });
});
port2.close();
await closed;
out.log = log;
const channel = new BroadcastChannel("ports-test");
out.broadcast = [channel instanceof EventTarget, typeof channel.on, typeof channel.addEventListener, Object.getPrototypeOf(Object.getPrototypeOf(channel)).constructor.name, Object.prototype.toString.call(channel), channel.name];
channel.close();
out.port = [typeof MessagePort, MessagePort.name, MessagePort.length, Object.getPrototypeOf(MessagePort.prototype).constructor.name];
return out;
"#,
        30,
    )
    .await;
    assert_eq!(
        actual,
        json!({
            "instanceofEventTarget": true,
            "protoChain": [
                "MessagePort:close,hasRef,onmessage,onmessageerror,postMessage,ref,start,unref",
                "NodeEventTarget:addListener,emit,eventNames,getMaxListeners,listenerCount,off,on,once,removeAllListeners,removeListener,setMaxListeners",
                "EventTarget:addEventListener,dispatchEvent,removeEventListener",
                "Object:__defineGetter__,__defineSetter__,__lookupGetter__,__lookupSetter__,__proto__,hasOwnProperty,isPrototypeOf,propertyIsEnumerable,toLocaleString,toString,valueOf"
            ],
            "ownKeys": [],
            "tag": "[object EventTarget]",
            "eventNames0": ["newListener", "removeListener"],
            "counts0": [0, 1, 10],
            "refs0": [false, false],
            "onReturns": true,
            "refs1": [true, false],
            "eventNames1": ["newListener", "removeListener", "message"],
            "count1": 3,
            "emitReturns": [true, false],
            "dispatchReturns": true,
            "errors": [
                "ERR_INVALID_ARG_TYPE The \"type\" argument must be of type string. Received type number (1)",
                "TypeError Illegal invocation",
                "TypeError ERR_MISSING_ARGS Not enough arguments to MessagePort.postMessage",
                "TypeError ERR_CONSTRUCT_CALL_INVALID Constructor cannot be called"
            ],
            "count2": 2,
            "count3": [0, false, "function"],
            "eventNames3": ["newListener", "removeListener", "custom", "1"],
            "refs3": true,
            "receive": [{"message": "queued"}, null],
            "log": [
                ["node", "manual", null, true],
                ["dom", "MessageEvent", "message", "manual", true, true, true, true, 2],
                ["onmessage", "manual"],
                ["custom", 5],
                ["custom dom", "CustomEvent", 5],
                ["custom dom", "CustomEvent", 6],
                ["node", "Event:message", null, true],
                ["dom", "Event", "message", null, true, true, true, false, 2],
                ["onmessage", null],
                ["node", {"a": 1}, null, true],
                ["dom", "MessageEvent", "message", {"a": 1}, true, true, true, true, 2],
                ["onmessage", {"a": 1}],
                ["close", 1, false],
                ["close dom", "MessagePortCloseEvent", "close"]
            ],
            "broadcast": [true, "undefined", "function", "EventTarget", "[object EventTarget]", "ports-test"],
            "port": ["function", "MessagePort", 0, "NodeEventTarget"]
        })
    );
}

/// A moved port lives in the context's realm and the original port is detached.
#[tokio::test]
async fn move_message_port_to_context_like_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    // Expected output from Node 22.22.2.
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const vm = require("vm");
const { MessageChannel, moveMessagePortToContext } = require("worker_threads");
const out = {};
const { port1, port2 } = new MessageChannel();
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("move port");
const context = vm.createContext({});
const moved = moveMessagePortToContext(port2, context);
const proto = Object.getPrototypeOf(moved);
const base = Object.getPrototypeOf(proto);
const describe = (object, key) => {
  const descriptor = Object.getOwnPropertyDescriptor(object, key);
  return descriptor && [descriptor.enumerable, descriptor.writable, descriptor.configurable, typeof descriptor.value];
};
out.shape = {
  own: Object.getOwnPropertyNames(moved),
  protoKeys: Object.getOwnPropertyNames(proto),
  baseKeys: Object.getOwnPropertyNames(base),
  postMessage: describe(proto, "postMessage"),
  constructor: describe(proto, "constructor"),
  names: [proto.constructor.name, base.constructor.name],
  close: describe(base, "close"),
  hasRef: moved.hasRef(),
  onmessage: "onmessage" in moved,
  tag: Object.prototype.toString.call(moved),
  lengths: [proto.postMessage.length, proto.start.length, base.close.length],
  realm: [Object.getPrototypeOf(base) === vm.runInContext("Object.prototype", context), Object.getPrototypeOf(base) === Object.prototype],
  contextHasMessagePort: vm.runInContext("typeof MessagePort", context),
  sameObject: moved === port2,
};
const attempts = [];
for (const [label, action] of [
  ["old post", () => port2.postMessage(1)],
  ["old close", () => port2.close()],
  ["move again", () => moveMessagePortToContext(port2, context)],
  ["not a port", () => moveMessagePortToContext({}, context)],
  ["not a context", () => moveMessagePortToContext(port1, {})],
]) {
  try {
    action();
    attempts.push([label, "ok"]);
  } catch (error) {
    attempts.push([label, error.name, error.code, error.message]);
  }
}
out.attempts = attempts;
const log = [];
context.moved = moved;
context.log = (...args) => log.push(args);
vm.runInContext(`moved.onmessage = function (event) {
  log("context got", JSON.stringify(event.data), Object.keys(event), event.target === moved, event.type, Array.isArray(event.ports), this === moved,
    Object.getPrototypeOf(event) === Object.prototype, Object.getPrototypeOf(event).constructor.name, Object.getPrototypeOf(event.data) === Object.prototype,
    event.data.list instanceof Array, event.data.when instanceof Date);
  moved.postMessage({ back: event.data.n + 1 });
  moved.close();
};
moved.start();`, context);
const reply = new Promise((resolve) => port1.once("message", resolve));
const closed = new Promise((resolve) => port1.once("close", resolve));
port1.postMessage({ n: 1, list: [1, 2], when: new Date(0) });
stage("context reply");
out.reply = await reply;
await closed;
stage("context closed");
out.log = log;
out.afterClose = moved.hasRef();
return out;
"#,
        30,
    )
    .await;
    assert_eq!(
        actual,
        json!({
            "shape": {
                "own": [],
                "protoKeys": ["postMessage", "start", "constructor"],
                "baseKeys": ["close", "hasRef", "ref", "unref", "constructor"],
                "postMessage": [true, true, true, "function"],
                "constructor": [false, true, true, "function"],
                "names": ["MessagePort", "HandleWrap"],
                "close": [true, true, true, "function"],
                "hasRef": true,
                "onmessage": false,
                "tag": "[object Object]",
                "lengths": [0, 0, 0],
                "realm": [false, false],
                "contextHasMessagePort": "undefined",
                "sameObject": false
            },
            "attempts": [
                ["old post", "ok"],
                ["old close", "ok"],
                ["move again", "Error", "ERR_CLOSED_MESSAGE_PORT", "Cannot send data on closed MessagePort"],
                [
                    "not a port", "TypeError", "ERR_INVALID_ARG_TYPE",
                    "The \"port\" argument must be a MessagePort instance"
                ],
                ["not a context", "TypeError", "ERR_INVALID_ARG_TYPE", "Invalid context argument"]
            ],
            "reply": {"back": 2},
            "log": [
                [
                    "context got",
                    "{\"n\":1,\"list\":[1,2],\"when\":\"1970-01-01T00:00:00.000Z\"}",
                    ["data", "target", "type", "ports"],
                    true,
                    "message",
                    true,
                    true,
                    false,
                    "MessageEvent",
                    true,
                    true,
                    true
                ]
            ]
        })
    );
}
