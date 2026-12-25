// Raw requests, many malformed, sent to http servers with strict and lenient (insecureHTTPParser)
// parsing. Each case records the clientError a listener sees, then the bytes a server without a
// listener answers with. The test compares the result with Node's.
const http = require("node:http");
const net = require("node:net");
const fs = require("node:fs");
const path = require("node:path");
const stage = (text) => fs.appendFileSync(path.join(__dirname, "stage"), `${text}\n`);
const big = (count) => "a".repeat(count);
const chunked = "POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n";
const cases = {
  ok: "GET /a?b HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
  leadingCrlf: "\r\nGET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
  lfOnly: "GET / HTTP/1.1\nHost: x\nConnection: close\n\n",
  crWithoutLf: "GET / HTTP/1.1\rHost: x\r\nConnection: close\r\n\r\n",
  obsFold: "GET / HTTP/1.1\r\nHost: x\r\nX-A: a\r\n  b\r\nConnection: close\r\n\r\n",
  badMethod: "BAD\x01 / HTTP/1.1\r\n\r\n",
  unknownMethod: "FOO / HTTP/1.1\r\n\r\n",
  lowerMethod: "get / HTTP/1.1\r\n\r\n",
  version20: "GET / HTTP/2.0\r\n\r\n",
  version09: "GET /\r\n\r\n",
  version12: "GET / HTTP/1.2\r\nHost: x\r\nConnection: close\r\n\r\n",
  versionSpace: "GET / HTTP/1.1 \r\n\r\n",
  urlDel: "GET /\x7f HTTP/1.1\r\n\r\n",
  urlHighByte: "GET /caf\xe9 HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
  doubleSpace: "GET  / HTTP/1.1\r\n\r\n",
  absoluteUrl: "GET http://a.b/c?d HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
  noColon: "GET / HTTP/1.1\r\nHost: x\r\nBad Header\r\n\r\n",
  spaceBeforeColon: "GET / HTTP/1.1\r\nHost : x\r\n\r\n",
  spaceInName: "GET / HTTP/1.1\r\nX Y: 1\r\n\r\n",
  emptyName: "GET / HTTP/1.1\r\n: v\r\n\r\n",
  nulInValue: "GET / HTTP/1.1\r\nHost: x\r\nX: a\x00b\r\nConnection: close\r\n\r\n",
  ctlInValue: "GET / HTTP/1.1\r\nHost: x\r\nX: a\x01b\r\nConnection: close\r\n\r\n",
  delInValue: "GET / HTTP/1.1\r\nHost: x\r\nX: a\x7fb\r\nConnection: close\r\n\r\n",
  tabsInValue: "GET / HTTP/1.1\r\nHost: x\r\nX:\tv \t\r\nConnection: close\r\n\r\n",
  latin1Value: "GET / HTTP/1.1\r\nHost: x\r\nX: caf\xe9\r\nConnection: close\r\n\r\n",
  missingHost: "GET / HTTP/1.1\r\n\r\n",
  http10: "GET / HTTP/1.0\r\n\r\n",
  clDuplicate: "POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab",
  clInvalid: "POST / HTTP/1.1\r\nHost: x\r\nContent-Length: abc\r\n\r\n",
  clNegative: "POST / HTTP/1.1\r\nHost: x\r\nContent-Length: -1\r\n\r\n",
  clOverflow: "POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 99999999999999999999\r\n\r\n",
  clWithTe: "POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n0\r\n\r\n",
  // Lenient parsing reads these bodies to the end of the connection.
  teGzip: ["POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: gzip\r\nConnection: close\r\n\r\nabc", true],
  teChunkedGzip: ["POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked, gzip\r\nConnection: close\r\n\r\nabc", true],
  badChunkSize: `${chunked}\r\nzz\r\n`,
  chunkSizeSpace: `${chunked}Connection: close\r\n\r\n1 \r\na\r\n0\r\n\r\n`,
  chunkMissingCrlf: [`${chunked}\r\n1\r\nab\r\n0\r\n\r\n`, true],
  chunkLfOnly: [`${chunked}Connection: close\r\n\r\n1\na\n0\n\n`, true],
  chunkExtension: `${chunked}Connection: close\r\n\r\n1;name=value;q="x"\r\na\r\n0\r\n\r\n`,
  chunkExtensionOverflow: `${chunked}\r\n1;${big(17000)}\r\na\r\n0\r\n\r\n`,
  headerOverflow: `GET / HTTP/1.1\r\nHost: x\r\nX: ${big(17000)}\r\n\r\n`,
  urlOverflow: `GET /${big(17000)} HTTP/1.1\r\n\r\n`,
  manyHeaders: `GET / HTTP/1.1\r\nHost: x\r\n${Array.from({ length: 40 }, (_, i) => `H${i}: ${i}\r\n`).join("")}Connection: close\r\n\r\n`,
  trailers: `${chunked}Connection: close\r\n\r\n1\r\na\r\n0\r\nT: 1\r\nU: 2\r\n\r\n`,
  badTrailer: `${chunked}\r\n1\r\na\r\n0\r\nBad Trailer\r\n\r\n`,
  pipelinedGarbage: "GET /1 HTTP/1.1\r\nHost: x\r\n\r\nGARBAGE\r\n\r\n",
  dataAfterClose: "GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\nGET /2 HTTP/1.1\r\nHost: x\r\n\r\n",
  connectNoListener: "CONNECT a:443 HTTP/1.1\r\nHost: a:443\r\n\r\n",
  upgradeNoListener: "GET / HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade, close\r\n\r\n",
  pri: "PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n",
  expectUnknown: "GET / HTTP/1.1\r\nHost: x\r\nExpect: foo\r\nConnection: close\r\n\r\n",
  partialHeadEof: ["GET / HTTP/1.1\r\nHost:", true],
  partialBodyEof: ["POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 10\r\n\r\nabc", true],
  partialChunkEof: [`${chunked}\r\n5\r\nab`, true],
  emptyEof: ["", true],
};

