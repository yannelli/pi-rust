// node:http server side: Server and ServerResponse. internal/http_server_conn runs the connections.
const net = require("net");
const { codeError, invalidArgValue, outOfRange, validate } = require("internal/errors");
const { STATUS_CODES, IncomingMessage, kIncomingMessage, checkInvalidHeaderChar, validateHeaderName, validateHeaderValue } = require("internal/http_common");
const { OutgoingMessage, kHeaders, CRLF } = require("internal/http_outgoing");
const conn = require("internal/http_server_conn");
const { kConnections, kConnectionsCheckingInterval, kServerResponse, connectionListener, setupConnectionsTracking } = conn;

function onServerResponseClose() {
  if (this._httpMessage) conn.emitCloseNT(this._httpMessage);
}

function ServerResponse(req, options) {
  if (!(this instanceof ServerResponse)) return new ServerResponse(req, options);
  OutgoingMessage.call(this);
  Object.assign(this, { req, statusCode: 200, statusMessage: undefined, sendDate: true, _sent100: false, _expect_continue: false });
  if (req.method === "HEAD") this._hasBody = false;
  if (req.httpVersionMajor < 1 || req.httpVersionMinor < 1) {
    this.useChunkedEncodingByDefault = /(?:^|\W)chunked(?:$|\W)/i.test(req.headers.te || "");
    this.shouldKeepAlive = false;
  }
  this._rejectBody = !!(options && options.rejectNonStandardBodyWrites);
  // perf_hooks 'http' entries (internal/perf_net).
  internal.perfNet?.serverStart(this, req);
}
Object.setPrototypeOf(ServerResponse.prototype, OutgoingMessage.prototype);
Object.setPrototypeOf(ServerResponse, OutgoingMessage);

ServerResponse.prototype._finish = function _finish() {
  internal.perfNet?.serverFinish(this);
  OutgoingMessage.prototype._finish.call(this);
};

Object.assign(ServerResponse.prototype, {
  assignSocket(socket) {
    if (socket._httpMessage) throw codeError(Error, "ERR_HTTP_SOCKET_ASSIGNED", "ServerResponse has an already assigned socket");
    socket._httpMessage = this;
    socket.on("close", onServerResponseClose);
    this.socket = socket;
    this.emit("socket", socket);
    this._flushOutput(socket);
  },
  detachSocket(socket) {
    socket.removeListener("close", onServerResponseClose);
    if (socket._httpMessage === this) socket._httpMessage = null;
    this.socket = null;
  },
  _writeRaw(text, callback) {
    if (this.socket && this.socket._httpMessage === this && !this._pending.length) this.socket.write(text, "latin1", callback);
    else this._pending.push([text, "latin1", callback]);
  },
  writeContinue(callback) {
    this._writeRaw(`HTTP/1.1 100 Continue${CRLF}${CRLF}`, callback);
    this._sent100 = true;
  },
  writeProcessing(callback) {
    this._writeRaw(`HTTP/1.1 102 Processing${CRLF}${CRLF}`, callback);
  },
  writeEarlyHints(hints, callback) {
    validate.object(hints, "hints");
    if (hints.link === null || hints.link === undefined) return;
    const links = [].concat(hints.link);
    if (!links.length || links.some((link) => typeof link !== "string" || checkInvalidHeaderChar(link))) throw invalidArgValue("hints.link", hints.link, "must be an array or string of format \"</styles.css>; rel=preload; as=style\"");
    let head = `HTTP/1.1 103 Early Hints${CRLF}Link: ${links.join(", ")}${CRLF}`;
    for (const [name, value] of Object.entries(hints)) {
      if (name === "link") continue;
      validateHeaderName(name);
      validateHeaderValue(name, value);
      head += `${name}: ${value}${CRLF}`;
    }
    this._writeRaw(head + CRLF, callback);
  },
  _implicitHeader() {
    this.writeHead(this.statusCode);
  },
  writeHead(statusCode, reason, headers) {
    if (this._header) throw codeError(Error, "ERR_HTTP_HEADERS_SENT", "Cannot write headers after they are sent to the client");
    const original = statusCode;
    statusCode |= 0;
    if (statusCode < 100 || statusCode > 999) throw codeError(RangeError, "ERR_HTTP_INVALID_STATUS_CODE", `Invalid status code: ${original}`);
    if (typeof reason === "string") this.statusMessage = reason;
    else {
      headers = reason;
      this.statusMessage = this.statusMessage || STATUS_CODES[statusCode] || "unknown";
    }
    this.statusCode = statusCode;
    let merged = this[kHeaders];
    if (headers) {
      if (merged) {
        const list = Array.isArray(headers) ? headers : Object.entries(headers);
        if (Array.isArray(headers) && !Array.isArray(headers[0])) {
          for (let index = 0; index < headers.length; index += 2) this.appendHeader(headers[index], headers[index + 1]);
        } else for (const [name, value] of list) if (name) this.setHeader(name, value);
        merged = this[kHeaders];
      } else merged = headers;
    }
    if (checkInvalidHeaderChar(this.statusMessage)) throw codeError(TypeError, "ERR_INVALID_CHAR", "Invalid character in statusMessage");
    if (statusCode === 204 || statusCode === 304 || (statusCode >= 100 && statusCode <= 199)) {
      this._hasBody = false;
      this._bodyNotAllowed = this._rejectBody;
    }
    if (this._expect_continue && !this._sent100) this.shouldKeepAlive = false;
    this._storeHeader(`HTTP/1.1 ${statusCode} ${this.statusMessage}${CRLF}`, merged);
    return this;
  },
});
ServerResponse.prototype.writeHeader = ServerResponse.prototype.writeHead;

