//! perf_hooks entries for http and http2 requests, sessions, and streams, and when fetch entries come.

use crate::common;

use common::*;
use serde_json::json;

/// HttpClient and HttpRequest entries with their request and response details.
#[tokio::test]
async fn http_perf_entries_like_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    // Expected output from Node 22.22.2.
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const http = require("http");
const { PerformanceObserver } = require("perf_hooks");
const entries = [];
let done;
const finished = new Promise((resolve) => (done = resolve));
const observer = new PerformanceObserver((list) => {
  entries.push(...list.getEntries());
  if (entries.length === 2) done();
});
observer.observe({ entryTypes: ["http"] });
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("HTTP start");
const server = http.createServer((req, res) => {
  res.setHeader("x-test", "1");
  res.writeHead(201, { "content-type": "text/plain" });
  res.end("ok");
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const { port } = server.address();
await new Promise((resolve) => {
  const req = http.request({ host: "127.0.0.1", port, path: "/a?b=1", method: "POST", headers: { "x-req": "y" } }, (res) => res.resume().on("end", resolve));
  req.end("body");
});
server.close();
await finished;
observer.disconnect();
stage("HTTP complete");
const out = entries.map((entry) => {
  const json = entry.toJSON();
  const detail = JSON.parse(JSON.stringify(json.detail));
  delete detail.req.headers.host;
  delete detail.res.headers.date;
  detail.req.headers = Object.fromEntries(Object.entries(detail.req.headers).sort());
  return {
    constructor: entry.constructor.name,
    name: json.name,
    entryType: json.entryType,
    keys: Object.keys(json),
    ownKeys: Reflect.ownKeys(entry).map(String),
    protoKeys: Reflect.ownKeys(Object.getPrototypeOf(entry)).map(String),
    detail,
    times: [json.startTime > 0, json.duration >= 0],
  };
});
out.sort((a, b) => (a.name < b.name ? -1 : 1));
out.push([typeof http.ClientRequest.prototype._finish, typeof http.ServerResponse.prototype._finish, typeof http.OutgoingMessage.prototype._finish]);
return out;
"#,
        30,
    )
    .await;
    assert_eq!(
        actual,
        json!([
            {
                "constructor": "PerformanceNodeEntry",
                "name": "HttpClient",
                "entryType": "http",
                "keys": ["name", "entryType", "startTime", "duration", "detail"],
                "ownKeys": [
                    "Symbol(PerformanceEntry.Name)", "Symbol(PerformanceEntry.EntryType)",
                    "Symbol(PerformanceEntry.StartTime)", "Symbol(PerformanceEntry.Duration)",
                    "Symbol(NodePerformanceEntry.Detail)"
                ],
                "protoKeys": ["constructor", "detail", "toJSON"],
                "detail": {
                    "req": {"method": "POST", "url": "http://127.0.0.1/a?b=1", "headers": {"x-req": "y"}},
                    "res": {
                        "statusCode": 201,
                        "statusMessage": "Created",
                        "headers": {
                            "x-test": "1",
                            "content-type": "text/plain",
                            "connection": "keep-alive",
                            "keep-alive": "timeout=5",
                            "transfer-encoding": "chunked"
                        }
                    }
                },
                "times": [true, true]
            },
            {
                "constructor": "PerformanceNodeEntry",
                "name": "HttpRequest",
                "entryType": "http",
                "keys": ["name", "entryType", "startTime", "duration", "detail"],
                "ownKeys": [
                    "Symbol(PerformanceEntry.Name)", "Symbol(PerformanceEntry.EntryType)",
                    "Symbol(PerformanceEntry.StartTime)", "Symbol(PerformanceEntry.Duration)",
                    "Symbol(NodePerformanceEntry.Detail)"
                ],
                "protoKeys": ["constructor", "detail", "toJSON"],
                "detail": {
                    "req": {
                        "method": "POST",
                        "url": "/a?b=1",
                        "headers": {"connection": "keep-alive", "content-length": "4", "x-req": "y"}
                    },
                    "res": {
                        "statusCode": 201,
                        "statusMessage": "Created",
                        "headers": {"x-test": "1", "content-type": "text/plain"}
                    }
                },
                "times": [true, true]
            },
            ["function", "function", "function"]
        ])
    );
}

