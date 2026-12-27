// MessagePort, MessageChannel, and BroadcastChannel over native endpoints that any runtime
// thread can post to. Messages use the structured clone format of the v8 serializer, and a
// SharedArrayBuffer travels as a reference to memory that both threads then share. The
// serializer loads with the first message sent, the deserializer with the first one received,
// and the web events with the first Event a port makes: `require("worker_threads")` alone loads
// none of them.
const { codeError, invalidArgType, missingArgs } = require("internal/errors");
const { EventTarget } = require("internal/event_target");
const { NodeEventTarget, defineEventHandler, kHybridDispatch, kCreateEvent, kNewListener, kRemoveListener } =
  require("internal/worker_port_events");
const nativeWorker = native.worker;

const kCreate = Symbol("kCreate");
const kEndpoint = Symbol("kEndpoint");
const kOnMessage = Symbol("kOnMessage");
const kOnClose = Symbol("kOnClose");
const kReceiving = Symbol.for("nodejs.internal.kCurrentlyReceivingPorts");
const { endpoints, untransferable, serialize, deserialize, domException } = require("internal/worker_clone");
const createPort = (id) => new MessagePort(kCreate, id);

const registry = new Map();
nativeWorker.setDispatcher((id, envelope) => {
  const endpoint = registry.get(id);
  if (envelope === undefined) endpoint?.peerClosed();
  else endpoint?.deliver(envelope);
});

function structuredClone(value, options) {
  if (arguments.length === 0) throw new TypeError("The \"value\" argument must be specified");
  if (options !== undefined && (options === null || typeof options !== "object")) {
    throw invalidArgType("options", "of type object", options);
  }
  const envelope = serialize(value, options);
  // Node gives the clone a new SharedArrayBuffer object over the same memory.
  envelope.shared = envelope.shared.map((shared) => nativeWorker.cloneShared(shared));
  return deserialize(envelope, createPort).value;
}

let MessageEvent;
let MessagePortCloseEvent;
function defineEvents() {
  const { Event } = require("internal/web");
  MessageEvent = class MessageEvent extends Event {
    constructor(type, init = {}) {
      super(type, init);
      this.data = init.data;
      this.origin = init.origin ?? "";
      this.lastEventId = init.lastEventId ?? "";
      this.source = init.source ?? null;
      this.ports = Object.freeze([...(init.ports || [])]);
    }
  };
  MessagePortCloseEvent = class MessagePortCloseEvent extends Event {
    constructor() {
      super("close");
    }
  };
}
const messageEvent = (type, init) => {
  if (MessageEvent === undefined) defineEvents();
  return new MessageEvent(type, init);
};

// One native endpoint and its delivery state. `owner[kOnMessage]` gets each message once the
// endpoint is started; a referenced, open endpoint keeps the event loop alive.
class Endpoint {
  constructor(id, owner, referenced, realm) {
    this.realm = realm;
    this.id = id;
    this.owner = owner;
    this.closed = false;
    this.started = false;
    this.referenced = referenced;
    this.busy = false;
    registry.set(id, this);
    nativeWorker.attach(id);
    this.updateRef();
  }
  updateRef() {
    const busy = !this.closed && this.referenced;
    if (busy !== this.busy) nativeWorker.busy((this.busy = busy));
  }
  setRef(referenced) {
    this.referenced = referenced;
    this.updateRef();
  }
  start() {
    if (this.started || this.closed) return;
    this.started = true;
    nativeWorker.listen(this.id, true);
  }
  stop() {
    if (!this.started || this.closed) return;
    this.started = false;
    nativeWorker.listen(this.id, false);
  }
  post(port, args) {
    if (args.length === 0) {
      throw codeError(TypeError, "ERR_MISSING_ARGS", "Not enough arguments to MessagePort.postMessage");
    }
    const { data, buffers, ports, shared } = serialize(args[0], args[1], port);
    // Serialize even when detached, but never post on a port that now belongs to someone else.
    if (nativeWorker.post(this.closed || this.closing ? 0 : this.id, data, buffers, ports, shared)) {
      process.nextTick(() => process.emitWarning("The target port was posted to itself, and the communication channel was lost"));
    }
  }
  decode(envelope) {
    const message = deserialize(envelope, this.realm?.createPort ?? createPort);
    if (this.realm) message.value = this.realm.copy(message.value);
    return message;
  }
  deliver(envelope) {
    let message;
    try {
      message = this.decode(envelope);
    } catch (error) {
      this.owner[kOnMessage](error, undefined, "messageerror");
      return;
    }
    this.owner[kOnMessage](message.value, message.ports, "message");
  }
  peerClosed() {
    if (this.close()) this.owner[kOnClose]?.();
  }
  close() {
    if (this.closed) return false;
    this.closed = true;
    registry.delete(this.id);
    nativeWorker.close(this.id);
    this.updateRef();
    return true;
  }
  detach(transfer) {
    this.closed = true;
    if (transfer && this.owner[kOnClose]) nativeWorker.onClose(() => this.owner[kOnClose]());
    registry.delete(this.id);
    nativeWorker.detach(this.id);
    this.updateRef();
  }
}

