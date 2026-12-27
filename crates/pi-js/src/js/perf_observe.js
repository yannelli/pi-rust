// PerformanceObserver and PerformanceObserverEntryList, as Node's internal/perf/observe. Observing
// itself (internal/perf_observers, with the timeline) loads with the first observe().
const { kSkipThrow, checkThis, enumerable, tag, illegalConstructor, sortByStartTime, lazyErrors } =
  require("internal/perf_timing");

const kBuffer = Symbol("kBuffer");
const kMaybeBuffer = Symbol("kMaybeBuffer");
const kDispatch = Symbol("kDispatch");
const kSupportedEntryTypes = Object.freeze(["dns", "function", "gc", "http", "http2", "mark", "measure", "net", "resource"]);

let observers;
const lazyObservers = () => (observers ??= require("internal/perf_observers"));

class PerformanceObserverEntryList {
  constructor(skipThrow = undefined, entries = []) {
    if (skipThrow !== kSkipThrow) throw illegalConstructor();
    this[kBuffer] = entries.sort(sortByStartTime);
  }
  getEntries() {
    checkThis(this, kBuffer, "PerformanceObserverEntryList");
    return this[kBuffer].slice();
  }
  getEntriesByType(type) {
    checkThis(this, kBuffer, "PerformanceObserverEntryList");
    if (arguments.length === 0) throw lazyErrors().missingArgs("type");
    type = `${type}`;
    return this[kBuffer].filter((entry) => entry.entryType === type);
  }
  getEntriesByName(name, type = undefined) {
    checkThis(this, kBuffer, "PerformanceObserverEntryList");
    if (arguments.length === 0) throw lazyErrors().missingArgs("name");
    name = `${name}`;
    if (type !== null && type !== undefined) {
      return this[kBuffer].filter((entry) => entry.name === name && entry.entryType === type);
    }
    return this[kBuffer].filter((entry) => entry.name === name);
  }
}
enumerable(PerformanceObserverEntryList.prototype, ["getEntries", "getEntriesByType", "getEntriesByName"]);
tag(PerformanceObserverEntryList.prototype, "PerformanceObserverEntryList");

class PerformanceObserver {
  #state;
  constructor(callback) {
    if (typeof callback !== "function") throw lazyErrors().invalidArgType("callback", "of type function", callback);
    this.#state = { buffer: [], entryTypes: new Set(), type: undefined, callback };
  }
  observe(options = {}) {
    lazyObservers().observe(this, this.#state, options);
  }
  disconnect() {
    // Before the first observe() nothing is observed or buffered.
    const state = this.#state;
    if (observers !== undefined) observers.disconnect(this, state);
  }
  takeRecords() {
    const state = this.#state;
    const list = state.buffer;
    state.buffer = [];
    return list;
  }
  static get supportedEntryTypes() {
    return kSupportedEntryTypes;
  }
  [kMaybeBuffer](entry) {
    lazyObservers().maybeBuffer(this, this.#state, entry);
  }
  [kDispatch]() {
    Reflect.apply(this.#state.callback, this, [new PerformanceObserverEntryList(kSkipThrow, this.takeRecords()), this]);
  }
}
enumerable(PerformanceObserver.prototype, ["observe", "disconnect", "takeRecords"]);
tag(PerformanceObserver.prototype, "PerformanceObserver");

module.exports = {
  PerformanceObserver,
  PerformanceObserverEntryList,
  kSupportedEntryTypes,
  kMaybeBuffer,
  kDispatch,
};