/// Http2Stream and Http2Session statistics.
#[tokio::test]
async fn http2_perf_entries_like_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    // Expected output from Node 22.22.2.
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const http2 = require("http2");
const { PerformanceObserver } = require("perf_hooks");
const entries = [];
let done;
const finished = new Promise((resolve) => (done = resolve));
const observer = new PerformanceObserver((list) => {
  entries.push(...list.getEntries());
  if (entries.length === 6) done();
});
observer.observe({ type: "http2" });
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("HTTP/2 start");
const server = http2.createServer();
const serverStreams = [];
server.on("stream", (stream) => {
  serverStreams.push(new Promise((resolve) => stream.on("close", resolve)));
  stream.respond({ ":status": 200, "content-type": "text/plain" });
  stream.end("hello world");
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const client = http2.connect(`http://127.0.0.1:${server.address().port}`);
await new Promise((resolve) => client.once("connect", resolve));
await new Promise((resolve, reject) => client.ping((error) => (error ? reject(error) : resolve())));
stage("HTTP/2 requests");
const post = client.request({ ":path": "/", ":method": "POST" });
post.end("abc");
await new Promise((resolve) => post.resume().on("end", resolve));
// The second request starts while the first stream is still open on the client.
await new Promise((resolve) => client.request({ ":path": "/two" }).resume().on("end", resolve));
// The server closes the POST stream even though nothing read its body.
stage("HTTP/2 close");
await Promise.all(serverStreams);
await new Promise((resolve) => client.close(resolve));
server.close();
await finished;
observer.disconnect();
// A session's byte and frame counts depend on the HTTP/2 library, so only stream counts are exact.
// Whether the server's first stream is gone when the second arrives is a race.
const kind = (key, value, session) => {
  if (typeof value !== "number") return value;
  if (key === "maxConcurrentStreams" && session === "server") return value >= 1 ? "positive" : value;
  if (key.startsWith("timeTo")) return value > 1e9 ? "never" : value >= 0 ? "ms" : "negative";
  if (key === "pingRTT" || key === "streamAverageDuration") return value > 0 ? "positive" : value;
  if (session && /^(bytes|frames)/.test(key)) return value > 0 ? "positive" : value;
  return value;
};
const summary = entries.map((entry) => {
  const detail = entry.detail;
  return {
    name: entry.name,
    entryType: entry.entryType,
    constructor: entry.constructor.name,
    keys: Object.keys(entry),
    accessor: typeof Object.getOwnPropertyDescriptor(entry, Object.keys(entry)[0]).get,
    detail: Object.fromEntries(Object.entries(detail).map(([key, value]) => [key, kind(key, value, entry.name === "Http2Session" && detail.type)])),
    times: [entry.startTime > 0, entry.duration > 0],
  };
});
summary.sort((a, b) => JSON.stringify([a.name, a.detail.type, a.detail.id, a.detail.bytesRead]) < JSON.stringify([b.name, b.detail.type, b.detail.id, b.detail.bytesRead]) ? -1 : 1);
return summary;
"#,
        30,
    )
    .await;
    assert_eq!(
        actual,
        json!([
            {
                "name": "Http2Session",
                "entryType": "http2",
                "constructor": "PerformanceNodeEntry",
                "keys": [
                    "bytesWritten", "bytesRead", "framesReceived", "framesSent", "maxConcurrentStreams",
                    "pingRTT", "streamAverageDuration", "streamCount", "type"
                ],
                "accessor": "function",
                "detail": {
                    "bytesWritten": "positive",
                    "bytesRead": "positive",
                    "framesReceived": "positive",
                    "framesSent": "positive",
                    "maxConcurrentStreams": 2,
                    "pingRTT": "positive",
                    "streamAverageDuration": "positive",
                    "streamCount": 2,
                    "type": "client"
                },
                "times": [true, true]
            },
            {
                "name": "Http2Session",
                "entryType": "http2",
                "constructor": "PerformanceNodeEntry",
                "keys": [
                    "bytesWritten", "bytesRead", "framesReceived", "framesSent", "maxConcurrentStreams",
                    "pingRTT", "streamAverageDuration", "streamCount", "type"
                ],
                "accessor": "function",
                "detail": {
                    "bytesWritten": "positive",
                    "bytesRead": "positive",
                    "framesReceived": "positive",
                    "framesSent": "positive",
                    "maxConcurrentStreams": "positive",
                    "pingRTT": 0,
                    "streamAverageDuration": "positive",
                    "streamCount": 2,
                    "type": "server"
                },
                "times": [true, true]
            },
            {
                "name": "Http2Stream",
                "entryType": "http2",
                "constructor": "PerformanceNodeEntry",
                "keys": [
                    "bytesRead", "bytesWritten", "id", "timeToFirstByte", "timeToFirstByteSent",
                    "timeToFirstHeader"
                ],
                "accessor": "function",
                "detail": {
                    "bytesRead": 11,
                    "bytesWritten": 3,
                    "id": 1,
                    "timeToFirstByte": "never",
                    "timeToFirstByteSent": "ms",
                    "timeToFirstHeader": "ms"
                },
                "times": [true, true]
            },
            {
                "name": "Http2Stream",
                "entryType": "http2",
                "constructor": "PerformanceNodeEntry",
                "keys": [
                    "bytesRead", "bytesWritten", "id", "timeToFirstByte", "timeToFirstByteSent",
                    "timeToFirstHeader"
                ],
                "accessor": "function",
                "detail": {
                    "bytesRead": 3,
                    "bytesWritten": 11,
                    "id": 1,
                    "timeToFirstByte": "never",
                    "timeToFirstByteSent": "ms",
                    "timeToFirstHeader": "ms"
                },
                "times": [true, true]
            },
            {
                "name": "Http2Stream",
                "entryType": "http2",
                "constructor": "PerformanceNodeEntry",
                "keys": [
                    "bytesRead", "bytesWritten", "id", "timeToFirstByte", "timeToFirstByteSent",
                    "timeToFirstHeader"
                ],
                "accessor": "function",
                "detail": {
                    "bytesRead": 0,
                    "bytesWritten": 11,
                    "id": 3,
                    "timeToFirstByte": "never",
                    "timeToFirstByteSent": "ms",
                    "timeToFirstHeader": "ms"
                },
                "times": [true, true]
            },
            {
                "name": "Http2Stream",
                "entryType": "http2",
                "constructor": "PerformanceNodeEntry",
                "keys": [
                    "bytesRead", "bytesWritten", "id", "timeToFirstByte", "timeToFirstByteSent",
                    "timeToFirstHeader"
                ],
                "accessor": "function",
                "detail": {
                    "bytesRead": 11,
                    "bytesWritten": 0,
                    "id": 3,
                    "timeToFirstByte": "never",
                    "timeToFirstByteSent": "never",
                    "timeToFirstHeader": "ms"
                },
                "times": [true, true]
            }
        ])
    );
}

