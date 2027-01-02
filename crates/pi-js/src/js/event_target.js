// EventTarget, apart from the rest of internal/web: `performance` is one, and its first use
// (often performance.now()) should not load DOMException, AbortSignal, and the text codecs.
const kStop = Symbol("stop");
const kPassive = Symbol("passive");
// An internal listener option: stopImmediatePropagation() does not skip the listener, as in Node.
const kResistStopPropagation = Symbol("kResistStopPropagation");
const resistOnce = Object.freeze({ __proto__: null, once: true, [kResistStopPropagation]: true });
// Optional hooks of a subclass, called with the new listener count for the type.
const kNewListener = Symbol("kNewListener");
const kRemoveListener = Symbol("kRemoveListener");
let Event;
let errors;
const lazyErrors = () => (errors ??= require("internal/errors"));

// Node's validateEventListener: false for a null listener, which has no effect.
function validListener(listener) {
  if (typeof listener === "function" || typeof listener?.handleEvent === "function") return true;
  if (listener == null) return false;
  if (typeof listener === "object") return true;
  throw lazyErrors().invalidArgType("listener", "an instance of EventListener", listener);
}

function listenerOptions(options) {
  if (typeof options === "boolean") return { capture: options };
  if (options === null) return {};
  if (typeof options !== "object" && typeof options !== "function") throw lazyErrors().invalidArgType("options", "of type object", options);
  return options;
}

function reportListenerError(error) {
  queueMicrotask(() => {
    throw error;
  });
}

class EventTarget {
  #listeners = new Map();
  addEventListener(type, listener, options = {}) {
    if (arguments.length < 2) throw lazyErrors().missingArgs("type", "listener");
    options = listenerOptions(options);
    const { once = false, capture = false, passive = false, signal } = options;
    if (signal !== undefined && (signal === null || typeof signal !== "object" || !("aborted" in signal))) {
      throw lazyErrors().invalidArgType("options.signal", "an instance of AbortSignal", signal);
    }
    if (!validListener(listener)) return;
    if (signal && signal.aborted) return;
    type = String(type);
    const list = this.#listeners.get(type) || [];
    if (list.some((entry) => entry.listener === listener && entry.capture === !!capture)) return;
    const resist = !!options[kResistStopPropagation];
    const entry = { listener, capture: !!capture, once: !!once, passive: !!passive, resist, removed: false };
    list.push(entry);
    this.#listeners.set(type, list);
    if (signal) {
      // Removed with the listener, so a long-lived signal does not keep this target.
      entry.signal = signal;
      entry.onAbort = () => this.removeEventListener(type, listener, { capture: entry.capture });
      signal.addEventListener("abort", entry.onAbort, resistOnce);
    }
    this[kNewListener]?.(list.length, type);
  }
  removeEventListener(type, listener, options = {}) {
    if (arguments.length < 2) throw lazyErrors().missingArgs("type", "listener");
    if (!validListener(listener)) return;
    const capture = typeof options === "boolean" ? options : !!options?.capture;
    type = String(type);
    const list = this.#listeners.get(type);
    const index = list ? list.findIndex((entry) => entry.listener === listener && entry.capture === capture) : -1;
    if (index < 0) return;
    const [entry] = list.splice(index, 1);
    entry.removed = true;
    if (list.length === 0) this.#listeners.delete(type);
    entry.signal?.removeEventListener("abort", entry.onAbort);
    this[kRemoveListener]?.(list.length, type);
  }
  dispatchEvent(event) {
    Event ??= require("internal/web").Event;
    if (arguments.length < 1) throw lazyErrors().missingArgs("event");
    if (!(event instanceof Event)) throw lazyErrors().invalidArgType("event", "an instance of Event", event);
    Event.begin(event, this);
    try {
      const list = (this.#listeners.get(event.type) || []).slice();
      for (const entry of list) {
        if (entry.removed || (event[kStop] === 2 && !entry.resist)) continue;
        if (entry.once) this.removeEventListener(event.type, entry.listener, { capture: entry.capture });
        if (entry.passive) event[kPassive] = true;
        try {
          const { listener } = entry;
          const result = typeof listener === "function" ? listener.call(this, event) : listener.handleEvent && listener.handleEvent(event);
          if (result && typeof result.then === "function") result.then(undefined, reportListenerError);
        } catch (error) {
          reportListenerError(error);
        } finally {
          if (entry.passive) event[kPassive] = false;
        }
      }
    } finally {
      Event.end(event);
    }
    return !event.defaultPrevented;
  }
  get [Symbol.toStringTag]() {
    return "EventTarget";
  }
}

module.exports = { EventTarget, kStop, kPassive, resistOnce, kNewListener, kRemoveListener };
