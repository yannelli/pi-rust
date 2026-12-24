// http.IncomingMessage, as Node's lib/_http_incoming.js: the parser pushes the body into it.
const { Readable, finished } = require("stream");

const kHeaders = Symbol("kHeaders");
const kHeadersDistinct = Symbol("kHeadersDistinct");
const kHeadersCount = Symbol("kHeadersCount");
const kTrailers = Symbol("kTrailers");
const kTrailersDistinct = Symbol("kTrailersDistinct");
const kTrailersCount = Symbol("kTrailersCount");
// The http layer's own pause flag; net.Socket uses `_paused` for its reads.
const kHttpPaused = Symbol("kHttpPaused");

function readStart(socket) {
  if (socket && !socket[kHttpPaused] && socket.readable) socket.resume();
}

function readStop(socket) {
  if (socket) socket.pause();
}

function IncomingMessage(socket) {
  if (!(this instanceof IncomingMessage)) return new IncomingMessage(socket);
  Readable.call(this, socket ? { highWaterMark: socket.readableHighWaterMark } : undefined);
  this._readableState.readingMore = true;
  this.socket = socket;
  Object.assign(this, { httpVersionMajor: null, httpVersionMinor: null, httpVersion: null, complete: false });
  Object.assign(this, { [kHeaders]: null, [kHeadersCount]: 0, rawHeaders: [], [kTrailers]: null, [kTrailersCount]: 0, rawTrailers: [] });
  Object.assign(this, { joinDuplicateHeaders: false, aborted: false, upgrade: null, url: "", method: null, statusCode: null, statusMessage: null });
  Object.assign(this, { client: socket, _consuming: false, _dumped: false });
}
Object.setPrototypeOf(IncomingMessage.prototype, Readable.prototype);
Object.setPrototypeOf(IncomingMessage, Readable);

Object.defineProperty(IncomingMessage.prototype, "connection", { configurable: true, get() { return this.socket; }, set(value) { this.socket = value; } });

for (const [name, cache, raw, count, distinct] of [
  ["headers", kHeaders, "rawHeaders", kHeadersCount, false],
  ["headersDistinct", kHeadersDistinct, "rawHeaders", kHeadersCount, true],
  ["trailers", kTrailers, "rawTrailers", kTrailersCount, false],
  ["trailersDistinct", kTrailersDistinct, "rawTrailers", kTrailersCount, true],
]) {
  Object.defineProperty(IncomingMessage.prototype, name, {
    configurable: true,
    get() {
      if (!this[cache]) {
        const dest = (this[cache] = distinct ? { __proto__: null } : {});
        const lines = this[raw];
        for (let index = 0; index < this[count]; index += 2) {
          if (distinct) this._addHeaderLineDistinct(lines[index], lines[index + 1], dest);
          else this._addHeaderLine(lines[index], lines[index + 1], dest);
        }
      }
      return this[cache];
    },
    set(value) {
      this[cache] = value;
    },
  });
}

IncomingMessage.prototype.setTimeout = function (msecs, callback) {
  if (callback) this.on("timeout", callback);
  this.socket.setTimeout(msecs);
  return this;
};

IncomingMessage.prototype._read = function () {
  if (!this._consuming) {
    this._readableState.readingMore = false;
    this._consuming = true;
  }
  // The parser fills the buffer; reading only needs the socket to flow.
  if (this.socket && this.socket.readable) readStart(this.socket);
};

function onError(message, error, callback) {
  if (message.listenerCount("error") === 0) callback();
  else callback(error);
}

IncomingMessage.prototype._destroy = function (error, callback) {
  if (!this.readableEnded || !this.complete) {
    this.aborted = true;
    this.emit("aborted");
  }
  if (this.socket && !this.socket.destroyed && this.aborted) {
    this.socket.destroy(error);
    const cleanup = finished(this.socket, (failure) => {
      if (failure && failure.code === "ERR_STREAM_PREMATURE_CLOSE") failure = null;
      cleanup();
      process.nextTick(onError, this, failure || error, callback);
    });
  } else process.nextTick(onError, this, error, callback);
};

IncomingMessage.prototype._addHeaderLines = function (headers, count) {
  if (!headers || !headers.length) return;
  let dest;
  if (this.complete) {
    this.rawTrailers = headers;
    this[kTrailersCount] = count;
    dest = this[kTrailers];
  } else {
    this.rawHeaders = headers;
    this[kHeadersCount] = count;
    dest = this[kHeaders];
  }
  if (dest) for (let index = 0; index < count; index += 2) this._addHeaderLine(headers[index], headers[index + 1], dest);
};

// Lowercased names, flagged: \0 joins with ", ", \1 is set-cookie, \2 joins with "; ", none drops duplicates.
const KNOWN = { __proto__: null, age: "age", host: "host", from: "from", etag: "etag", date: "\0date", vary: "\0vary", server: "server", cookie: "\u0002cookie", origin: "\0origin", expect: "\0expect", accept: "\0accept", referer: "referer", expires: "expires", upgrade: "\0upgrade", location: "location", "if-match": "\0if-match", "user-agent": "user-agent", "set-cookie": "\u0001", connection: "\0connection", "retry-after": "retry-after", "content-type": "content-type", "max-forwards": "max-forwards", authorization: "authorization", "last-modified": "last-modified", "cache-control": "\0cache-control", "if-none-match": "\0if-none-match", "content-length": "content-length", "accept-encoding": "\0accept-encoding", "accept-language": "\0accept-language", "x-forwarded-for": "\0x-forwarded-for", "content-encoding": "\0content-encoding", "x-forwarded-host": "\0x-forwarded-host", "if-modified-since": "if-modified-since", "transfer-encoding": "\0transfer-encoding", "x-forwarded-proto": "\0x-forwarded-proto", "proxy-authorization": "proxy-authorization", "if-unmodified-since": "if-unmodified-since" };
function matchKnownFields(field) {
  const lower = field.toLowerCase();
  return KNOWN[lower] ?? `\0${lower}`;
}

IncomingMessage.prototype._addHeaderLine = function (field, value, dest) {
  field = matchKnownFields(field);
  const flag = field.charCodeAt(0);
  if (flag === 0 || flag === 2) {
    field = field.slice(1);
    if (typeof dest[field] === "string") dest[field] += (flag === 0 ? ", " : "; ") + value;
    else dest[field] = value;
  } else if (flag === 1) {
    if (dest["set-cookie"] !== undefined) dest["set-cookie"].push(value);
    else dest["set-cookie"] = [value];
  } else if (this.joinDuplicateHeaders) {
    if (dest[field] === undefined) dest[field] = value;
    else dest[field] += `, ${value}`;
  } else if (dest[field] === undefined) dest[field] = value;
};

IncomingMessage.prototype._addHeaderLineDistinct = function (field, value, dest) {
  field = field.toLowerCase();
  if (!dest[field]) dest[field] = [value];
  else dest[field].push(value);
};

IncomingMessage.prototype._dump = function () {
  if (!this._dumped) {
    this._dumped = true;
    this.removeAllListeners("data");
    this.resume();
  }
};

module.exports = { IncomingMessage, readStart, readStop, kHttpPaused };