/// Resource entries of fetches made before anything reads the timeline, and past its buffer size.
#[tokio::test]
async fn fetch_entries_before_the_timeline_loads_like_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    // Expected output from Node 22.22.2.
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("early fetch");
// Resource entries made before anything reads the timeline, when they come, and past the
// buffer size.
const http = require("http");
const server = http.createServer((req, res) => res.end("ok"));
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const { port } = server.address();
const names = (entries) => entries.map((entry) => entry.name.replace(String(port), "PORT"));
const turn = () => new Promise((resolve) => setImmediate(resolve));
for (let index = 0; index < 2; index++) {
  await (await fetch(`http://127.0.0.1:${port}/early${index}`)).text();
  await turn();
}
await (await fetch(`http://127.0.0.1:${port}/early2`)).text();
const out = { afterText: names(globalThis.performance.getEntriesByType("resource")) };
const seen = [];
const observer = new PerformanceObserver((list) => seen.push(...names(list.getEntries())));
observer.observe({ type: "resource", buffered: true });
await turn();
observer.disconnect();
out.seen = seen;
stage("body stream");
const reader = (await fetch(`http://127.0.0.1:${port}/reader`)).body.getReader();
while (!(await reader.read()).done);
out.afterRead = performance.getEntriesByType("resource").length;
await turn();
out.afterTurn = performance.getEntriesByType("resource").length;
performance.clearResourceTimings();
let full = 0;
performance.onresourcetimingbufferfull = () => full++;
stage("resource buffer limit");
for (let index = 0; index < 255; index++) {
  await (await fetch(`http://127.0.0.1:${port}/many${index}`)).arrayBuffer();
  await turn();
}
await turn();
Object.assign(out, { many: performance.getEntriesByType("resource").length, full });
server.close();
return out;
"#,
        60,
    )
    .await;
    assert_eq!(
        actual,
        json!({
            "afterText": ["http://127.0.0.1:PORT/early0", "http://127.0.0.1:PORT/early1"],
            "seen": ["http://127.0.0.1:PORT/early0", "http://127.0.0.1:PORT/early1", "http://127.0.0.1:PORT/early2"],
            "afterRead": 3,
            "afterTurn": 4,
            "many": 250,
            "full": 5
        })
    );
}

