// Raw responses, many malformed, answered to http.request with strict and lenient
// (insecureHTTPParser) parsing. Each case records the request's and the response's events. The test
// compares the result with Node's. The two lists stay apart because pi's sockets emit 'close' before
// already queued ticks, a turn earlier than Node's, which moves the request's 'close' among the
// response's events.
const http = require("node:http");
const net = require("node:net");
const fs = require("node:fs");
const path = require("node:path");
const stage = (text) => fs.appendFileSync(path.join(__dirname, "stage"), `${text}\n`);
// Each case is [response, close]: whether the server ends the connection after answering.
const cases = {
  ok: ["HTTP/1.1 200 OK\r\nContent-Length: 2\r\nX-A: 1\r\nX-A: 2\r\n\r\nhi", false],
  reason: ["HTTP/1.1 299 Odd Reason \r\nContent-Length: 0\r\n\r\n", false],
  emptyReason: ["HTTP/1.1 200\r\nContent-Length: 0\r\n\r\n", false],
  http10: ["HTTP/1.0 200 OK\r\n\r\nuntil close", true],
  untilClose: ["HTTP/1.1 200 OK\r\n\r\nuntil close", true],
  lfOnly: ["HTTP/1.1 200 OK\nContent-Length: 1\n\nx", false],
  obsFold: ["HTTP/1.1 200 OK\r\nX-A: a\r\n  b\r\nContent-Length: 0\r\n\r\n", false],
  badStatus: ["HTTP/1.1 abc OK\r\n\r\n", true],
  longStatus: ["HTTP/1.1 2000 OK\r\n\r\n", true],
  status999: ["HTTP/1.1 999 Big\r\nContent-Length: 0\r\n\r\n", false],
  badVersion: ["HTTP/2.0 200 OK\r\n\r\n", true],
  garbage: ["hello\r\n\r\n", true],
  noColon: ["HTTP/1.1 200 OK\r\nBad Header\r\n\r\n", true],
  nulInValue: ["HTTP/1.1 200 OK\r\nX: a\x00b\r\nContent-Length: 0\r\n\r\n", true],
  latin1Value: ["HTTP/1.1 200 OK\r\nX: caf\xe9\r\nContent-Length: 0\r\n\r\n", false],
  clDuplicate: ["HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab", true],
  clInvalid: ["HTTP/1.1 200 OK\r\nContent-Length: x\r\n\r\n", true],
  clNegative: ["HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\n", true],
  clWithTe: ["HTTP/1.1 200 OK\r\nContent-Length: 5\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\n0\r\n\r\n", true],
  teGzip: ["HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\nraw body", true],
  badChunk: ["HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n", true],
  chunkSizeSpace: ["HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1 \r\na\r\n0\r\n\r\n", true],
  chunkExtension: ["HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1;a=b\r\na\r\n0\r\n\r\n", false],
  trailers: ["HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nTrailer: T\r\n\r\n2\r\nab\r\n0\r\nT: 1\r\n\r\n", false],
  truncatedBody: ["HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc", true],
  truncatedChunk: ["HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nab", true],
  truncatedHead: ["HTTP/1.1 200 OK\r\nX-A:", true],
  empty: ["", true],
  headerOverflow: [`HTTP/1.1 200 OK\r\nX: ${"a".repeat(17000)}\r\nContent-Length: 0\r\n\r\n`, true],
  extraAfterBody: ["HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nabEXTRA", true],
  doubleResponse: ["HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\naHTTP/1.1 201 Again\r\nContent-Length: 1\r\n\r\nb", true],
  continueThenOk: ["HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nx", false],
  hintsThenOk: ["HTTP/1.1 103 Early Hints\r\nLink: </a>\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nx", false],
  notModified: ["HTTP/1.1 304 Not Modified\r\nContent-Length: 5\r\n\r\n", false],
  noContent: ["HTTP/1.1 204 No Content\r\n\r\n", false],
  closeHeader: ["HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nclosing", true],
  manyHeaders: [`HTTP/1.1 200 OK\r\n${Array.from({ length: 40 }, (_, i) => `H${i}: ${i}\r\n`).join("")}Content-Length: 0\r\n\r\n`, false],
};

const server = net.createServer((socket) => {
  socket.once("data", () => {
    const [text, close] = current;
    socket.write(Buffer.from(text, "latin1"));
    if (close) socket.end();
  });
  socket.on("error", () => {});
  socket.on("end", () => socket.end());
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
let current;

function exchange(lenient) {
  return new Promise((resolve) => {
    const log = [];
    const responseLog = [];
    let pending = 1;
    const settle = () => --pending === 0 && resolve({ request: log, response: responseLog });
    const req = http.request({ port: server.address().port, host: "127.0.0.1", agent: false, insecureHTTPParser: lenient });
    const chunks = [];
    if (current === cases.headerOverflow) {
      req.on("socket", (socket) => socket.prependListener("data", (chunk) => chunks.push(chunk)));
    }
    req.on("response", (res) => {
      pending++;
      log.push(["response", res.statusCode, res.statusMessage, res.httpVersion, res.rawHeaders, res.headers]);
      let body = "";
      res.setEncoding("latin1");
      res.on("data", (chunk) => (body += chunk));
      res.on("aborted", () => responseLog.push(["aborted"]));
      res.on("error", (error) => responseLog.push(["error", error.code, error.message]));
      res.on("end", () => responseLog.push(["end", body, res.complete, res.rawTrailers]));
      res.on("close", () => {
        responseLog.push(["close", res.complete]);
        settle();
      });
    });
    req.on("information", (info) => log.push(["information", info.statusCode, info.statusMessage, info.rawHeaders]));
    req.on("continue", () => log.push(["continue"]));
    req.on("error", (error) => {
      let raw = error.rawPacket;
      let parsed = error.bytesParsed;
      // For a split header, verify the last packet before reporting the offset across all reads.
      if (chunks.length) {
        if (!Buffer.isBuffer(raw) || !raw.equals(chunks.at(-1))) log.push(["wrong rawPacket"]);
        raw = Buffer.concat(chunks);
        parsed += raw.length - chunks.at(-1).length;
      }
      log.push(["error", Object.keys(error), error.message, error.code, error.reason, parsed, Buffer.isBuffer(raw) ? raw.toString("latin1").slice(0, 80) : raw, raw?.length]);
    });
    req.on("close", () => {
      log.push(["close"]);
      settle();
    });
    req.end();
  });
}

const out = {};
for (const lenient of [false, true]) {
  for (const [name, value] of Object.entries(cases)) {
    stage(`${lenient} ${name}`);
    current = value;
    out[`${lenient ? "lenient" : "strict"} ${name}`] = await exchange(lenient);
  }
}
server.close();
return out;
