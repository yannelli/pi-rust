// Server headersTimeout and requestTimeout, which the server checks every connectionsCheckingInterval,
// and closeIdleConnections/closeAllConnections over the same connection lists. Nothing waits a fixed
// time: each step waits for its connection to close. The test compares the result with Node's.
const http = require("node:http");
const net = require("node:net");
const fs = require("node:fs");
const path = require("node:path");
const stage = (text) => fs.appendFileSync(path.join(__dirname, "stage"), `${text}\n`);
const options = { headersTimeout: 300, requestTimeout: 600, connectionsCheckingInterval: 20, keepAliveTimeout: 900, keepAliveTimeoutBuffer: 0 };
let log = [];
function handler(req, res) {
  log.push(["request", req.method, req.url]);
  req.on("aborted", () => log.push(["aborted"]));
  req.on("error", (error) => log.push(["requestError", error.code, error.message]));
  req.resume();
  req.on("end", () => {
    res.sendDate = false;
    res.end("ok");
  });
}
function listen(withListener) {
  const server = http.createServer(options, handler);
  if (withListener) {
    server.on("clientError", (error, socket) => {
      log.push(["clientError", Object.keys(error), error.name, error.code, error.message]);
      socket.end("HTTP/1.1 400 Bad Request\r\n\r\n");
    });
  }
  return new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve(server)));
}
// Sends `text`, then resolves with what came back once both ends of the connection have closed.
function exchange(server, text) {
  const served = new Promise((resolve) => server.once("connection", (socket) => socket.once("close", resolve)));
  const answered = new Promise((resolve) => {
    const chunks = [];
    const socket = net.connect(server.address().port, "127.0.0.1", () => socket.write(text));
    socket.on("data", (chunk) => chunks.push(chunk));
    socket.on("error", (error) => chunks.push(Buffer.from(`<${error.code}>`)));
    socket.on("close", () => resolve(Buffer.concat(chunks).toString("latin1")));
  });
  return Promise.all([answered, served]).then(([response]) => response);
}

const cases = {
  silent: "",
  partialHead: "GET / HTTP/1.1\r\nHost: x\r\n",
  partialBody: "POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 10\r\n\r\nabc",
  idleKeepAlive: "GET /done HTTP/1.1\r\nHost: x\r\n\r\n",
  keepAliveThenPartial: "GET /first HTTP/1.1\r\nHost: x\r\n\r\nGET /second HTTP/1.1\r\n",
};
const out = { settings: [] };
const listening = await listen(true);
const silent = await listen(false);
out.settings.push([silent.headersTimeout, silent.requestTimeout, silent.keepAliveTimeout, silent.connectionsCheckingInterval]);
for (const [name, text] of Object.entries(cases)) {
  stage(name);
  log = [];
  await exchange(listening, text);
  const events = log;
  log = [];
  const response = await exchange(silent, text);
  out[name] = { events, silentEvents: log, response };
}

// closeIdleConnections closes the idle connection and keeps the one inside a request; then
// closeAllConnections closes that one too.
stage("close connections");
const closed = [];
log = [];
const server = http.createServer({ ...options, headersTimeout: 0, requestTimeout: 0 }, handler);
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
// Resolves once the connection has closed at both ends; `ready` runs on the first answer or request.
const open = (label, text, ready) => {
  const served = new Promise((resolve) => server.once("connection", (socket) => socket.once("close", resolve)));
  const socket = net.connect(server.address().port, "127.0.0.1", () => socket.write(text));
  socket.on("data", (chunk) => {
    closed.push([label, "data", chunk.toString("latin1").split("\r\n")[0]]);
    ready();
  });
  socket.on("error", () => {});
  const ended = new Promise((resolve) => socket.on("close", () => {
    closed.push([label, "close"]);
    resolve();
  }));
  return Promise.all([ended, served]);
};
let answered;
const idleAnswered = new Promise((resolve) => (answered = resolve));
const idle = open("idle", "GET /idle HTTP/1.1\r\nHost: x\r\n\r\n", () => answered());
await idleAnswered;
const requestSeen = new Promise((resolve) => server.once("request", resolve));
const busy = open("busy", "POST /busy HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nab", () => {});
await requestSeen;
server.closeIdleConnections();
await idle;
closed.push(["closeAll"]);
server.closeAllConnections();
await busy;
out.closeConnections = { closed, events: log };
server.close();
listening.close();
silent.close();
return out;
