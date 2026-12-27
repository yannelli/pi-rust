// The resource timing entries of fetch (internal/fetch). Nothing can read the timeline before
// internal/perf_timeline loads, so until then each fetch's times wait unmade in
// internal.pendingResourceTimings.
const ms = ([seconds, nanos]) => seconds * 1000 + nanos / 1e6;

// undici's timing info. Node's undici has no connection timing, so those fields take the fetch
// start, as its clampAndCoarsen does; a network error gets undici's opaque timing info.
function timingInfo([, startTime, requestStart, responseStart, endTime, encodedBodySize, decodedBodySize]) {
  const start = ms(startTime);
  const failed = requestStart === 0;
  const connection = failed ? null : { domainLookupStartTime: start, domainLookupEndTime: start, connectionStartTime: start,
    connectionEndTime: start, secureConnectionStartTime: start, ALPNNegotiatedProtocol: undefined };
  return { startTime: start, redirectStartTime: 0, redirectEndTime: 0, postRedirectStartTime: start,
    finalServiceWorkerStartTime: 0, finalNetworkResponseStartTime: failed ? 0 : ms(responseStart),
    finalNetworkRequestStartTime: failed ? 0 : ms(requestStart), endTime: ms(endTime), encodedBodySize, decodedBodySize,
    finalConnectionTimingInfo: connection };
}

function record(list) {
  const { markResourceTiming } = require("internal/perf_resource");
  for (const times of list) markResourceTiming(timingInfo(times), times[0], "fetch", globalThis, "");
}

// With the timeline loaded the entries are made at once. Otherwise 251 wait: past the default
// buffer size Node fires 'resourcetimingbufferfull'. A listener needs `performance`
// (internal/perf_timing): once that exists the timeline loads to fire the event, and before, the
// extra entries are dropped, as Node drops them when nobody makes room.
function flush(pending) {
  if (internal.perfTimelineLoaded) {
    internal.pendingResourceTimings = undefined;
    record(pending);
  } else if (internal.perfTimingLoaded) {
    require("internal/perf_timeline");
  } else {
    setImmediate(() => {
      if (internal.pendingResourceTimings !== pending) return;
      if (internal.perfTimingLoaded) require("internal/perf_timeline");
      else pending.length = 250;
    });
  }
}

module.exports = { flush, record };
