// What PerformanceObserver does, as Node's internal/perf/observe: the observed types, the
// batches each observer gets, and the startPerf/stopPerf that make the net, dns, http
// (internal/perf_net), and http2 entries. It loads with the first observe(), and the timeline with it.
const { invalidArgType, invalidArgValue, missingArgs, validate } = require("internal/errors");
const timing = require("internal/perf_timing");
const { now, enqueue } = timing;
const { filterBufferMapByNameAndType } = require("internal/perf_timeline");
const { createPerformanceNodeEntry } = require("internal/perf_node");
const { kSupportedEntryTypes, kMaybeBuffer, kDispatch } = require("internal/perf_observe");

const kObservedTypes = ["gc", "http2", "http", "net", "dns"];
const observerCounts = { gc: 0, http2: 0, http: 0, net: 0, dns: 0 };
// Read by http2 without loading this module while nothing observes.
internal.perfObserverCounts = observerCounts;
// constants.NODE_PERFORMANCE_GC_MAJOR: QuickJS's one GC is a full collection.
const kGcMajor = 4;

const observers = new Set();
const pending = new Set();
let isPending = false;

function queuePending() {
  if (isPending) return;
  isPending = true;
  setImmediate(() => {
    isPending = false;
    const list = [...pending];
    pending.clear();
    for (const observer of list) observer[kDispatch]();
  });
}

// GC runs reach JavaScript only while 'gc' is observed.
function onGc(times) {
  for (let i = 0; i < times.length; i += 2) {
    observerCallback("gc", "gc", times[i], times[i + 1], { kind: kGcMajor, flags: 0 });
  }
}

function changeCount(type, delta) {
  if (!kObservedTypes.includes(type)) return;
  observerCounts[type] += delta;
  if (type === "gc" && (observerCounts.gc === 0 || (delta > 0 && observerCounts.gc === 1))) {
    native.perf.observeGc(observerCounts.gc > 0 ? onGc : undefined);
  } else if (type !== "gc" && type !== "http2" && delta > 0) {
    internal.perfNet ??= require("internal/perf_net");
  }
}

const kTypeSingle = 0;
const kTypeMultiple = 1;

// `state` is the observer's own: { buffer, entryTypes, type, callback }.
function observe(observer, state, options) {
  validate.object(options, "options");
  const { entryTypes, type, buffered } = { ...options };
  if (entryTypes === undefined && type === undefined) throw missingArgs("options.entryTypes", "options.type");
  if (entryTypes != null && type != null) {
    throw invalidArgValue("options.entryTypes", entryTypes, "options.entryTypes can not set with options.type together");
  }
  switch (state.type) {
    case undefined:
      if (entryTypes !== undefined) state.type = kTypeMultiple;
      if (type !== undefined) state.type = kTypeSingle;
      break;
    case kTypeSingle:
      if (entryTypes !== undefined) {
        throw new DOMException("PerformanceObserver can not change to multiple observations", "InvalidModificationError");
      }
      break;
    case kTypeMultiple:
      if (type !== undefined) {
        throw new DOMException("PerformanceObserver can not change to single observation", "InvalidModificationError");
      }
      break;
  }
  if (state.type === kTypeMultiple) {
    if (!Array.isArray(entryTypes)) throw invalidArgType("options.entryTypes", "string[]", entryTypes);
    for (const name of state.entryTypes) changeCount(name, -1);
    state.entryTypes.clear();
    for (const name of entryTypes) {
      if (kSupportedEntryTypes.includes(name)) {
        state.entryTypes.add(name);
        changeCount(name, 1);
      }
    }
  } else {
    if (!kSupportedEntryTypes.includes(type)) return;
    state.entryTypes.add(type);
    changeCount(type, 1);
    if (buffered) {
      state.buffer.push(...filterBufferMapByNameAndType(undefined, type));
      pending.add(observer);
      queuePending();
    }
  }
  if (state.entryTypes.size) observers.add(observer);
  else observer.disconnect();
}

function disconnect(observer, state) {
  for (const name of state.entryTypes) changeCount(name, -1);
  observers.delete(observer);
  pending.delete(observer);
  state.buffer = [];
  state.entryTypes.clear();
  state.type = undefined;
}

function maybeBuffer(observer, state, entry) {
  if (!state.entryTypes.has(entry.entryType)) return;
  state.buffer.push(entry);
  pending.add(observer);
  queuePending();
}

// Entries made by the runtime itself (gc, http2) also get deprecated accessors for each detail
// field, as Node's observerCallback.
function observerCallback(name, type, startTime, duration, details) {
  const entry = createPerformanceNodeEntry(name, type, startTime, duration, details);
  if (details !== undefined) {
    const { deprecate } = require("util");
    const message = "Custom PerformanceEntry accessors are deprecated. Please use the detail property.";
    const fields = new Map();
    const props = {};
    for (const key of Object.keys(details)) {
      fields.set(key, details[key]);
      props[key] = {
        configurable: true,
        enumerable: true,
        get: deprecate(() => fields.get(key), message, "DEP0152"),
        set: deprecate((value) => fields.set(key, value), message, "DEP0152"),
      };
    }
    Object.defineProperties(entry, props);
  }
  enqueue(entry);
}

const hasObserver = (type) => observerCounts[type] > 0;

function startPerf(target, key, context = {}) {
  target[key] = { ...context, startTime: now() };
}

function stopPerf(target, key, context = {}) {
  const started = target[key];
  if (!started) return;
  const { startTime } = started;
  enqueue(createPerformanceNodeEntry(started.name, started.type, startTime, now() - startTime,
    { ...started.detail, ...context.detail }));
}

timing.setObserving((entry) => {
  for (const observer of observers) observer[kMaybeBuffer](entry);
});

module.exports = {
  observe,
  disconnect,
  maybeBuffer,
  observerCallback,
  hasObserver,
  startPerf,
  stopPerf,
};
