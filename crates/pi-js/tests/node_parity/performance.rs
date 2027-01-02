use serde_json::json;

const SCRIPT: &str = r##"
const { performance: p, PerformanceMark, createHistogram } = require('node:perf_hooks');
function error(fn) {
  try { fn(); return null; } catch (e) { return [e.name, e.code ?? e.message]; }
}
const calls = [];
const key = value => ({ toString() { calls.push(value); return value; } });
p.clearMeasures(key('measure'));
p.clearResourceTimings(key('resource'));
p.getEntriesByType(key('mark'));
const found = p.getEntriesByName({ toString() {
  p.mark('first', { startTime: 7 });
  return 'first';
}}, key('mark')).map(entry => entry.startTime);
const reserved = [
  error(() => p.mark('nodeStart', { startTime: 1 })),
  error(() => new PerformanceMark('loopExit', { startTime: 2 })),
  p.getEntriesByName('nodeStart').length,
];
const resource = mode => p.markResourceTiming({ startTime: 4, endTime: 9, encodedBodySize: 8 },
  'https://example.test/', 'fetch', globalThis, mode);
const cache = [error(() => resource('validated')), error(() => resource())];
resource('local');
resource('');
const h = createHistogram();
const min = [String(h.minBigInt)];
h.record(12);
h.record(12);
const repeated = [...h.percentiles];
h.reset();
min.push(String(h.minBigInt));
for (const value of [10, 20, 30]) h.record(value);
return {
  timelineArgumentCoercion: [calls, found],
  reservedTimingMarks: reserved,
  resourceCacheModes: [cache, p.getEntriesByType('resource').map(e => e.transferSize)],
  resourceBufferBigInt: error(() => p.setResourceTimingBufferSize(2n)),
  histogramBounds: [{ lowest: 0 }, { highest: 3.5 }, { lowest: 4, highest: 7 },
    { lowest: 4n, highest: 7n }, { lowest: 4, highest: 8 }].map(opts => error(() => createHistogram(opts))),
  histogramEmptyMinBigInt: min,
  histogramRoundedRanks: [h.percentile(40), String(h.percentileBigInt(75)), h.percentiles.get(75)],
  histogramRepeatedValueMap: repeated,
};
"##;

#[tokio::test]
async fn user_timing_resource_validation_and_histogram_statistics() {
    super::check(
        SCRIPT,
        json!({
            "timelineArgumentCoercion": [["measure", "resource", "mark", "mark"], [7]],
            "reservedTimingMarks": [["TypeError", "ERR_INVALID_ARG_VALUE"], ["TypeError", "ERR_INVALID_ARG_VALUE"], 0],
            "resourceCacheModes": [[["Error", "ERR_INTERNAL_ASSERTION"], ["Error", "ERR_INTERNAL_ASSERTION"]], [0, 308]],
            "resourceBufferBigInt": ["TypeError", "Cannot convert a BigInt value to a number"],
            "histogramBounds": [
                ["RangeError", "ERR_OUT_OF_RANGE"], ["RangeError", "ERR_OUT_OF_RANGE"],
                ["RangeError", "ERR_OUT_OF_RANGE"], ["RangeError", "ERR_INVALID_ARG_VALUE"], null
            ],
            "histogramEmptyMinBigInt": ["9223372036854775807", "9223372036854775807"],
            "histogramRoundedRanks": [10, "20", 30],
            "histogramRepeatedValueMap": [[0, 12], [100, 12]]
        }),
    )
    .await;
}
