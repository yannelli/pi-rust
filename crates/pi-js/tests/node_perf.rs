//! perf_hooks entry types: gc, dns, net, and http, and fetch resource timing.

use crate::common;

use common::*;
use serde_json::json;

/// One entry of each type Node 22 emits, with its detail, plus the observer rules.
#[tokio::test]
async fn perf_entry_types_like_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    // Expected output from Node 22.22.2.
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const { PerformanceObserver, PerformanceEntry, PerformanceMark, PerformanceObserverEntryList, PerformanceResourceTiming, performance, constants } = require("perf_hooks");
const http = require("http");
const http2 = require("http2");
const net = require("net");
const dns = require("dns");
const out = {};
out.supported = PerformanceObserver.supportedEntryTypes;
out.constants = constants;
const errors = [];
for (const [label, action] of [
  ["entry", () => new PerformanceEntry()],
  ["list", () => new PerformanceObserverEntryList()],
  ["resource", () => new PerformanceResourceTiming()],
  ["callback", () => new PerformanceObserver(1)],
  ["no options", () => new PerformanceObserver(() => {}).observe()],
  ["both", () => new PerformanceObserver(() => {}).observe({ type: "gc", entryTypes: ["gc"] })],
  ["neither", () => new PerformanceObserver(() => {}).observe({})],
  ["bad entryTypes", () => new PerformanceObserver(() => {}).observe({ entryTypes: "gc" })],
]) {
  try {
    action();
    errors.push([label, "ok"]);
  } catch (error) {
    errors.push([label, error.name, error.code, error.message]);
  }
}
out.errors = errors;
const seen = new Map();
let wanted = null;
const observer = new PerformanceObserver((list) => {
  for (const entry of list.getEntries()) {
    const key = `${entry.entryType}:${entry.name}`;
    // Both ends of an HTTP/2 connection report a session, in the order they close; keep the client's.
    if (entry.name === "Http2Session" && entry.detail.type !== "client") continue;
    if (!seen.has(key)) seen.set(key, entry);
  }
  if (wanted && wanted.keys.every((key) => seen.has(key))) wanted.resolve();
});
observer.observe({ entryTypes: ["gc", "http", "http2", "dns", "net", "resource", "mark"] });
const waitFor = (...keys) => new Promise((resolve) => {
  if (keys.every((key) => seen.has(key))) resolve();
  else wanted = { keys, resolve };
});
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("garbage collection");
const gc = waitFor("gc:gc");
while (!seen.has("gc:gc")) {
  let garbage = [];
  for (let i = 0; i < 1e5; i++) garbage.push({ i, text: `item ${i}` });
  garbage = null;
  await new Promise((resolve) => setImmediate(resolve));
}
await gc;
stage("DNS lookup");
await new Promise((resolve) => dns.lookup("localhost", { family: 4 }, resolve));
await waitFor("dns:lookup");
stage("HTTP request");
const server = http.createServer((req, res) => {
  res.setHeader("x-a", "1");
  res.end("ok");
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const { port } = server.address();
await new Promise((resolve) => http.get(`http://127.0.0.1:${port}/path?q=1`, (res) => res.resume().on("end", resolve)));
await (await fetch(`http://127.0.0.1:${port}/fetched`)).text();
await waitFor("http:HttpClient", "http:HttpRequest", "net:connect", "resource:" + `http://127.0.0.1:${port}/fetched`);
server.close();
stage("HTTP/2 session");
const h2 = http2.createServer();
h2.on("stream", (stream) => {
  stream.respond({ ":status": 200 });
  stream.end("hi");
});
await new Promise((resolve) => h2.listen(0, "127.0.0.1", resolve));
const client = http2.connect(`http://127.0.0.1:${h2.address().port}`);
await new Promise((resolve) => client.request({ ":path": "/" }).resume().on("end", resolve));
client.close();
h2.close();
await waitFor("http2:Http2Stream", "http2:Http2Session");
observer.disconnect();
const numbers = (detail) => Object.fromEntries(Object.entries(detail).map(([key, value]) => [key, typeof value === "number" ? "number" : value]));
const entries = {};
for (const [key, entry] of [...seen].sort(([a], [b]) => (a < b ? -1 : 1))) {
  if (key.startsWith("resource:")) continue;
  const detail = entry.detail;
  let summary = detail;
  if (entry.entryType === "gc" || entry.entryType === "http2") summary = numbers(detail);
  else if (entry.entryType === "http") summary = { req: { ...detail.req, headers: Object.keys(detail.req.headers).sort() }, res: { ...detail.res, headers: Object.keys(detail.res.headers).sort() } };
  else if (entry.entryType === "net") summary = { host: detail.host, port: typeof detail.port };
  entries[key] = {
    constructor: entry.constructor.name,
    keys: Object.keys(entry),
    json: Object.keys(entry.toJSON()),
    times: [typeof entry.startTime, entry.duration >= 0],
    detail: summary,
  };
}
out.entries = entries;
out.gcKind = Object.values(constants).includes(seen.get("gc:gc").detail.kind);
const resource = [...seen.values()].find((entry) => entry.entryType === "resource");
out.resource = [resource.constructor.name, resource.initiatorType, resource.name.replace(String(port), "PORT"), Object.keys(resource.toJSON())];
// getaddrinfo can return more than one IPv4 entry for localhost.
stage("DNS reference");
const addresses = await dns.promises.lookup("localhost", { family: 4, all: true });
return { out, addresses: addresses.map(({ address }) => address) };
"#,
        60,
    )
    .await;
    let addresses = actual["addresses"].as_array().unwrap();
    assert!(!addresses.is_empty());
    assert!(addresses.iter().all(|address| address.as_str().unwrap().parse::<std::net::Ipv4Addr>().is_ok()));
    assert_eq!(
        actual["out"],
        json!({
            "supported": ["dns", "function", "gc", "http", "http2", "mark", "measure", "net", "resource"],
            "constants": {
                "NODE_PERFORMANCE_GC_MAJOR": 4,
                "NODE_PERFORMANCE_GC_MINOR": 1,
                "NODE_PERFORMANCE_GC_INCREMENTAL": 8,
                "NODE_PERFORMANCE_GC_WEAKCB": 16,
                "NODE_PERFORMANCE_GC_FLAGS_NO": 0,
                "NODE_PERFORMANCE_GC_FLAGS_CONSTRUCT_RETAINED": 2,
                "NODE_PERFORMANCE_GC_FLAGS_FORCED": 4,
                "NODE_PERFORMANCE_GC_FLAGS_SYNCHRONOUS_PHANTOM_PROCESSING": 8,
                "NODE_PERFORMANCE_GC_FLAGS_ALL_AVAILABLE_GARBAGE": 16,
                "NODE_PERFORMANCE_GC_FLAGS_ALL_EXTERNAL_MEMORY": 32,
                "NODE_PERFORMANCE_GC_FLAGS_SCHEDULE_IDLE": 64
            },
            "errors": [
                ["entry", "TypeError", "ERR_ILLEGAL_CONSTRUCTOR", "Illegal constructor"],
                ["list", "TypeError", "ERR_ILLEGAL_CONSTRUCTOR", "Illegal constructor"],
                ["resource", "TypeError", "ERR_ILLEGAL_CONSTRUCTOR", "Illegal constructor"],
                [
                    "callback", "TypeError", "ERR_INVALID_ARG_TYPE",
                    "The \"callback\" argument must be of type function. Received type number (1)"
                ],
                [
                    "no options", "TypeError", "ERR_MISSING_ARGS",
                    "The \"options.entryTypes\" and \"options.type\" arguments must be specified"
                ],
                [
                    "both", "TypeError", "ERR_INVALID_ARG_VALUE",
                    "The property 'options.entryTypes' options.entryTypes can not set with options.type together. Received [ 'gc' ]"
                ],
                [
                    "neither", "TypeError", "ERR_MISSING_ARGS",
                    "The \"options.entryTypes\" and \"options.type\" arguments must be specified"
                ],
                [
                    "bad entryTypes", "TypeError", "ERR_INVALID_ARG_TYPE",
                    "The \"options.entryTypes\" property must be string[]. Received type string ('gc')"
                ]
            ],
            "entries": {
                "dns:lookup": {
                    "constructor": "PerformanceNodeEntry",
                    "keys": [],
                    "json": ["name", "entryType", "startTime", "duration", "detail"],
                    "times": ["number", true],
                    "detail": {
                        "hostname": "localhost",
                        "family": 4,
                        "hints": 0,
                        "verbatim": true,
                        "order": "verbatim",
                        "addresses": addresses
                    }
                },
                "gc:gc": {
                    "constructor": "PerformanceNodeEntry",
                    "keys": ["kind", "flags"],
                    "json": ["name", "entryType", "startTime", "duration", "detail"],
                    "times": ["number", true],
                    "detail": {"kind": "number", "flags": "number"}
                },
                "http2:Http2Session": {
                    "constructor": "PerformanceNodeEntry",
                    "keys": [
                        "bytesWritten", "bytesRead", "framesReceived", "framesSent", "maxConcurrentStreams",
                        "pingRTT", "streamAverageDuration", "streamCount", "type"
                    ],
                    "json": ["name", "entryType", "startTime", "duration", "detail"],
                    "times": ["number", true],
                    "detail": {
                        "bytesWritten": "number",
                        "bytesRead": "number",
                        "framesReceived": "number",
                        "framesSent": "number",
                        "maxConcurrentStreams": "number",
                        "pingRTT": "number",
                        "streamAverageDuration": "number",
                        "streamCount": "number",
                        "type": "client"
                    }
                },
                "http2:Http2Stream": {
                    "constructor": "PerformanceNodeEntry",
                    "keys": [
                        "bytesRead", "bytesWritten", "id", "timeToFirstByte", "timeToFirstByteSent",
                        "timeToFirstHeader"
                    ],
                    "json": ["name", "entryType", "startTime", "duration", "detail"],
                    "times": ["number", true],
                    "detail": {
                        "bytesRead": "number",
                        "bytesWritten": "number",
                        "id": "number",
                        "timeToFirstByte": "number",
                        "timeToFirstByteSent": "number",
                        "timeToFirstHeader": "number"
                    }
                },
                "http:HttpClient": {
                    "constructor": "PerformanceNodeEntry",
                    "keys": [],
                    "json": ["name", "entryType", "startTime", "duration", "detail"],
                    "times": ["number", true],
                    "detail": {
                        "req": {"method": "GET", "url": "http://127.0.0.1/path?q=1", "headers": ["host"]},
                        "res": {
                            "statusCode": 200,
                            "statusMessage": "OK",
                            "headers": ["connection", "content-length", "date", "keep-alive", "x-a"]
                        }
                    }
                },
                "http:HttpRequest": {
                    "constructor": "PerformanceNodeEntry",
                    "keys": [],
                    "json": ["name", "entryType", "startTime", "duration", "detail"],
                    "times": ["number", true],
                    "detail": {
                        "req": {"method": "GET", "url": "/path?q=1", "headers": ["connection", "host"]},
                        "res": {"statusCode": 200, "statusMessage": "OK", "headers": ["x-a"]}
                    }
                },
                "net:connect": {
                    "constructor": "PerformanceNodeEntry",
                    "keys": [],
                    "json": ["name", "entryType", "startTime", "duration", "detail"],
                    "times": ["number", true],
                    "detail": {"host": "127.0.0.1", "port": "number"}
                }
            },
            "gcKind": true,
            "resource": [
                "PerformanceResourceTiming",
                "fetch",
                "http://127.0.0.1:PORT/fetched",
                [
                    "name", "entryType", "startTime", "duration", "initiatorType", "nextHopProtocol",
                    "workerStart", "redirectStart", "redirectEnd", "fetchStart", "domainLookupStart",
                    "domainLookupEnd", "connectStart", "connectEnd", "secureConnectionStart", "requestStart",
                    "responseStart", "responseEnd", "transferSize", "encodedBodySize", "decodedBodySize",
                    "deliveryType", "responseStatus"
                ]
            ]
        })
    );
}

