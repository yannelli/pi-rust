// Node's own entries and the functions that make or read them, as Node's internal/perf
// (performance_entry, timerify, event_loop_utilization): PerformanceNodeEntry, timerify, and
// event loop use. It loads with the first of them or with the first observe().
const { now, kSkipThrow, checkThis, enqueue, PerformanceEntry, lazyErrors, isObject } = require("internal/perf_timing");

// Node's own entry types (gc, function, http, http2, net, dns) carry a `detail`.
const kNodeDetail = Symbol("NodePerformanceEntry.Detail");
class PerformanceNodeEntry extends PerformanceEntry {
  get detail() {
    checkThis(this, kNodeDetail, "NodePerformanceEntry");
    return this[kNodeDetail];
  }
  toJSON() {
    return { ...PerformanceEntry.prototype.toJSON.call(this), detail: this[kNodeDetail] };
  }
}

function createPerformanceNodeEntry(name, type, start, duration, detail) {
  const entry = new PerformanceNodeEntry(kSkipThrow, name, type, start, duration);
  entry[kNodeDetail] = detail;
  return entry;
}

function internalEventLoopUtilization([loopIdleTime, active], util1, util2) {
  if (loopIdleTime + active === 0) return { idle: 0, active: 0, utilization: 0 };
  if (util2) {
    const idle = util1.idle - util2.idle;
    const active = util1.active - util2.active;
    return { idle, active, utilization: active / (idle + active) };
  }
  if (!util1) return { idle: loopIdleTime, active, utilization: active / (loopIdleTime + active) };
  const idleDelta = loopIdleTime - util1.idle;
  const activeDelta = active - util1.active;
  return { idle: idleDelta, active: activeDelta, utilization: activeDelta / (idleDelta + activeDelta) };
}

function eventLoopUtilization(util1, util2) {
  return internalEventLoopUtilization(native.process.loopTimes(), util1, util2);
}

function timerify(fn, options) {
  if (typeof fn !== "function") lazyErrors().validate.function(fn, "fn");
  if (!isObject(options)) lazyErrors().validate.object(options, "options");
  const { histogram } = options;
  // A histogram comes from createHistogram, which has loaded internal/histogram.
  if (histogram !== undefined && !(histogram instanceof require("internal/histogram").RecordableHistogram)) {
    throw lazyErrors().invalidArgType("options.histogram", "an instance of RecordableHistogram", histogram);
  }
  function complete(name, start, args) {
    const duration = now() - start;
    if (histogram !== undefined) histogram.record(Math.ceil(duration * 1e6));
    const entry = createPerformanceNodeEntry(name, "function", start, duration, args);
    for (let index = 0; index < args.length; index++) entry[index] = args[index];
    enqueue(entry);
  }
  function timerified(...args) {
    const start = now();
    const result = new.target !== undefined ? Reflect.construct(fn, args, fn) : Reflect.apply(fn, this, args);
    if (new.target === undefined && typeof result?.finally === "function") {
      return result.finally(() => complete(fn.name, start, args));
    }
    complete(fn.name, start, args);
    return result;
  }
  Object.defineProperties(timerified, {
    length: { configurable: false, enumerable: true, value: fn.length },
    name: { configurable: false, enumerable: true, value: `timerified ${fn.name}` },
  });
  return timerified;
}

module.exports = {
  createPerformanceNodeEntry,
  internalEventLoopUtilization,
  eventLoopUtilization,
  timerify,
};
