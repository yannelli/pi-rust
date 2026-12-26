// EventTarget, apart from the rest of internal/web: `performance` is one, and its first use
// (often performance.now()) should not load DOMException, AbortSignal, and the text codecs.
const kStop = Symbol("stop");
let Event;

function reportListenerError(error) {
  queueMicrotask(() => {
    throw error;
  });
}

class EventTarget {
  #listeners = new Map();
  addEventListener(type, listener, options = {}) {
    if (listener === null || listener === undefined) return;
    if (typeof options === "boolean") options = { capture: options };
    const { once = false, capture = false, signal } = options;
    if (signal && signal.aborted) return;
    const list = this.#listeners.get(String(type)) || [];
    if (list.some((entry) => entry.listener === listener && entry.capture === !!capture)) return;
    const entry = { listener, capture: !!capture, once: !!once, removed: false };
    list.push(entry);
    this.#listeners.set(String(type), list);
    if (signal) signal.addEventListener("abort", () => this.removeEventListener(type, listener, options), { once: true });
  }
  removeEventListener(type, listener, options = {}) {
    const capture = typeof options === "boolean" ? options : !!options.capture;
    const list = this.#listeners.get(String(type));
    if (!list) return;
    const index = list.findIndex((entry) => entry.listener === listener && entry.capture === capture);
    if (index >= 0) {
      list[index].removed = true;
      list.splice(index, 1);
    }
  }
  dispatchEvent(event) {
    Event ??= require("internal/web").Event;
    if (!(event instanceof Event)) throw new TypeError('The "event" argument must be an instance of Event');
    Event.begin(event, this);
    try {
      const list = (this.#listeners.get(event.type) || []).slice();
      for (const entry of list) {
        if (entry.removed) continue;
        if (entry.once) this.removeEventListener(event.type, entry.listener, { capture: entry.capture });
        try {
          const result = typeof entry.listener === "function" ? entry.listener.call(this, event) : entry.listener.handleEvent(event);
          if (result && typeof result.then === "function") result.then(undefined, reportListenerError);
        } catch (error) {
          reportListenerError(error);
        }
        if (event[kStop] === 2) break;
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

module.exports = { EventTarget, kStop };