/// fetch() resource timing, including a fetch that fails before a response.
#[tokio::test]
async fn resource_timing_like_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    // Expected output from Node 22.22.2.
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const http = require("http");
const { performance, PerformanceObserver, PerformanceResourceTiming } = require("perf_hooks");
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("resource timing");
const server = http.createServer((req, res) => res.end(req.url === "/big" ? "x".repeat(1000) : "ok"));
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const { port } = server.address();
const seen = [];
let done;
const observed = new Promise((resolve) => (done = resolve));
const observer = new PerformanceObserver((list) => {
  seen.push(...list.getEntries());
  if (seen.length === 4) done();
});
observer.observe({ type: "resource" });
await (await fetch(`http://127.0.0.1:${port}/big`)).text();
await (await fetch(`http://127.0.0.1:${port}/x?y`, { method: "POST", body: "abc" })).text();
const closed = net => new Promise((resolve) => net.close(resolve));
stage("failed fetch");
const refused = require("net").createServer();
await new Promise((resolve) => refused.listen(0, "127.0.0.1", resolve));
const refusedPort = refused.address().port;
await closed(refused);
const failure = await fetch(`http://127.0.0.1:${refusedPort}/`).then(() => "ok", (error) => error.name);
await (await fetch(`http://127.0.0.1:${port}/missing`)).arrayBuffer();
stage("resource delivery");
await observed;
observer.disconnect();
const entries = performance.getEntriesByType("resource");
const exact = ["transferSize", "encodedBodySize", "decodedBodySize", "responseStatus", "workerStart", "redirectStart", "redirectEnd"];
const shape = (entry) => Object.fromEntries(Object.entries(entry.toJSON()).map(([key, value]) => [key, typeof value === "number" && !exact.includes(key) ? (value > 0 ? "positive" : value) : value]).filter(([key]) => key !== "name"));
const out = {
  failure,
  count: [entries.length, seen.length],
  list: entries.map((entry) => [entry.name.replace(String(port), "PORT").replace(String(refusedPort), "REFUSED"), shape(entry)]).sort(),
  proto: Object.getOwnPropertyNames(PerformanceResourceTiming.prototype),
  instance: entries[0] instanceof PerformanceResourceTiming,
  tag: Object.prototype.toString.call(entries[0]),
  ownKeys: Object.keys(entries[0]),
};
performance.clearResourceTimings();
out.cleared = [performance.getEntriesByType("resource").length, typeof performance.markResourceTiming, typeof performance.setResourceTimingBufferSize];
server.close();
return out;
"#,
        30,
    )
    .await;
    assert_eq!(
        actual,
        json!({
            "failure": "TypeError",
            "count": [4, 4],
            "list": [
                [
                    "http://127.0.0.1:PORT/big",
                    {
                        "entryType": "resource",
                        "startTime": "positive",
                        "duration": "positive",
                        "initiatorType": "fetch",
                        "workerStart": 0,
                        "redirectStart": 0,
                        "redirectEnd": 0,
                        "fetchStart": "positive",
                        "domainLookupStart": "positive",
                        "domainLookupEnd": "positive",
                        "connectStart": "positive",
                        "connectEnd": "positive",
                        "secureConnectionStart": "positive",
                        "requestStart": "positive",
                        "responseStart": "positive",
                        "responseEnd": "positive",
                        "transferSize": 1300,
                        "encodedBodySize": 1000,
                        "decodedBodySize": 1000,
                        "deliveryType": ""
                    }
                ],
                [
                    "http://127.0.0.1:PORT/missing",
                    {
                        "entryType": "resource",
                        "startTime": "positive",
                        "duration": "positive",
                        "initiatorType": "fetch",
                        "workerStart": 0,
                        "redirectStart": 0,
                        "redirectEnd": 0,
                        "fetchStart": "positive",
                        "domainLookupStart": "positive",
                        "domainLookupEnd": "positive",
                        "connectStart": "positive",
                        "connectEnd": "positive",
                        "secureConnectionStart": "positive",
                        "requestStart": "positive",
                        "responseStart": "positive",
                        "responseEnd": "positive",
                        "transferSize": 302,
                        "encodedBodySize": 2,
                        "decodedBodySize": 2,
                        "deliveryType": ""
                    }
                ],
                [
                    "http://127.0.0.1:PORT/x?y",
                    {
                        "entryType": "resource",
                        "startTime": "positive",
                        "duration": "positive",
                        "initiatorType": "fetch",
                        "workerStart": 0,
                        "redirectStart": 0,
                        "redirectEnd": 0,
                        "fetchStart": "positive",
                        "domainLookupStart": "positive",
                        "domainLookupEnd": "positive",
                        "connectStart": "positive",
                        "connectEnd": "positive",
                        "secureConnectionStart": "positive",
                        "requestStart": "positive",
                        "responseStart": "positive",
                        "responseEnd": "positive",
                        "transferSize": 302,
                        "encodedBodySize": 2,
                        "decodedBodySize": 2,
                        "deliveryType": ""
                    }
                ],
                [
                    "http://127.0.0.1:REFUSED/",
                    {
                        "entryType": "resource",
                        "startTime": "positive",
                        "duration": "positive",
                        "initiatorType": "fetch",
                        "workerStart": 0,
                        "redirectStart": 0,
                        "redirectEnd": 0,
                        "fetchStart": "positive",
                        "requestStart": 0,
                        "responseStart": 0,
                        "responseEnd": "positive",
                        "transferSize": 300,
                        "encodedBodySize": 0,
                        "decodedBodySize": 0,
                        "deliveryType": ""
                    }
                ]
            ],
            "proto": [
                "constructor", "name", "startTime", "duration", "initiatorType", "workerStart",
                "redirectStart", "redirectEnd", "fetchStart", "domainLookupStart", "domainLookupEnd",
                "connectStart", "connectEnd", "secureConnectionStart", "nextHopProtocol", "requestStart",
                "responseStart", "responseEnd", "encodedBodySize", "decodedBodySize", "transferSize",
                "deliveryType", "responseStatus", "toJSON"
            ],
            "instance": true,
            "tag": "[object PerformanceResourceTiming]",
            "ownKeys": [],
            "cleared": [0, "function", "function"]
        })
    );
}