const noop = () => {};

// Node's MessagePort: a NodeEventTarget. `on('message')` listeners get the value, and
// `addEventListener('message')` ones a MessageEvent; the first message listener starts the port.
class MessagePort extends NodeEventTarget {
  constructor(token, id) {
    if (token !== kCreate) throw codeError(TypeError, "ERR_CONSTRUCT_CALL_INVALID", "Constructor cannot be called");
    super();
    endpoints.set(this, new Endpoint(id, this, false));
    this[kReceiving] = undefined;
    // Node's setupPortReferencing leaves these two listeners on every port.
    this.on("newListener", noop);
    this.on("removeListener", noop);
  }
  postMessage(value, transferList) {
    const endpoint = endpoints.get(this);
    if (endpoint === undefined) throw new TypeError("Illegal invocation");
    endpoint.post(this, arguments);
  }
  start() {
    endpoints.get(this).start();
  }
  close() {
    if (endpoints.get(this).close()) nativeWorker.onClose(() => this[kOnClose]());
  }
  ref() {
    endpoints.get(this).setRef(true);
  }
  unref() {
    endpoints.get(this).setRef(false);
  }
  hasRef() {
    const endpoint = endpoints.get(this);
    return !endpoint.closed && endpoint.referenced;
  }
  [kNewListener](size, type, listener) {
    if (type === "message" && size === 1) {
      this.ref();
      this.start();
    }
    super[kNewListener](size, type, listener);
  }
  [kRemoveListener](size, type, listener) {
    if (type === "message" && size === 0) {
      this.unref();
      endpoints.get(this).stop();
    }
    super[kRemoveListener](size, type, listener);
  }
  [kCreateEvent](value, type) {
    if (type !== "message" && type !== "messageerror") return super[kCreateEvent](value, type);
    const ports = this[kReceiving];
    this[kReceiving] = undefined;
    return messageEvent(type, { data: value, ports });
  }
  [kOnMessage](value, ports, type) {
    this[kReceiving] = ports;
    try {
      this[kHybridDispatch](value, type, undefined);
    } finally {
      this[kReceiving] = undefined;
    }
  }
  [kOnClose]() {
    process.nextTick(() => {
      // An Event reads `performance` for its timeStamp; with no listener nobody would see it.
      if (NodeEventTarget.prototype.listenerCount.call(this, "close") > 0) {
        if (MessagePortCloseEvent === undefined) defineEvents();
        this.dispatchEvent(new MessagePortCloseEvent());
      }
    });
  }
}
// Node's MessagePort is a native constructor with no parameters and no tag of its own.
Object.defineProperty(MessagePort, "length", { value: 0 });
defineEventHandler(MessagePort.prototype, "message");
defineEventHandler(MessagePort.prototype, "messageerror");

class MessageChannel {
  constructor() {
    const [first, second] = nativeWorker.channel();
    this.port1 = new MessagePort(kCreate, first);
    this.port2 = new MessagePort(kCreate, second);
  }
}

