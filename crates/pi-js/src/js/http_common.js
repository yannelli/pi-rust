// Shared parts of node:http, as Node's lib/_http_common.js: constants, header validation, and the
// pool of llhttp parsers with their callbacks.
const { codeError } = require("internal/errors");
const { HTTPParser, methods, allMethods } = require("internal/http_parser");
const { IncomingMessage, readStart, readStop } = require("internal/http_incoming");

const STATUS_CODES = {
  100: "Continue", 101: "Switching Protocols", 102: "Processing", 103: "Early Hints",
  200: "OK", 201: "Created", 202: "Accepted", 203: "Non-Authoritative Information", 204: "No Content", 205: "Reset Content", 206: "Partial Content", 207: "Multi-Status", 208: "Already Reported", 226: "IM Used",
  300: "Multiple Choices", 301: "Moved Permanently", 302: "Found", 303: "See Other", 304: "Not Modified", 305: "Use Proxy", 307: "Temporary Redirect", 308: "Permanent Redirect",
  400: "Bad Request", 401: "Unauthorized", 402: "Payment Required", 403: "Forbidden", 404: "Not Found", 405: "Method Not Allowed", 406: "Not Acceptable", 407: "Proxy Authentication Required", 408: "Request Timeout", 409: "Conflict", 410: "Gone", 411: "Length Required", 412: "Precondition Failed", 413: "Payload Too Large", 414: "URI Too Long", 415: "Unsupported Media Type", 416: "Range Not Satisfiable", 417: "Expectation Failed", 418: "I'm a Teapot", 421: "Misdirected Request", 422: "Unprocessable Entity", 423: "Locked", 424: "Failed Dependency", 425: "Too Early", 426: "Upgrade Required", 428: "Precondition Required", 429: "Too Many Requests", 431: "Request Header Fields Too Large", 451: "Unavailable For Legal Reasons",
  500: "Internal Server Error", 501: "Not Implemented", 502: "Bad Gateway", 503: "Service Unavailable", 504: "Gateway Timeout", 505: "HTTP Version Not Supported", 506: "Variant Also Negotiates", 507: "Insufficient Storage", 508: "Loop Detected", 509: "Bandwidth Limit Exceeded", 510: "Not Extended", 511: "Network Authentication Required",
};

