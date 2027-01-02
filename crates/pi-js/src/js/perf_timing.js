// The `performance` object and the entry classes, as Node's internal/perf (performance_entry,
// usertiming, performance). The first `performance` read loads this, often for
// performance.now() alone: the timeline's buffers and measure (internal/perf_timeline), timerify
// and event loop use (internal/perf_node), and the errors load when first needed.
const { EventTarget } = require("internal/event_target");

let errors;
const lazyErrors = () => (errors ??= require("internal/errors"));
let timeline;
const lazyTimeline = () => (timeline ??= require("internal/perf_timeline"));
// The timeline, or undefined while it is empty: fetch entries waiting for it make it load.
const loadedTimeline = () => timeline ?? (internal.pendingResourceTimings !== undefined ? lazyTimeline() : undefined);

function now() {
  const [seconds, nanos] = native.process.hrtime();
  return seconds * 1000 + nanos / 1e6;
}

const timeOrigin = Date.now() - now();
const kSkipThrow = Symbol("kSkipThrow");
const kName = Symbol("PerformanceEntry.Name");
const kEntryType = Symbol("PerformanceEntry.EntryType");
const kStartTime = Symbol("PerformanceEntry.StartTime");
const kDuration = Symbol("PerformanceEntry.Duration");
const kDetail = Symbol("kDetail");

const illegalConstructor = () => lazyErrors().codeError(TypeError, "ERR_ILLEGAL_CONSTRUCTOR", "Illegal constructor");
const missingArgs = (name) => lazyErrors().missingArgs(name);
const enumerable = (prototype, names) => {
  for (const name of names) Object.defineProperty(prototype, name, { enumerable: true });
};
const tag = (prototype, value) =>
  Object.defineProperty(prototype, Symbol.toStringTag, { value, writable: false, enumerable: false, configurable: true });
function checkThis(target, key, name) {
  if (target?.[key] === undefined) {
    throw lazyErrors().codeError(TypeError, "ERR_INVALID_THIS", `Value of "this" must be of type ${name}`);
  }
}

class PerformanceEntry {
  constructor(skipThrow = undefined, name = undefined, type = undefined, start = undefined, duration = undefined) {
    if (skipThrow !== kSkipThrow) throw illegalConstructor();
    this[kName] = name;
    this[kEntryType] = type;
    this[kStartTime] = start;
    this[kDuration] = duration;
  }
  get name() {
    checkThis(this, kName, "PerformanceEntry");
    return this[kName];
  }
  get entryType() {
    checkThis(this, kEntryType, "PerformanceEntry");
    return this[kEntryType];
  }
  get startTime() {
    checkThis(this, kStartTime, "PerformanceEntry");
    return this[kStartTime];
  }
  get duration() {
    checkThis(this, kDuration, "PerformanceEntry");
    return this[kDuration];
  }
  toJSON() {
    checkThis(this, kName, "PerformanceEntry");
    return { name: this[kName], entryType: this[kEntryType], startTime: this[kStartTime], duration: this[kDuration] };
  }
}
enumerable(PerformanceEntry.prototype, ["name", "entryType", "startTime", "duration", "toJSON"]);

const sortByStartTime = (first, second) => first.startTime - second.startTime;

// Set by internal/perf_observe when it loads: before that no observer exists.
let observing = null;
function enqueue(entry) {
  if (entry?.[kName] === undefined) throw lazyErrors().invalidArgType("entry", "an instance of PerformanceEntry", entry);
  if (observing !== null) observing(entry);
}

const markTimings = new Map();
const reservedMarkNames = new Set(["nodeStart", "v8Start", "environment", "loopStart", "loopExit", "bootstrapComplete"]);
const cloneDetail = (detail) => (detail !== null && detail !== undefined ? structuredClone(detail) : null);
const isObject = (value) => value !== null && typeof value === "object" && !Array.isArray(value);

// The own toJSON of PerformanceMark and PerformanceMeasure: not enumerable, unlike PerformanceEntry's.
function toJSON() {
  return { name: this.name, entryType: this.entryType, startTime: this.startTime, duration: this.duration, detail: this[kDetail] };
}

class PerformanceMark extends PerformanceEntry {
  constructor(name, options = undefined) {
    if (arguments.length === 0) throw missingArgs("name");
    name = `${name}`;
    if (reservedMarkNames.has(name)) throw lazyErrors().invalidArgValue("name", name);
    if (options !== null && options !== undefined && !isObject(options)) lazyErrors().validate.object(options, "options");
    const startTime = options?.startTime ?? now();
    if (typeof startTime !== "number") throw lazyErrors().invalidArgType("startTime", "of type number", startTime);
    if (startTime < 0) {
      throw lazyErrors().codeError(TypeError, "ERR_PERFORMANCE_INVALID_TIMESTAMP", `${startTime} is not a valid timestamp`);
    }
    markTimings.set(name, startTime);
    const detail = cloneDetail(options?.detail);
    super(kSkipThrow, name, "mark", startTime, 0);
    this[kDetail] = detail;
  }
  get detail() {
    checkThis(this, kDetail, "PerformanceMark");
    return this[kDetail];
  }
}
Object.defineProperty(PerformanceMark.prototype, "toJSON", { value: toJSON, writable: true, configurable: true });
enumerable(PerformanceMark.prototype, ["detail"]);
tag(PerformanceMark.prototype, "PerformanceMark");