// Node's BroadcastChannel is a plain EventTarget, referenced until it is closed or unref'd.
let handlersOf;
class BroadcastChannel extends EventTarget {
  #name;
  #handlers = {};
  constructor(name) {
    if (arguments.length === 0) throw missingArgs("name");
    super();
    this.#name = `${name}`;
    this[kEndpoint] = new Endpoint(nativeWorker.join(this.#name), this, true);
    this[kEndpoint].start();
  }
  get name() {
    return this.#name;
  }
  close() {
    this[kEndpoint].close();
  }
  postMessage(message) {
    if (arguments.length === 0) throw missingArgs("message");
    const endpoint = this[kEndpoint];
    if (endpoint.closed) throw domException("BroadcastChannel is closed.", "InvalidStateError");
    const envelope = serialize(message);
    nativeWorker.broadcast(endpoint.id, envelope.data, envelope.shared);
  }
  ref() {
    this[kEndpoint].setRef(true);
    return this;
  }
  unref() {
    this[kEndpoint].setRef(false);
    return this;
  }
  [kOnMessage](value, ports, type) {
    this.dispatchEvent(messageEvent(type, { data: value }));
  }
  static {
    handlersOf = (channel) => channel.#handlers;
  }
}
// Event handler properties keep the place in the listener list where they were first set.
for (const type of ["message", "messageerror"]) {
  Object.defineProperty(BroadcastChannel.prototype, `on${type}`, {
    configurable: true,
    enumerable: true,
    get() {
      return handlersOf(this)[type]?.handler ?? null;
    },
    set(handler) {
      const handlers = handlersOf(this);
      if (!handlers[type]) {
        const wrapped = function (event) {
          if (typeof wrapped.handler === "function") return wrapped.handler.call(this, event);
        };
        handlers[type] = wrapped;
        this.addEventListener(type, wrapped);
      }
      handlers[type].handler = typeof handler === "function" ? handler : null;
    },
  });
}

function receiveMessageOnPort(port) {
  const endpoint = endpoints.get(port) ?? port?.[kEndpoint];
  if (!endpoint) throw invalidArgType("port", "an instance of MessagePort", port);
  if (endpoint.closed) return undefined;
  const envelope = nativeWorker.receive(endpoint.id);
  return envelope ? { message: endpoint.decode(envelope).value } : undefined;
}

// A worker can exit while the rest of its last batch is waiting for the next turn.
function drain(port) {
  const endpoint = endpoints.get(port);
  while (!endpoint.closed) {
    const envelope = nativeWorker.receive(endpoint.id);
    if (!envelope) break;
    endpoint.deliver(envelope);
  }
}

function markAsUntransferable(object) {
  if ((typeof object === "object" && object !== null) || typeof object === "function") untransferable.add(object);
}

function isMarkedAsUntransferable(object) {
  return (typeof object === "object" && object !== null) || typeof object === "function" ? untransferable.has(object) : false;
}

function moveMessagePortToContext(port, contextifiedSandbox) {
  const endpoint = endpoints.get(port);
  if (!endpoint) throw codeError(TypeError, "ERR_INVALID_ARG_TYPE", 'The "port" argument must be a MessagePort instance');
  if (endpoint.closed || endpoint.closing) throw codeError(Error, "ERR_CLOSED_MESSAGE_PORT", "Cannot send data on closed MessagePort");
  if (contextifiedSandbox === null || typeof contextifiedSandbox !== "object" || !require("vm").isContext(contextifiedSandbox)) {
    throw codeError(TypeError, "ERR_INVALID_ARG_TYPE", "Invalid context argument");
  }
  endpoint.detach(false);
  return require("internal/worker_port_context").move(contextifiedSandbox, endpoint.id, { Endpoint, kOnMessage });
}

module.exports = {
  MessagePort,
  MessageChannel,
  BroadcastChannel,
  get MessageEvent() {
    if (MessageEvent === undefined) defineEvents();
    return MessageEvent;
  },
  structuredClone,
  drain,
  receiveMessageOnPort,
  waitForReply(port) {
    const endpoint = endpoints.get(port);
    const envelope = nativeWorker.waitForReply(endpoint.id);
    return envelope && endpoint.decode(envelope).value;
  },
  markAsUntransferable,
  isMarkedAsUntransferable,
  moveMessagePortToContext,
  createPort,
};
