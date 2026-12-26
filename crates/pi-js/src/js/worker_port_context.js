// moveMessagePortToContext: the port's endpoint moves to a new object made in the vm context,
// shaped like Node's per-context MessagePort (postMessage and start, over close, hasRef, ref,
// and unref). Messages go to its `onmessage` as a plain event object of that context, and their
// values are rebuilt from that context's constructors.
const vm = require("vm");
const { endpoints } = require("internal/worker_clone");

const FACTORY = `(function (bridge) {
  "use strict";
  const method = (target, name, fn) =>
    Object.defineProperty(target, name, { value: fn, enumerable: true, writable: true, configurable: true });
  const constructor = (target, fn) => {
    Object.defineProperty(target, "constructor", { value: fn, writable: true, configurable: true });
    fn.prototype = target;
  };
  const wrap = Object.create(Object.create(Object.prototype));
  method(wrap, "close", function close() { bridge.close(this); });
  method(wrap, "hasRef", function hasRef() { return bridge.hasRef(this); });
  method(wrap, "ref", function ref() { bridge.ref(this, true); });
  method(wrap, "unref", function unref() { bridge.ref(this, false); });
  constructor(wrap, function HandleWrap() { throw new TypeError("Illegal constructor"); });
  const port = Object.create(wrap);
  method(port, "postMessage", function postMessage() { bridge.post(this, arguments); });
  method(port, "start", function start() { bridge.start(this); });
  constructor(port, function MessagePort() { throw new TypeError("Illegal constructor"); });
  class MessageEvent {
    constructor(data, target, type, ports) {
      this.data = data;
      this.target = target;
      this.type = type;
      this.ports = ports;
    }
  }
  const tag = (value) => Object.prototype.toString.call(value).slice(8, -1);
  function copy(value, seen) {
    if (value === null || (typeof value !== "object" && typeof value !== "function")) return value;
    if (seen.has(value)) return seen.get(value);
    let out;
    const kind = tag(value);
    if (Array.isArray(value)) {
      out = [];
      seen.set(value, out);
      for (const key of Object.keys(value)) out[key] = copy(value[key], seen);
      return out;
    }
    switch (kind) {
      case "Object":
        if (Object.getPrototypeOf(value) !== bridge.objectPrototype) return value;
        out = {};
        seen.set(value, out);
        for (const key of Object.keys(value)) out[key] = copy(value[key], seen);
        return out;
      case "Date": out = new Date(value.getTime()); break;
      case "RegExp": out = new RegExp(value.source, value.flags); break;
      case "Number": case "String": case "Boolean": case "BigInt": out = Object(value.valueOf()); break;
      // The deserializer already created private wrappers. Keep their backing stores and view modes.
      case "ArrayBuffer": case "SharedArrayBuffer":
        out = Object.setPrototypeOf(value, globalThis[kind].prototype);
        break;
      case "Map":
        out = new Map();
        seen.set(value, out);
        for (const [key, item] of value) out.set(copy(key, seen), copy(item, seen));
        return out;
      case "Set":
        out = new Set();
        seen.set(value, out);
        for (const item of value) out.add(copy(item, seen));
        return out;
      case "Error": {
        const Ctor = globalThis[value.name] && globalThis[value.name].prototype instanceof Error ? globalThis[value.name] : Error;
        out = Object.create(Ctor.prototype);
        for (const key of Object.getOwnPropertyNames(value)) {
          Object.defineProperty(out, key, { ...Object.getOwnPropertyDescriptor(value, key) });
        }
        break;
      }
      default:
        if (ArrayBuffer.isView(value)) {
          copy(value.buffer, seen);
          out = Object.setPrototypeOf(value, globalThis[kind].prototype);
          break;
        }
        return value;
    }
    seen.set(value, out);
    return out;
  }
  return {
    create: () => Object.create(port),
    copy: (value) => copy(value, new Map()),
    deliver(target, value, ports, type) {
      const event = new MessageEvent(value, target, type, Array.from(ports || []));
      const handler = type === "message" ? target.onmessage : target.onmessageerror;
      if (typeof handler === "function") handler.call(target, event);
    },
  };
})`;

const realms = new WeakMap();

function endpointOf(port) {
  const endpoint = endpoints.get(port);
  if (endpoint === undefined) throw new TypeError("Illegal invocation");
  return endpoint;
}

function move(sandbox, id, { Endpoint, kOnMessage }) {
  let realm = realms.get(sandbox);
  if (realm === undefined) {
    const bridge = {
      objectPrototype: Object.prototype,
      post: (port, args) => endpointOf(port).post(port, args),
      start(port) {
        const endpoint = endpointOf(port);
        if (!endpoint.closing) endpoint.start();
      },
      // Like Node's handle, the port stops delivering at once but closes, and tells its peer,
      // only after this turn of the loop; it stays referenced until then and is gone afterwards.
      close(port) {
        const endpoint = endpointOf(port);
        if (endpoint.closed || endpoint.closing) return;
        endpoint.closing = true;
        endpoint.stop();
        native.worker.onClose(() => {
          endpoint.close();
          endpoint.gone = true;
        });
      },
      hasRef(port) {
        const endpoint = endpointOf(port);
        return endpoint.gone ? undefined : endpoint.referenced;
      },
      ref: (port, referenced) => endpointOf(port).setRef(referenced),
    };
    realm = vm.runInContext(FACTORY, sandbox)(bridge);
    realm.createPort = (portId) => {
      const port = realm.create();
      const owner = {
        [kOnMessage](value, ports, type) {
          realm.deliver(port, value, ports, type);
        },
      };
      endpoints.set(port, new Endpoint(portId, owner, true, realm));
      return port;
    };
    realms.set(sandbox, realm);
  }
  return realm.createPort(id);
}

module.exports = { move };
