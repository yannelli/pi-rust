// The parser binding under node:_http_common: callbacks, return values, errors, and module shape.
const common = require("node:_http_common");
const http = require("node:http");
const { HTTPParser } = common;
const parser = common.parsers.alloc();
const out = {
  keys: Object.keys(common),
  parserKeys: Object.keys(parser),
  symbols: Object.getOwnPropertySymbols(parser).length,
  proto: Object.getOwnPropertyNames(HTTPParser.prototype),
  statics: Object.keys(HTTPParser),
  methods: common.methods,
  METHODS: http.METHODS,
  crlf: common.CRLF,
  pool: [common.parsers.name, common.parsers.max, common.parsers.list.length, typeof common.parsers.ctor],
  maxHeaderPairs: parser.maxHeaderPairs,
  token: [common._checkIsHttpToken("GET"), common._checkIsHttpToken("a b"), common._checkIsHttpToken("x".repeat(12)), common._checkInvalidHeaderChar("a\x01"), common._checkInvalidHeaderChar("caf\xe9")],
  lenient: common.isLenient(),
  expressions: [String(common.chunkExpression), String(common.continueExpression)],
};
parser.initialize(HTTPParser.REQUEST, {});
common.freeParser(parser, null, null);
out.afterFree = common.parsers.list.length;
http.setMaxIdleHTTPParsers(3);
out.max = common.parsers.max;
for (const bad of [0, 1.5, "2"]) {
  try { http.setMaxIdleHTTPParsers(bad); } catch (e) { (out.errors ??= []).push([e.code, e.name, e.message]); }
}

// Callbacks and results of HTTPParser.execute and finish on requests and responses.
const p = new HTTPParser();
const calls = [];
p[HTTPParser.kOnHeaders] = function (h, u) { calls.push(['headers', h.length, u]); };
p[HTTPParser.kOnHeadersComplete] = function (...a) { calls.push(['complete', a.map(x => Array.isArray(x) ? x.length : x)]); return 0; };
p[HTTPParser.kOnBody] = function (b) { calls.push(['body', b.toString(), b.constructor.name, b.byteOffset, b.buffer.byteLength]); };
p[HTTPParser.kOnMessageComplete] = function () { calls.push(['done']); };
p.initialize(HTTPParser.REQUEST, {}, 0, 0);
let r = p.execute(Buffer.from('POST /x HTTP/1.1\r\nContent-Length: 3\r\nA:  b  \r\n\r\nabcGET / HTTP/1.0\r\n\r\n'));
calls.push(['ret', r]);
r = p.execute(Buffer.from('BAD\x01 / HTTP/1.1\r\n\r\n'));
calls.push(['err', r instanceof Error, Object.keys(r), r.message, r.code, r.reason, r.bytesParsed]);
const q = new HTTPParser();
q.initialize(HTTPParser.RESPONSE, {});
q[HTTPParser.kOnHeadersComplete] = function (...a) { calls.push(['rc', a]); return 1; };
q[HTTPParser.kOnMessageComplete] = function () { calls.push(['rdone']); };
calls.push(['r2', q.execute(Buffer.from('HTTP/1.1 200 Fine\r\nX: 1\r\nContent-Length: 5\r\n\r\nHTTP/1.1 204 N\r\n\r\n'))]);
calls.push(['fin', q.finish()]);
const s = new HTTPParser();
s.initialize(HTTPParser.REQUEST, {});
s.execute(Buffer.from('GET / HT'));
const f = s.finish();
calls.push(['finerr', Object.keys(f), f.message, f.code, f.reason, f.bytesParsed]);
const big = new HTTPParser();
big.initialize(HTTPParser.REQUEST, {}, 100);
big[HTTPParser.kOnHeadersComplete] = function () { return 0; };
const e2 = big.execute(Buffer.from('GET /' + 'a'.repeat(120) + ' HTTP/1.1\r\n\r\n'));
calls.push(['overflow', e2.code, e2.reason, e2.bytesParsed]);
const t = new HTTPParser();
t.initialize(HTTPParser.REQUEST, {});
t[HTTPParser.kOnHeadersComplete] = function () { throw new Error('boom'); };
try { t.execute(Buffer.from('GET / HTTP/1.1\r\n\r\n')); calls.push('nothrow'); } catch (e) { calls.push(['threw', e.message]); }
const u = new HTTPParser();
u.initialize(HTTPParser.REQUEST, {});
u[HTTPParser.kOnHeadersComplete] = function () { return 2; };
calls.push(['upgrade', u.execute(Buffer.from('GET / HTTP/1.1\r\nUpgrade: x\r\nConnection: upgrade\r\n\r\nextra'))]);
const v = new HTTPParser();
v.initialize(HTTPParser.REQUEST, {});
v[HTTPParser.kOnHeadersComplete] = function () { return 7; };
const e3 = v.execute(Buffer.from('GET / HTTP/1.1\r\n\r\n'));
calls.push(['cb7', e3.code, e3.reason, e3.bytesParsed]);
out.calls = calls;
out.current = [HTTPParser.kLenientAll, HTTPParser.kLenientSpacesAfterChunkSize, p.getCurrentBuffer().length];