const tokenPattern = /^[\^_`a-zA-Z\-0-9!#$%&'*+.|~]+$/;
const tokenChars = new Uint8Array(128);
for (const char of "!#$%&'*+-.^_`|~0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ") tokenChars[char.charCodeAt(0)] = 1;
const invalidHeaderChar = /[^\t\x20-\x7e\x80-\xff]/;

function checkIsHttpToken(value) {
  if (value.length >= 10) return tokenPattern.test(value);
  if (value.length === 0) return false;
  for (let index = 0; index < value.length; index++) if (!tokenChars[value.charCodeAt(index)]) return false;
  return true;
}
const checkInvalidHeaderChar = (value) => invalidHeaderChar.test(value);

function validateHeaderName(name, label = "Header name") {
  if (typeof name !== "string" || !name || !checkIsHttpToken(name)) {
    throw codeError(TypeError, "ERR_INVALID_HTTP_TOKEN", `${label} must be a valid HTTP token ["${name}"]`);
  }
}

function validateHeaderValue(name, value) {
  if (value === undefined) throw codeError(TypeError, "ERR_HTTP_INVALID_HEADER_VALUE", `Invalid value "${value}" for header "${name}"`);
  if (checkInvalidHeaderChar(String(value))) throw codeError(TypeError, "ERR_INVALID_CHAR", `Invalid character in header content ["${name}"]`);
}

// Node's options for this process, from NODE_OPTIONS and then the command line (process.execArgv).
function nodeOption(name, takesValue) {
  const args = [...String(process.env.NODE_OPTIONS ?? "").split(/\s+/).filter(Boolean), ...(process.execArgv || [])];
  let value;
  for (let index = 0; index < args.length; index++) {
    const arg = args[index];
    if (takesValue && arg.startsWith(`${name}=`)) value = arg.slice(name.length + 1);
    else if (takesValue && arg === name) value = args[++index];
    else if (!takesValue && arg === name) value = true;
    else if (!takesValue && arg === `--no-${name.slice(2)}`) value = false;
  }
  return value;
}
const headerSizeOption = Number(nodeOption("--max-http-header-size", true));
const settings = { maxHeaderSize: Number.isInteger(headerSizeOption) && headerSizeOption >= 0 ? headerSizeOption : 16384 };
const insecureHTTPParser = nodeOption("--insecure-http-parser", false) === true;

const kIncomingMessage = Symbol("IncomingMessage");
const kSkipPendingData = Symbol("SkipPendingData");
const kOnMessageBegin = HTTPParser.kOnMessageBegin | 0;
const kOnHeaders = HTTPParser.kOnHeaders | 0;
const kOnHeadersComplete = HTTPParser.kOnHeadersComplete | 0;
const kOnBody = HTTPParser.kOnBody | 0;
const kOnMessageComplete = HTTPParser.kOnMessageComplete | 0;
const kOnExecute = HTTPParser.kOnExecute | 0;
const kOnTimeout = HTTPParser.kOnTimeout | 0;
const MAX_HEADER_PAIRS = 2000;

// Header lines that did not fit one batch, and trailers.
function parserOnHeaders(headers, url) {
  const capacity = this.maxHeaderPairs - this._headers.length;
  if (this.maxHeaderPairs <= 0 || capacity >= headers.length) this._headers.push(...headers);
  else if (capacity > 0) this._headers.push(...headers.slice(0, capacity));
  this._url += url;
}

function parserOnHeadersComplete(versionMajor, versionMinor, headers, method, url, statusCode, statusMessage, upgrade, shouldKeepAlive) {
  const parser = this;
  const { socket } = parser;
  if (headers === undefined) {
    headers = parser._headers;
    parser._headers = [];
  }
  if (url === undefined) {
    url = parser._url;
    parser._url = "";
  }
  const ParserIncomingMessage = socket?.server?.[kIncomingMessage] || IncomingMessage;
  const incoming = (parser.incoming = new ParserIncomingMessage(socket));
  incoming.httpVersionMajor = versionMajor;
  incoming.httpVersionMinor = versionMinor;
  incoming.httpVersion = versionMajor === 1 && versionMinor === 1 ? "1.1" : `${versionMajor}.${versionMinor}`;
  incoming.joinDuplicateHeaders = socket?.server?.joinDuplicateHeaders || parser.joinDuplicateHeaders;
  incoming.url = url;
  incoming.upgrade = upgrade;
  let count = headers.length;
  if (parser.maxHeaderPairs > 0) count = Math.min(count, parser.maxHeaderPairs);
  incoming._addHeaderLines(headers, count);
  if (typeof method === "number") incoming.method = allMethods[method];
  else {
    incoming.statusCode = statusCode;
    incoming.statusMessage = statusMessage;
  }
  return parser.onIncoming(incoming, shouldKeepAlive);
}

function parserOnBody(chunk) {
  const stream = this.incoming;
  if (stream === null || stream[kSkipPendingData]) return;
  if (!stream._dumped && !stream.push(chunk)) readStop(this.socket);
}

function parserOnMessageComplete() {
  const parser = this;
  const stream = parser.incoming;
  if (stream !== null && !stream[kSkipPendingData]) {
    stream.complete = true;
    const headers = parser._headers;
    if (headers.length) {
      stream._addHeaderLines(headers, headers.length);
      parser._headers = [];
      parser._url = "";
    }
    stream.push(null);
  }
  readStart(parser.socket);
}

class FreeList {
  constructor(name, max, ctor) {
    Object.assign(this, { name, ctor, max, list: [] });
  }

  alloc(...args) {
    return this.list.length > 0 ? this.list.pop() : Reflect.apply(this.ctor, this, args);
  }

  free(object) {
    if (this.list.length < this.max) {
      this.list.push(object);
      return true;
    }
    return false;
  }
}

const parsers = new FreeList("parsers", 1000, function parsersCb() {
  const parser = new HTTPParser();
  cleanParser(parser);
  parser[kOnHeaders] = parserOnHeaders;
  parser[kOnHeadersComplete] = parserOnHeadersComplete;
  parser[kOnBody] = parserOnBody;
  parser[kOnMessageComplete] = parserOnMessageComplete;
  return parser;
});

function closeParserInstance(parser) {
  parser.close();
}

function freeParser(parser, req, socket) {
  if (parser) {
    if (parser._consumed) parser.unconsume();
    cleanParser(parser);
    parser.remove();
    // A parser the pool does not keep closes once its stack has unwound.
    if (parsers.free(parser) === false) setImmediate(closeParserInstance, parser);
    else parser.free();
  }
  if (req) req.parser = null;
  if (socket) socket.parser = null;
}

function cleanParser(parser) {
  Object.assign(parser, { _headers: [], _url: "", socket: null, incoming: null, outgoing: null, maxHeaderPairs: MAX_HEADER_PAIRS });
  parser[kOnMessageBegin] = null;
  parser[kOnExecute] = null;
  parser[kOnTimeout] = null;
  Object.assign(parser, { _consumed: false, onIncoming: null, joinDuplicateHeaders: null });
}

function prepareError(error, parser, rawPacket) {
  error.rawPacket = rawPacket || parser.getCurrentBuffer();
  if (typeof error.reason === "string") error.message = `Parse Error: ${error.reason}`;
}

let warnedLenient = false;
function isLenient() {
  if (insecureHTTPParser && !warnedLenient) {
    warnedLenient = true;
    process.emitWarning("Using insecure HTTP parsing");
  }
  return insecureHTTPParser;
}

module.exports = {
  METHODS: methods.toSorted(), STATUS_CODES, settings, validateHeaderName, validateHeaderValue, checkIsHttpToken, checkInvalidHeaderChar,
  IncomingMessage, HTTPParser, methods, allMethods, parsers, freeParser, prepareError, isLenient, kIncomingMessage, kSkipPendingData,
  chunkExpression: /(?:^|\W)chunked(?:$|\W)/i, continueExpression: /(?:^|\W)100-continue(?:$|\W)/i,
};
