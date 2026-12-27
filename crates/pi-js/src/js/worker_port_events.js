// Node's NodeEventTarget (internal/event_target.js), the base of MessagePort: an EventTarget
// with the EventEmitter methods. One listener list per type holds both kinds in the order they
// were added; `on` listeners get the emitted value, the others an Event made only when needed.
// Until a port makes or gets an Event, internal/web stays unloaded.
const { EventTarget, kStop } = require("internal/event_target");
const { invalidArgType, missingArgs, outOfRange, validate } = require("internal/errors");
let web;
const lazyWeb = () => (web ??= require("internal/web"));

const kEvents = Symbol("kEvents");
const kHandlers = Symbol("kHandlers");
const kMaxListeners = Symbol("events.maxEventTargetListeners");
const kWarned = Symbol("events.maxEventTargetListenersWarned");
const kNewListener = Symbol("kNewListener");
const kRemoveListener = Symbol("kRemoveListener");
const kCreateEvent = Symbol("kCreateEvent");
const kHybridDispatch = Symbol("kHybridDispatch");
const kNodeStyle = Symbol("kIsNodeStyleListener");
// The web Event marks stopImmediatePropagation with kStop (2) on the event itself.
const stopped = (event) => event[kStop] === 2;

function emitUncaught(error) {
  process.nextTick(() => {
    throw error;
  });
}

class Listener {
  constructor(previous, listener, once, capture, nodeStyle) {
    this.next = undefined;
    this.previous = previous;
    previous.next = this;
    this.listener = listener;
    this.once = once;
    this.capture = capture;
    this.nodeStyle = nodeStyle;
    this.removed = false;
  }
  same(listener, capture) {
    return this.listener === listener && this.capture === capture;
  }
  remove() {
    if (this.previous !== undefined) this.previous.next = this.next;
    if (this.next !== undefined) this.next.previous = this.previous;
    this.removed = true;
  }
}

function validListener(listener) {
  if (typeof listener === "function" || typeof listener?.handleEvent === "function") return true;
  if (listener === null || listener === undefined) return false;
  if (typeof listener === "object") return true;
  throw invalidArgType("listener", "an instance of EventListener", listener);
}

function listenerOptions(options) {
  if (typeof options === "boolean") return { capture: options };
  if (options === null || options === undefined) return {};
  if (typeof options !== "object" && typeof options !== "function") throw invalidArgType("options", "of type object", options);
  return options;
}

// Node's validateNumber.
function validateNumber(value, name, min) {
  if (typeof value !== "number") throw invalidArgType(name, "of type number", value);
  if (value < min || Number.isNaN(value)) throw outOfRange(name, `>= ${min}`, value);
}