/// The onresourcetimingbufferfull handler and listeners that wait for fetch entries past the buffer size.
#[tokio::test]
async fn buffer_full_handlers_before_the_timeline_loads_like_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    // Expected output from Node 22.22.2.
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("buffer event listeners");
// The onresourcetimingbufferfull handler, which works as Node's defineEventHandler, and
// 'resourcetimingbufferfull' listeners added before anything reads the timeline.
const http = require("http");
const server = http.createServer((req, res) => res.end("ok"));
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const { port } = server.address();
const turn = () => new Promise((resolve) => setImmediate(resolve));
const { get, set } = Object.getOwnPropertyDescriptor(Performance.prototype, "onresourcetimingbufferfull");
const out = { accessors: [get.name, set.name, performance.onresourcetimingbufferfull] };
performance.onresourcetimingbufferfull = 5;
out.accessors.push(performance.onresourcetimingbufferfull);
const events = [];
performance.addEventListener("resourcetimingbufferfull", (event) => events.push(["listener", event.type]));
performance.onresourcetimingbufferfull = function (event) {
  events.push(["handler", this === performance, event.type]);
};
stage("buffer full event");
for (let index = 0; index < 253; index++) {
  await (await fetch(`http://127.0.0.1:${port}/a${index}`)).arrayBuffer();
  await turn();
}
await turn();
Object.assign(out, { events: events.length, first: events.slice(0, 2), count: performance.getEntriesByType("resource").length });
performance.onresourcetimingbufferfull = null;
performance.dispatchEvent(new Event("resourcetimingbufferfull"));
out.afterNull = events.slice(out.events);
performance.clearResourceTimings();
server.close();
return out;
"#,
        60,
    )
    .await;
    assert_eq!(
        actual,
        json!({
            "accessors": ["get onresourcetimingbufferfull", "set onresourcetimingbufferfull", null, 5],
            "events": 6,
            "first": [["handler", true, "resourcetimingbufferfull"], ["listener", "resourcetimingbufferfull"]],
            "count": 250,
            "afterNull": [["listener", "resourcetimingbufferfull"]]
        })
    );
}
