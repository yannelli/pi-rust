// node:perf_hooks: `performance` and the entry classes (internal/perf_timing), the observer
// classes (internal/perf_observe), and resource timing (internal/perf_resource). The timeline,
// observing, and histograms load on first use.
const timing = require("internal/perf_timing");
const observe = require("internal/perf_observe");
const { PerformanceResourceTiming } = require("internal/perf_resource");

let histograms;
const lazyHistograms = () => (histograms ??= require("internal/histogram"));

function monitorEventLoopDelay(options = {}) {
  return lazyHistograms().monitorEventLoopDelay(options);
}

function createHistogram(options = {}) {
  return lazyHistograms().createHistogram(options);
}

module.exports = {
  Performance: timing.Performance,
  PerformanceEntry: timing.PerformanceEntry,
  PerformanceMark: timing.PerformanceMark,
  PerformanceMeasure: timing.PerformanceMeasure,
  PerformanceObserver: observe.PerformanceObserver,
  PerformanceObserverEntryList: observe.PerformanceObserverEntryList,
  PerformanceResourceTiming,
  monitorEventLoopDelay,
  createHistogram,
  performance: timing.performance,
};
const constants = {
  NODE_PERFORMANCE_GC_MAJOR: 4,
  NODE_PERFORMANCE_GC_MINOR: 1,
  NODE_PERFORMANCE_GC_INCREMENTAL: 8,
  NODE_PERFORMANCE_GC_WEAKCB: 16,
  NODE_PERFORMANCE_GC_FLAGS_NO: 0,
  NODE_PERFORMANCE_GC_FLAGS_CONSTRUCT_RETAINED: 2,
  NODE_PERFORMANCE_GC_FLAGS_FORCED: 4,
  NODE_PERFORMANCE_GC_FLAGS_SYNCHRONOUS_PHANTOM_PROCESSING: 8,
  NODE_PERFORMANCE_GC_FLAGS_ALL_AVAILABLE_GARBAGE: 16,
  NODE_PERFORMANCE_GC_FLAGS_ALL_EXTERNAL_MEMORY: 32,
  NODE_PERFORMANCE_GC_FLAGS_SCHEDULE_IDLE: 64,
};
Object.defineProperty(module.exports, "constants", { configurable: false, enumerable: true, value: constants });