function Server(options, requestListener) {
  if (!(this instanceof Server)) return new Server(options, requestListener);
  if (typeof options === "function") [requestListener, options] = [options, {}];
  else if (options === undefined || options === null) options = {};
  else validate.object(options, "options");
  storeHTTPOptions(this, options);
  const buffer = options.keepAliveTimeoutBuffer;
  this.keepAliveTimeoutBuffer = typeof buffer === "number" && Number.isFinite(buffer) && buffer >= 0 ? buffer : 1000;
  const { keepAlive, keepAliveInitialDelay, highWaterMark } = options;
  net.Server.call(this, { allowHalfOpen: true, noDelay: options.noDelay ?? true, keepAlive, keepAliveInitialDelay, highWaterMark });
  if (requestListener) this.on("request", requestListener);
  this.httpAllowHalfOpen = false;
  this.on("connection", connectionListener);
  this.on("listening", setupConnectionsTracking);
  Object.assign(this, { timeout: 0, maxHeadersCount: null, maxRequestsPerSocket: 0 });
}
Object.setPrototypeOf(Server.prototype, net.Server.prototype);
Object.setPrototypeOf(Server, net.Server);

function optionalBoolean(options, name) {
  if (options[name] !== undefined) validate.boolean(options[name], `options.${name}`);
  return options[name];
}

function optionalInteger(options, name, label, fallback) {
  if (options[name] === undefined) return fallback;
  validate.integer(options[name], label, 0);
  return options[name];
}

// Node's storeHTTPOptions.
function storeHTTPOptions(server, options) {
  server[kIncomingMessage] = options.IncomingMessage || IncomingMessage;
  server[kServerResponse] = options.ServerResponse || ServerResponse;
  server.maxHeaderSize = optionalInteger(options, "maxHeaderSize", "maxHeaderSize", undefined);
  server.insecureHTTPParser = optionalBoolean(options, "insecureHTTPParser");
  server.requestTimeout = optionalInteger(options, "requestTimeout", "requestTimeout", 300_000);
  server.headersTimeout = optionalInteger(options, "headersTimeout", "headersTimeout", Math.min(60_000, server.requestTimeout));
  if (server.requestTimeout > 0 && server.headersTimeout > 0 && server.headersTimeout > server.requestTimeout) {
    throw outOfRange("headersTimeout", "<= requestTimeout", options.headersTimeout);
  }
  server.keepAliveTimeout = optionalInteger(options, "keepAliveTimeout", "keepAliveTimeout", 5_000);
  server.keepAliveTimeoutBuffer = optionalInteger(options, "keepAliveTimeoutBuffer", "keepAliveTimeoutBuffer", 1000);
  server.connectionsCheckingInterval = optionalInteger(options, "connectionsCheckingInterval", "connectionsCheckingInterval", 30_000);
  server.requireHostHeader = optionalBoolean(options, "requireHostHeader") ?? true;
  server.joinDuplicateHeaders = optionalBoolean(options, "joinDuplicateHeaders");
  server.rejectNonStandardBodyWrites = optionalBoolean(options, "rejectNonStandardBodyWrites") ?? false;
  if (options.shouldUpgradeCallback !== undefined) {
    validate.function(options.shouldUpgradeCallback, "options.shouldUpgradeCallback");
    server.shouldUpgradeCallback = options.shouldUpgradeCallback;
  } else {
    server.shouldUpgradeCallback = function () {
      return this.listenerCount("upgrade") > 0;
    };
  }
}

// For https and http2 servers with HTTP/1 fallback, which own their sockets.
function setupServer(server, options, requestListener) {
  storeHTTPOptions(server, options);
  Object.assign(server, { httpAllowHalfOpen: false, timeout: 0, maxHeadersCount: null, maxRequestsPerSocket: 0 });
  server.on("listening", setupConnectionsTracking);
  if (requestListener) server.on("request", requestListener);
}

function httpServerPreClose(server) {
  server.closeIdleConnections();
  clearInterval(server[kConnectionsCheckingInterval]);
}

Object.assign(Server.prototype, {
  setTimeout(msecs, callback) {
    this.timeout = msecs;
    if (callback) this.on("timeout", callback);
    return this;
  },
  close(...args) {
    httpServerPreClose(this);
    net.Server.prototype.close.apply(this, args);
    return this;
  },
  closeAllConnections() {
    if (!this[kConnections]) return;
    for (const parser of this[kConnections].all()) parser.socket.destroy();
  },
  closeIdleConnections() {
    if (!this[kConnections]) return;
    for (const parser of this[kConnections].idle()) {
      const message = parser.socket._httpMessage;
      if (message && !message.finished) continue;
      parser.socket.destroy();
    }
  },
  [Symbol.asyncDispose]() {
    return new Promise((resolve, reject) => this.close((error) => (error ? reject(error) : resolve())));
  },
});

module.exports = { Server, ServerResponse, setupServer, storeHTTPOptions, connectionListener, setupConnectionsTracking, httpServerPreClose, kServerResponse, kConnectionsCheckingInterval, STATUS_CODES };
