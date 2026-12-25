// The perf_hooks 'http', 'net', and 'dns' entries, made as Node's http, net, and dns make them
// while their type is observed. internal/perf_observers sets these as internal.perfNet with the
// first such observer, so the modules that call them load nothing before.
const { hasObserver, startPerf, stopPerf } = require("internal/perf_observers");

const kServerResponseStatistics = Symbol("ServerResponseStatistics");
const kClientRequestStatistics = Symbol("ClientRequestStatistics");
const kPerfConnect = Symbol("kPerfHooksNetConnectContext");
const kPerfDns = Symbol("kPerfHooksDnsContext");
const headersOf = (message) => (typeof message.getHeaders === "function" ? message.getHeaders() : {});

function serverStart(res, req) {
  if (!hasObserver("http")) return;
  const detail = { req: { method: req.method, url: req.url, headers: req.headers } };
  startPerf(res, kServerResponseStatistics, { type: "http", name: "HttpRequest", detail });
}

function serverFinish(res) {
  if (!res[kServerResponseStatistics] || !hasObserver("http")) return;
  const detail = { res: { statusCode: res.statusCode, statusMessage: res.statusMessage, headers: headersOf(res) } };
  stopPerf(res, kServerResponseStatistics, { detail });
}

function clientStart(req) {
  if (!hasObserver("http")) return;
  const detail = { req: { method: req.method, url: `${req.protocol}//${req.host}${req.path}`, headers: headersOf(req) } };
  startPerf(req, kClientRequestStatistics, { type: "http", name: "HttpClient", detail });
}

function clientResponse(req, res) {
  if (!req[kClientRequestStatistics] || !hasObserver("http")) return;
  const { statusCode, statusMessage, headers } = res;
  stopPerf(req, kClientRequestStatistics, { detail: { res: { statusCode, statusMessage, headers } } });
}

// A socket starts connecting to its only address.
function connectStart(socket, addresses) {
  if (addresses?.length !== 1 || !hasObserver("net")) return;
  const [host, port] = addresses[0];
  startPerf(socket, kPerfConnect, { type: "net", name: "connect", detail: { host, port } });
}

// Around the 'connect' event. Like Node's afterConnectMultiple, a connection that tried several
// addresses times only the last.
function connecting(socket) {
  if (socket[kPerfConnect] !== undefined || !socket._remote || !hasObserver("net")) return;
  const detail = { host: socket._remote.address, port: socket._remote.port };
  startPerf(socket, kPerfConnect, { type: "net", name: "connect", detail });
}

function connected(socket) {
  if (socket[kPerfConnect] && hasObserver("net")) stopPerf(socket, kPerfConnect);
}

function dnsStart(name, detail) {
  if (!hasObserver("dns")) return undefined;
  const context = {};
  startPerf(context, kPerfDns, { type: "dns", name, detail });
  return context;
}

function dnsLookup(hostname, { family, hints, order }) {
  return dnsStart("lookup", { hostname, family, hints, verbatim: order === "verbatim", order });
}

// Node reports the result after the callback runs.
function dnsStop(context, detail) {
  queueMicrotask(() => {
    if (hasObserver("dns")) stopPerf(context, kPerfDns, { detail });
  });
}

module.exports = {
  serverStart, serverFinish, clientStart, clientResponse, connectStart, connecting, connected, dnsStart, dnsLookup, dnsStop,
};
