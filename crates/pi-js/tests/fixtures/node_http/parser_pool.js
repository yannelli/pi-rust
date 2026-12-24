// The pool of idle parsers that http.setMaxIdleHTTPParsers sizes: a server connection takes a parser
// from the pool and gives it back on close, and a full pool closes the parser instead. A raw client
// keeps the client side out of the pool, and each step waits for the last, so the order is fixed.
// The test compares the result with Node's.
const http = require("node:http");
const net = require("node:net");
const common = require("node:_http_common");
const out = { log: [] };
const seen = [];
const server = http.createServer((req, res) => {
  const parser = req.socket.parser;
  if (!seen.includes(parser)) seen.push(parser);
  out.log.push([req.url, seen.indexOf(parser), common.parsers.list.length, parser.maxHeaderPairs]);
  res.end("ok");
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
// Opens a keep-alive connection, requests `url`, and resolves once answered with a function that
// closes the connection and resolves once both ends have closed.
async function open(url) {
  const served = new Promise((resolve) => server.once("connection", (socket) => socket.once("close", () => resolve(socket.parser))));
  const socket = net.connect(server.address().port, "127.0.0.1", () => socket.write(`GET ${url} HTTP/1.1\r\nHost: x\r\n\r\n`));
  const closed = new Promise((resolve) => socket.on("close", resolve));
  await new Promise((resolve) => socket.once("data", resolve));
  return async () => {
    socket.end();
    const [parser] = await Promise.all([served, closed]);
    out.log.push([`closed ${url}`, parser, common.parsers.list.length]);
  };
}

http.setMaxIdleHTTPParsers(1);
out.log.push(["max", common.parsers.max]);
await (await open("/a"))();
await (await open("/b"))();
const closeC = await open("/c");
const closeD = await open("/d");
await closeC();
await closeD();
http.setMaxIdleHTTPParsers(4);
out.log.push(["max", common.parsers.max]);
const closers = [await open("/e"), await open("/f"), await open("/g")];
for (const close of closers) await close();
await (await open("/h"))();
out.distinct = seen.length;
server.close();
return out;
