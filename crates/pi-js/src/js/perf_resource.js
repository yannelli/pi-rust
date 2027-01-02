// PerformanceResourceTiming, as Node's internal/perf/resource_timing: the entries fetch makes
// through performance.markResourceTiming.
const { kSkipThrow, checkThis, tag, illegalConstructor, PerformanceEntry, enqueue, lazyTimeline, lazyErrors } =
  require("internal/perf_timing");

const kRequestedUrl = Symbol("kRequestedUrl");
const kTimingInfo = Symbol("kTimingInfo");
const kInitiatorType = Symbol("kInitiatorType");
const kCacheMode = Symbol("kCacheMode");
const kDeliveryType = Symbol("kDeliveryType");
const kResponseStatus = Symbol("kResponseStatus");

class PerformanceResourceTiming extends PerformanceEntry {
  constructor(skipThrow = undefined, name = undefined, type = undefined) {
    if (skipThrow !== kSkipThrow) throw illegalConstructor();
    super(skipThrow, name, type);
  }
}
// Each getter's source, in Node's order: a field of the fetch timing info, "@" and a field of its
// connection timing info, or "" for one that read() works out.
const GETTERS = {
  name: "", startTime: "startTime", duration: "", initiatorType: "", workerStart: "finalServiceWorkerStartTime",
  redirectStart: "redirectStartTime", redirectEnd: "redirectEndTime", fetchStart: "postRedirectStartTime",
  domainLookupStart: "@domainLookupStartTime", domainLookupEnd: "@domainLookupEndTime", connectStart: "@connectionStartTime",
  connectEnd: "@connectionEndTime", secureConnectionStart: "@secureConnectionStartTime",
  nextHopProtocol: "@ALPNNegotiatedProtocol", requestStart: "finalNetworkRequestStartTime",
  responseStart: "finalNetworkResponseStartTime", responseEnd: "endTime", encodedBodySize: "encodedBodySize",
  decodedBodySize: "decodedBodySize", transferSize: "", deliveryType: "", responseStatus: "",
};
function read(entry, name, source) {
  if (name === "name") return entry[kRequestedUrl];
  if (name === "initiatorType") return entry[kInitiatorType];
  const info = entry[kTimingInfo];
  if (source !== "") return source[0] === "@" ? info.finalConnectionTimingInfo?.[source.slice(1)] : info[source];
  if (name === "duration") return info.endTime - info.startTime;
  if (name === "deliveryType") return entry[kDeliveryType];
  if (name === "responseStatus") return entry[kResponseStatus];
  if (entry[kCacheMode] === "local") return 0;
  return info.encodedBodySize + 300;
}
for (const [name, source] of Object.entries(GETTERS)) {
  const key = name === "name" ? kRequestedUrl : name === "initiatorType" ? kInitiatorType : kTimingInfo;
  const label = `get ${name}`;
  const get = {
    [label]() {
      checkThis(this, key, "PerformanceResourceTiming");
      return read(this, name, source);
    },
  }[label];
  const isBase = name === "name" || name === "startTime" || name === "duration";
  Object.defineProperty(PerformanceResourceTiming.prototype, name, { get, enumerable: !isBase, configurable: true });
}
const JSON_KEYS = ["name", "entryType", "startTime", "duration", "initiatorType", "nextHopProtocol", "workerStart",
  "redirectStart", "redirectEnd", "fetchStart", "domainLookupStart", "domainLookupEnd", "connectStart", "connectEnd",
  "secureConnectionStart", "requestStart", "responseStart", "responseEnd", "transferSize", "encodedBodySize",
  "decodedBodySize", "deliveryType", "responseStatus"];
Object.defineProperty(PerformanceResourceTiming.prototype, "toJSON", {
  value: function toJSON() {
    checkThis(this, kInitiatorType, "PerformanceResourceTiming");
    return Object.fromEntries(JSON_KEYS.map((key) => [key, this[key]]));
  },
  enumerable: true, writable: true, configurable: true,
});
tag(PerformanceResourceTiming.prototype, "PerformanceResourceTiming");

function markResourceTiming(timingInfo, requestedUrl, initiatorType, global, cacheMode, bodyInfo, responseStatus,
  deliveryType = "") {
  if (cacheMode !== "" && cacheMode !== "local") {
    throw lazyErrors().codeError(Error, "ERR_INTERNAL_ASSERTION", "cache must be an empty string or 'local'\n" +
      "This is caused by either a bug in Node.js or incorrect usage of Node.js internals.\n" +
      "Please open an issue with this stack trace at https://github.com/nodejs/node/issues\n");
  }
  const entry = new PerformanceResourceTiming(kSkipThrow, requestedUrl, "resource");
  entry[kInitiatorType] = initiatorType;
  entry[kRequestedUrl] = requestedUrl;
  entry[kTimingInfo] = timingInfo;
  entry[kCacheMode] = cacheMode;
  entry[kDeliveryType] = deliveryType;
  entry[kResponseStatus] = responseStatus;
  enqueue(entry);
  lazyTimeline().bufferResourceTiming(entry);
  return entry;
}

module.exports = { PerformanceResourceTiming, markResourceTiming };