class PerformanceMeasure extends PerformanceEntry {
  constructor(skipThrow = undefined, name = undefined, type = undefined, start = undefined, duration = undefined) {
    if (skipThrow !== kSkipThrow) throw illegalConstructor();
    super(skipThrow, name, type, start, duration);
  }
  get detail() {
    checkThis(this, kDetail, "PerformanceMeasure");
    return this[kDetail];
  }
}
Object.defineProperty(PerformanceMeasure.prototype, "toJSON", { value: toJSON, writable: true, configurable: true });
enumerable(PerformanceMeasure.prototype, ["detail"]);
tag(PerformanceMeasure.prototype, "PerformanceMeasure");

function eventLoopUtilization(util1, util2) {
  return require("internal/perf_node").eventLoopUtilization(util1, util2);
}

function markResourceTiming(...args) {
  return require("internal/perf_resource").markResourceTiming(...args);
}
Object.defineProperty(markResourceTiming, "length", { value: 7 });

function timerify(fn, options = {}) {
  return require("internal/perf_node").timerify(fn, options);
}

const kBrand = Symbol("performance");
const brand = (target) => checkThis(target, kBrand, "Performance");
const optionalName = (name) => (name === undefined ? undefined : `${name}`);

class Performance extends EventTarget {
  constructor() {
    throw illegalConstructor();
  }
  clearMarks(name = undefined) {
    brand(this);
    name = optionalName(name);
    if (name === undefined) markTimings.clear();
    else markTimings.delete(name);
    timeline?.clearEntriesFromBuffer("mark", name);
  }
  clearMeasures(name = undefined) {
    brand(this);
    name = optionalName(name);
    timeline?.clearEntriesFromBuffer("measure", name);
  }
  clearResourceTimings(name = undefined) {
    brand(this);
    name = optionalName(name);
    loadedTimeline()?.clearEntriesFromBuffer("resource", name);
  }
  getEntries() {
    brand(this);
    return loadedTimeline()?.filterBufferMapByNameAndType() ?? [];
  }
  getEntriesByName(name, type = undefined) {
    brand(this);
    if (arguments.length === 0) throw missingArgs("name");
    name = `${name}`;
    type = optionalName(type);
    return loadedTimeline()?.filterBufferMapByNameAndType(name, type) ?? [];
  }
  getEntriesByType(type) {
    brand(this);
    if (arguments.length === 0) throw missingArgs("type");
    type = `${type}`;
    return loadedTimeline()?.filterBufferMapByNameAndType(undefined, type) ?? [];
  }
  mark(name, options = {}) {
    brand(this);
    if (arguments.length === 0) throw missingArgs("name");
    const entry = new PerformanceMark(name, options);
    enqueue(entry);
    lazyTimeline().bufferUserTiming(entry);
    return entry;
  }
  measure(name, startOrOptions = {}, endMark = undefined) {
    brand(this);
    if (arguments.length === 0) throw missingArgs("name");
    return lazyTimeline().measure(name, startOrOptions, endMark);
  }
  now() {
    brand(this);
    return now();
  }
  setResourceTimingBufferSize(maxSize) {
    brand(this);
    if (arguments.length === 0) throw missingArgs("maxSize");
    lazyTimeline().setResourceTimingBufferSize(maxSize);
  }
  get timeOrigin() {
    brand(this);
    return timeOrigin;
  }
  toJSON() {
    brand(this);
    return { timeOrigin: this.timeOrigin, eventLoopUtilization: this.eventLoopUtilization() };
  }
}
enumerable(Performance.prototype, ["clearMarks", "clearMeasures", "clearResourceTimings", "getEntries",
  "getEntriesByName", "getEntriesByType", "mark", "measure", "now", "timeOrigin", "toJSON", "setResourceTimingBufferSize"]);
tag(Performance.prototype, "Performance");
for (const [name, value] of Object.entries({ eventLoopUtilization, markResourceTiming, timerify })) {
  Object.defineProperty(Performance.prototype, name, { value, writable: true, configurable: true, enumerable: false });
}
// As Node's defineEventHandler: the first value set adds the listener that calls the handler,
// and that listener keeps its place among the others.
let bufferFullListener;
function get() {
  return bufferFullListener?.handler ?? null;
}
function set(value) {
  if (bufferFullListener === undefined) {
    const listener = function eventHandler(...args) {
      if (typeof listener.handler === "function") return Reflect.apply(listener.handler, this, args);
    };
    this.addEventListener("resourcetimingbufferfull", listener);
    bufferFullListener = listener;
  }
  bufferFullListener.handler = value;
}
Object.defineProperty(get, "name", { value: "get onresourcetimingbufferfull" });
Object.defineProperty(set, "name", { value: "set onresourcetimingbufferfull" });
Object.defineProperty(Performance.prototype, "onresourcetimingbufferfull", { get, set, enumerable: true, configurable: true });

// The one Performance object: an EventTarget whose constructor stays illegal, as in Node.
const performance = (() => {
  class Instance extends EventTarget {
    constructor() {
      super();
      this[kBrand] = true;
    }
  }
  return Object.setPrototypeOf(new Instance(), Performance.prototype);
})();

internal.perfTimingLoaded = true;
module.exports = {
  now,
  kSkipThrow,
  kDetail,
  checkThis,
  enumerable,
  tag,
  illegalConstructor,
  lazyErrors,
  lazyTimeline,
  sortByStartTime,
  markTimings,
  cloneDetail,
  isObject,
  PerformanceEntry,
  enqueue,
  setObserving: (callback) => (observing = callback),
  Performance,
  PerformanceMark,
  PerformanceMeasure,
  performance,
};
