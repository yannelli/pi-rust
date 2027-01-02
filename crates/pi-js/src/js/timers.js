// node:timers and timers/promises on the Rust event loop's timer queue.
const timers = native.timers;
const { AbortError, validate, invalidArgType } = require("internal/errors");

function checkCallback(callback) {
  validate.function(callback, "callback");
}

const MAX_DELAY = 2147483647;
const kRefed = Symbol("refed");

// Node clamps out-of-range delays to one millisecond and warns about overflow.
function delayOf(value) {
  const delay = Number(value);
  if (delay >= 1 && delay <= MAX_DELAY) return delay;
  if (delay > MAX_DELAY) {
    process.emitWarning(`${delay} does not fit into a 32-bit signed integer.\nTimeout duration was set to 1.`, "TimeoutOverflowWarning");
  }
  return 1;
}

class Timeout {
  constructor(callback, delay, args, repeat) {
    this._onTimeout = callback;
    this._idleTimeout = delay;
    this._repeat = repeat ? delay : null;
    this._destroyed = false;
    this[kRefed] = true;
    const run = () => {
      if (!repeat) {
        this._destroyed = true;
        byId.delete(this._id);
      }
      callback.apply(this, args);
    };
    this._id = timers.start(internal.bindContext(run), delay, repeat);
  }
  ref() {
    this[kRefed] = true;
    timers.ref(this._id, true);
    return this;
  }
  unref() {
    this[kRefed] = false;
    timers.ref(this._id, false);
    return this;
  }
  // Like Node, the flag outlives the timer: a fired or cleared timer still reports it.
  hasRef() {
    return this[kRefed];
  }
  refresh() {
    timers.refresh(this._id);
    return this;
  }
  close() {
    clearTimeout(this);
    return this;
  }
  [Symbol.toPrimitive]() {
    return this._id;
  }
}
if (Symbol.dispose) Timeout.prototype[Symbol.dispose] = function dispose() {
  clearTimeout(this);
};

const byId = new Map();

function setTimeout(callback, delay, ...args) {
  checkCallback(callback);
  const timeout = new Timeout(callback, delayOf(delay), args, false);
  byId.set(timeout._id, timeout);
  return timeout;
}

function setInterval(callback, delay, ...args) {
  checkCallback(callback);
  const timeout = new Timeout(callback, delayOf(delay), args, true);
  byId.set(timeout._id, timeout);
  return timeout;
}

function clearTimeout(timeout) {
  if (timeout === null || timeout === undefined) return;
  const id = typeof timeout === "object" ? timeout._id : Number(timeout);
  if (typeof id !== "number" || Number.isNaN(id)) return;
  const known = byId.get(id);
  if (known) known._destroyed = true;
  byId.delete(id);
  timers.clear(id);
}

class Immediate {
  constructor(callback, args) {
    this._onImmediate = callback;
    this._id = timers.immediate(internal.bindContext(() => callback.apply(this, args)));
  }
  ref() {
    timers.refImmediate(this._id, true);
    return this;
  }
  unref() {
    timers.refImmediate(this._id, false);
    return this;
  }
  hasRef() {
    return timers.hasRefImmediate(this._id);
  }
}

function setImmediate(callback, ...args) {
  checkCallback(callback);
  return new Immediate(callback, args);
}

function clearImmediate(immediate) {
  if (immediate && typeof immediate === "object") timers.clearImmediate(immediate._id);
}

const abortError = (signal) => new AbortError(undefined, { cause: signal.reason });
// Options of a once listener that stopImmediatePropagation() does not skip, as in Node.
const resistOnce = () => require("internal/event_target").resistOnce;

function checkOptions(delay, options) {
  if (delay !== undefined && typeof delay !== "number") throw invalidArgType("delay", "of type number", delay);
  validate.object(options, "options");
  const { signal, ref = true } = options;
  if (signal !== undefined && (signal === null || typeof signal !== "object" || !("aborted" in signal))) {
    throw invalidArgType("options.signal", "an instance of AbortSignal", signal);
  }
  validate.boolean(ref, "options.ref");
  return { signal, ref };
}

// Settle a promise from a scheduling function, honoring AbortSignal and ref options.
function scheduled(schedule, cancel, value, options = {}, delay) {
  let signal;
  let ref;
  try {
    ({ signal, ref } = checkOptions(delay, options));
  } catch (error) {
    return Promise.reject(error);
  }
  if (signal && signal.aborted) return Promise.reject(abortError(signal));
  return new Promise((resolve, reject) => {
    let onAbort;
    const handle = schedule(() => {
      if (signal) signal.removeEventListener("abort", onAbort);
      resolve(value);
    });
    if (!ref) handle.unref();
    if (signal) {
      onAbort = () => {
        cancel(handle);
        reject(abortError(signal));
      };
      signal.addEventListener("abort", onAbort, resistOnce());
    }
  });
}

const promises = {
  setTimeout: (delay, value, options) => scheduled((done) => setTimeout(done, delay), clearTimeout, value, options, delay),
  setImmediate: (value, options) => scheduled((done) => setImmediate(done), clearImmediate, value, options),
  async *setInterval(delay, value, options = {}) {
    const { signal, ref } = checkOptions(delay, options);
    if (signal && signal.aborted) throw abortError(signal);
    let interval;
    let onAbort;
    try {
      let pending = 0;
      let wake;
      interval = setInterval(() => {
        pending++;
        if (wake) wake();
        wake = undefined;
      }, delay);
      if (!ref) interval.unref();
      if (signal) {
        onAbort = () => {
          clearTimeout(interval);
          if (wake) wake(Promise.reject(abortError(signal)));
          wake = undefined;
        };
        signal.addEventListener("abort", onAbort, resistOnce());
      }
      while (!(signal && signal.aborted)) {
        if (pending === 0) await new Promise((resolve) => (wake = resolve));
        for (; pending > 0; pending--) yield value;
      }
      throw abortError(signal);
    } finally {
      clearTimeout(interval);
      if (signal) signal.removeEventListener("abort", onAbort);
    }
  },
  scheduler: {
    wait: (delay, options) => promises.setTimeout(delay, undefined, options),
    yield: () => scheduled((done) => setImmediate(done), clearImmediate, undefined),
  },
};

for (const [timer, name] of [[setTimeout, "setTimeout"], [setImmediate, "setImmediate"]]) {
  Object.defineProperty(timer, Symbol.for("nodejs.util.promisify.custom"), { enumerable: true, get: () => promises[name] });
}

module.exports = {
  setTimeout,
  clearTimeout,
  setInterval,
  clearInterval: clearTimeout,
  setImmediate,
  clearImmediate,
  Timeout,
  Immediate,
  promises,
};