class NodeEventTarget extends EventTarget {
  static defaultMaxListeners = 10;
  constructor() {
    super();
    this[kEvents] = new Map();
    this[kMaxListeners] = NodeEventTarget.defaultMaxListeners;
    this[kWarned] = false;
    this[kHandlers] = new Map();
  }
  addEventListener(type, listener, options) {
    if (arguments.length < 2) throw missingArgs("type", "listener");
    const { once, capture, signal, [kNodeStyle]: nodeStyle } = listenerOptions(options);
    if (!validListener(listener)) {
      const warning = new Error(`addEventListener called with ${listener} which has no effect.`);
      warning.name = "AddEventListenerArgumentTypeWarning";
      warning.target = this;
      warning.type = type;
      process.emitWarning(warning);
      return;
    }
    type = String(type);
    if (signal) {
      if (signal.aborted) return;
      signal.addEventListener("abort", () => this.removeEventListener(type, listener, options), { once: true });
    }
    let root = this[kEvents].get(type);
    if (root === undefined) {
      root = { size: 1, next: undefined };
      new Listener(root, listener, !!once, !!capture, !!nodeStyle);
      this[kNewListener](root.size, type, listener);
      this[kEvents].set(type, root);
      return;
    }
    let handler = root.next;
    let previous = root;
    while (handler !== undefined && !handler.same(listener, !!capture)) {
      previous = handler;
      handler = handler.next;
    }
    if (handler !== undefined) return;
    new Listener(previous, listener, !!once, !!capture, !!nodeStyle);
    root.size++;
    this[kNewListener](root.size, type, listener);
  }
  removeEventListener(type, listener, options) {
    if (arguments.length < 2) throw missingArgs("type", "listener");
    if (!validListener(listener)) return;
    type = String(type);
    const capture = options === true || options?.capture === true;
    const root = this[kEvents].get(type);
    if (root === undefined || root.next === undefined) return;
    for (let handler = root.next; handler !== undefined; handler = handler.next) {
      if (handler.same(listener, capture)) {
        handler.remove();
        root.size--;
        if (root.size === 0) this[kEvents].delete(type);
        this[kRemoveListener](root.size, type, listener);
        return;
      }
    }
  }
  dispatchEvent(event) {
    if (!(event instanceof lazyWeb().Event)) throw invalidArgType("event", "an instance of Event", event);
    this[kHybridDispatch](event, event.type, event);
    return !event.defaultPrevented;
  }
  [kNewListener](size, type) {
    const max = this[kMaxListeners];
    if (max > 0 && size > max && !this[kWarned]) {
      this[kWarned] = true;
      const name = this.constructor?.name ?? "EventTarget";
      const warning = new Error(`Possible EventTarget memory leak detected. ${size} ${type} listeners added to ` +
        `${name}. MaxListeners is ${max}. Use events.setMaxListeners() to increase limit`);
      Object.assign(warning, { name: "MaxListenersExceededWarning", target: this, type, count: size });
      process.emitWarning(warning);
    }
  }
  [kRemoveListener]() {}
  [kCreateEvent](value, type) {
    return new (lazyWeb().CustomEvent)(type, { detail: value });
  }
  // Call every listener of `type`: `on` listeners with `value`, the others with `event`.
  // The Event is made and begun only when a listener needs it; messages to `on` listeners skip it.
  [kHybridDispatch](value, type, event) {
    const root = this[kEvents].get(type);
    if (root === undefined || root.next === undefined) return;
    if (event !== undefined) lazyWeb().Event.begin(event, this);
    try {
      for (let handler = root.next; handler !== undefined; ) {
        const next = handler.next;
        if (event !== undefined && stopped(event)) break;
        if (!handler.removed) {
          if (handler.once) {
            handler.remove();
            root.size--;
            this[kRemoveListener](root.size, type, handler.listener);
          }
          let arg = value;
          if (!handler.nodeStyle) {
            if (event === undefined) {
              event = this[kCreateEvent](value, type);
              lazyWeb().Event.begin(event, this);
            }
            arg = event;
          }
          try {
            const listener = handler.listener;
            const result = typeof listener === "function" ? listener.call(this, arg) : listener.handleEvent(arg);
            if (result !== undefined && result !== null && typeof result.then === "function") result.then(undefined, emitUncaught);
          } catch (error) {
            emitUncaught(error);
          }
        }
        handler = next;
      }
    } finally {
      if (event !== undefined) lazyWeb().Event.end(event);
    }
  }
  setMaxListeners(n) {
    validateNumber(n, "setMaxListeners", 0);
    this[kMaxListeners] = n;
    this[kWarned] = false;
  }
  getMaxListeners() {
    return this[kMaxListeners];
  }
  eventNames() {
    return Array.from(this[kEvents].keys());
  }
  listenerCount(type) {
    const root = this[kEvents].get(String(type));
    return root !== undefined ? root.size : 0;
  }
  off(type, listener, options) {
    this.removeEventListener(type, listener, options);
    return this;
  }
  removeListener(type, listener, options) {
    this.removeEventListener(type, listener, options);
    return this;
  }
  on(type, listener) {
    this.addEventListener(type, listener, { [kNodeStyle]: true });
    return this;
  }
  addListener(type, listener) {
    this.addEventListener(type, listener, { [kNodeStyle]: true });
    return this;
  }
  emit(type, arg) {
    validate.string(type, "type");
    const hadListeners = this.listenerCount(type) > 0;
    this[kHybridDispatch](arg, type);
    return hadListeners;
  }
  once(type, listener) {
    this.addEventListener(type, listener, { once: true, [kNodeStyle]: true });
    return this;
  }
  removeAllListeners(type) {
    if (type !== undefined) this[kEvents].delete(String(type));
    else this[kEvents].clear();
    return this;
  }
}
for (const name of ["setMaxListeners", "getMaxListeners", "eventNames", "listenerCount", "off", "removeListener", "on",
  "addListener", "emit", "once", "removeAllListeners"]) {
  Object.defineProperty(NodeEventTarget.prototype, name, { enumerable: true });
}
// As in Node, the three EventTarget methods live only on EventTarget.prototype; they take the
// hybrid path for a NodeEventTarget.
for (const name of ["addEventListener", "removeEventListener", "dispatchEvent"]) {
  const hybrid = NodeEventTarget.prototype[name];
  const original = EventTarget.prototype[name];
  delete NodeEventTarget.prototype[name];
  const method = {
    [name](...args) {
      return Reflect.apply(this?.[kEvents] !== undefined ? hybrid : original, this, args);
    },
  }[name];
  Object.defineProperty(method, "length", { value: original.length });
  const { enumerable } = Object.getOwnPropertyDescriptor(EventTarget.prototype, name);
  Object.defineProperty(EventTarget.prototype, name, { value: method, writable: true, enumerable, configurable: true });
}

// `on<name>` handler properties, as Node's defineEventHandler: the handler keeps the place in
// the listener list where it was first set.
function defineEventHandler(prototype, name) {
  function get() {
    return this[kHandlers]?.get(name)?.handler ?? null;
  }
  function set(value) {
    let wrapped = this[kHandlers].get(name);
    if (wrapped) {
      const root = this[kEvents].get(name);
      if (typeof wrapped.handler === "function" && root) {
        root.size--;
        this[kRemoveListener](root.size, name, wrapped.handler);
      }
      wrapped.handler = value;
      if (typeof value === "function" && root) {
        root.size++;
        this[kNewListener](root.size, name, value);
      }
    } else {
      wrapped = function eventHandler(...args) {
        if (typeof wrapped.handler === "function") return Reflect.apply(wrapped.handler, this, args);
      };
      wrapped.handler = value;
      this.addEventListener(name, wrapped);
    }
    this[kHandlers].set(name, wrapped);
  }
  Object.defineProperty(get, "name", { value: `get on${name}` });
  Object.defineProperty(set, "name", { value: `set on${name}` });
  Object.defineProperty(prototype, `on${name}`, { get, set, configurable: true, enumerable: true });
}

module.exports = { NodeEventTarget, defineEventHandler, validateNumber, kHybridDispatch, kCreateEvent, kNewListener, kRemoveListener };