let log = [];
function handler(req, res) {
  log.push(["request", req.method, req.url, req.httpVersion, req.rawHeaders, req.upgrade]);
  let body = "";
  req.setEncoding("latin1");
  req.on("data", (chunk) => (body += chunk));
  req.on("aborted", () => log.push(["aborted"]));
  req.on("error", (error) => log.push(["requestError", error.code, error.message]));
  req.on("end", () => {
    log.push(["end", body, req.rawTrailers]);
    res.sendDate = false;
    res.end("ok");
  });
}
function listen(options, withListener) {
  const server = http.createServer(options, handler);
  if (withListener) {
    server.on("clientError", (error, socket) => {
      const raw = error.rawPacket;
      // A request longer than a TCP segment can reach the parser in several reads, and bytesParsed
      // and rawPacket cover the last one; what the parser left unread is the same however it splits.
      const unread = Buffer.isBuffer(raw) ? [raw.length - error.bytesParsed, raw.toString("latin1").slice(error.bytesParsed).slice(0, 80)] : [error.bytesParsed, raw];
      log.push(["clientError", Object.keys(error), error.message, error.code, error.reason, ...unread]);
      socket.end("HTTP/1.1 400 Bad Request\r\n\r\n");
    });
  }
  return new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve(server)));
}
// Settles once both ends of the connection have closed, so every server event belongs to its case.
function exchange(server, text, end) {
  const served = new Promise((resolve) => server.once("connection", (socket) => socket.once("close", resolve)));
  const answered = new Promise((resolve) => {
    const chunks = [];
    const socket = net.connect(server.address().port, "127.0.0.1", () => {
      socket.write(Buffer.from(text, "latin1"));
      if (end) socket.end();
    });
    socket.on("data", (chunk) => chunks.push(chunk));
    socket.on("error", (error) => chunks.push(Buffer.from(`<${error.code}>`)));
    socket.on("close", () => resolve(Buffer.concat(chunks).toString("latin1").replace(/\r\nDate: [^\r]*/, "\r\nDate: -")));
  });
  return Promise.all([answered, served]).then(([response]) => response);
}

const out = {};
for (const lenient of [false, true]) {
  const options = lenient ? { insecureHTTPParser: true } : {};
  const listening = await listen(options, true);
  const silent = await listen(options, false);
  for (const [name, value] of Object.entries(cases)) {
    stage(`${lenient} ${name}`);
    const [text, end] = Array.isArray(value) ? value : [value, false];
    log = [];
    await exchange(listening, text, end);
    const events = log;
    log = [];
    const response = await exchange(silent, text, end);
    out[`${lenient ? "lenient" : "strict"} ${name}`] = { events, silentEvents: log.filter((entry) => entry[0] !== "clientError"), response };
  }
  listening.close();
  silent.close();
}
return out;