// More than 32 header lines (and trailers) arrive in batches through kOnHeaders, across executes.
const batches = [];
const many = new HTTPParser();
many.initialize(HTTPParser.REQUEST, {});
many[HTTPParser.kOnHeaders] = function (headers, url) { batches.push(["headers", headers.length, headers[0], url]); };
many[HTTPParser.kOnHeadersComplete] = function (major, minor, headers, method, url) { batches.push(["complete", headers === undefined ? "flushed" : headers.length, url]); return 0; };
many[HTTPParser.kOnBody] = function (body) { batches.push(["body", body.toString()]); };
many[HTTPParser.kOnMessageComplete] = function () { batches.push(["done"]); };
const lines = (prefix, count) => Array.from({ length: count }, (_, i) => `${prefix}${i}: ${i}\r\n`).join("");
const long = Buffer.from(`POST /long?query HTTP/1.1\r\nTransfer-Encoding: chunked\r\n${lines("H", 70)}\r\n3\r\nabc\r\n0\r\n${lines("T", 40)}\r\n`);
for (let start = 0; start < long.length; start += 97) batches.push(["ret", many.execute(long.subarray(start, start + 97))]);
out.batches = batches;

// pause() from a callback stops execute with HPE_PAUSED; resume() continues from there.
const paused = [];
const pausing = new HTTPParser();
pausing.initialize(HTTPParser.RESPONSE, {});
pausing[HTTPParser.kOnHeadersComplete] = function (major, minor, headers, method, url, status) {
  paused.push(["complete", status, this.getCurrentBuffer().length]);
  this.pause();
  return 0;
};
pausing[HTTPParser.kOnBody] = function (body) { paused.push(["body", body.toString()]); };
pausing[HTTPParser.kOnMessageComplete] = function () { paused.push(["done"]); };
const twice = Buffer.from("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhiHTTP/1.1 201 Created\r\nContent-Length: 0\r\n\r\n");
const stop = pausing.execute(twice);
paused.push(["paused", stop.code, stop.reason, stop.bytesParsed]);
pausing.resume();
paused.push(["rest", pausing.execute(twice.subarray(stop.bytesParsed))]);
out.paused = paused;

// A chunk extension longer than 16 KiB, and a body callback that throws.
const extension = new HTTPParser();
extension.initialize(HTTPParser.REQUEST, {});
extension[HTTPParser.kOnHeadersComplete] = () => 0;
const tooLong = extension.execute(Buffer.from(`POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n1;${"e".repeat(17000)}\r\n`));
out.extension = [tooLong.code, tooLong.reason, tooLong.bytesParsed];
const throwing = new HTTPParser();
throwing.initialize(HTTPParser.REQUEST, {});
throwing[HTTPParser.kOnHeadersComplete] = () => 0;
throwing[HTTPParser.kOnBody] = () => { throw new TypeError("body"); };
try {
  throwing.execute(Buffer.from("POST / HTTP/1.1\r\nContent-Length: 1\r\n\r\nx"));
  out.bodyThrow = "returned";
} catch (error) {
  out.bodyThrow = [error.name, error.message];
}
return out;
