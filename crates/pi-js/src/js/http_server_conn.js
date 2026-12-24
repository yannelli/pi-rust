// The connection side of node:http servers, as in Node's lib/_http_server.js: one parser from the
// pool per socket, the request loop, client errors, and the headers and request timeouts.
const { Buffer } = require("buffer");
const { codeError } = require("internal/errors");
const { STATUS_CODES, HTTPParser, parsers, freeParser, prepareError, isLenient, continueExpression } = require("internal/http_common");
const { kHttpPaused } = require("internal/http_incoming");

const kConnections = Symbol("http.server.connections");
const kConnectionsCheckingInterval = Symbol("http.server.connectionsCheckingInterval");
const kServerResponse = Symbol("ServerResponse");
const kLenientAll = HTTPParser.kLenientAll | 0;
const kLenientNone = HTTPParser.kLenientNone | 0;

const connReset = (message) => Object.assign(new Error(message), { code: "ECONNRESET" });
const errorResponse = (status) => Buffer.from(`HTTP/1.1 ${status} ${STATUS_CODES[status]}\r\nConnection: close\r\n\r\n`, "ascii");
const responses = { HPE_HEADER_OVERFLOW: errorResponse(431), HPE_CHUNK_EXTENSIONS_OVERFLOW: errorResponse(413), ERR_HTTP_REQUEST_TIMEOUT: errorResponse(408) };
const badRequestResponse = errorResponse(400);

function checkConnections() {
  if (this.headersTimeout === 0 && this.requestTimeout === 0) return;
  const expired = this[kConnections].expired(this.headersTimeout, this.requestTimeout);
  for (let index = 0; index < expired.length; index++) {
    const socket = expired[index].socket;
    if (socket) socketOnError.call(socket, codeError(Error, "ERR_HTTP_REQUEST_TIMEOUT", "Request timeout"));
  }
}

// Runs on 'listening': the server checks its connections' timeouts every connectionsCheckingInterval.
function setupConnectionsTracking() {
  this[kConnections] ||= new (require("internal/http_parser").ConnectionsList)();
  if (this[kConnectionsCheckingInterval]) clearInterval(this[kConnectionsCheckingInterval]);
  this[kConnectionsCheckingInterval] = setInterval(checkConnections.bind(this), this.connectionsCheckingInterval).unref();
}

function connectionListener(socket) {
  const server = this;
  socket.server = server;
  if (server.timeout && typeof socket.setTimeout === "function") socket.setTimeout(server.timeout);
  socket.on("timeout", socketOnTimeout);
  const parser = parsers.alloc();
  const lenient = server.insecureHTTPParser === undefined ? isLenient() : server.insecureHTTPParser;
  parser.initialize(HTTPParser.REQUEST, { type: "HTTPINCOMINGMESSAGE", socket }, server.maxHeaderSize || 0, lenient ? kLenientAll : kLenientNone, server[kConnections]);
  parser.socket = socket;
  socket.parser = parser;
  if (typeof server.maxHeadersCount === "number") parser.maxHeaderPairs = server.maxHeadersCount << 1;
  const state = { onData: null, onEnd: null, onClose: null, onDrain: null, outgoing: [], incoming: [], outgoingData: 0, requestsCount: 0, keepAliveTimeoutSet: false };
  state.onData = (chunk) => socketOnData(server, socket, parser, state, chunk);
  state.onEnd = () => socketOnEnd(server, socket, parser, state);
  state.onClose = () => socketOnClose(socket, state);
  state.onDrain = () => socketOnDrain(socket, state);
  socket.on("data", state.onData);
  socket.on("error", socketOnError);
  socket.on("end", state.onEnd);
  socket.on("close", state.onClose);
  socket.on("drain", state.onDrain);
  parser.onIncoming = (req, keepAlive) => parserOnIncoming(server, socket, state, req, keepAlive);
  socket.on("resume", onSocketResume);
  socket.setEncoding = socketSetEncoding;
  socket[kHttpPaused] = false;
}

function socketSetEncoding() {
  throw codeError(Error, "ERR_HTTP_SOCKET_ENCODING", "Changing the socket encoding is not allowed per RFC7230 Section 3.");
}

// A response's 'resume' while the connection waits for its writes must not let requests in.
function onSocketResume() {
  if (this[kHttpPaused]) this.pause();
}

function socketOnDrain(socket, state) {
  const needPause = state.outgoingData > socket.writableHighWaterMark;
  if (socket[kHttpPaused] && !needPause) {
    socket[kHttpPaused] = false;
    if (socket.parser) socket.parser.resume();
    socket.resume();
  }
  const message = socket._httpMessage;
  if (message && !message.finished && message._needDrain) {
    message._needDrain = false;
    message.emit("drain");
  }
}

function socketOnTimeout() {
  const req = this.parser?.incoming;
  const reqTimeout = req && !req.complete && req.emit("timeout", this);
  const res = this._httpMessage;
  const resTimeout = res && res.emit("timeout", this);
  const serverTimeout = this.server.emit("timeout", this);
  if (!reqTimeout && !resTimeout && !serverTimeout) this.destroy();
}

function socketOnClose(socket, state) {
  freeParser(socket.parser, null, socket);
  while (state.incoming.length) state.incoming.shift().destroy(connReset("aborted"));
}

function socketOnEnd(server, socket, parser, state) {
  const ret = parser.finish();
  if (ret instanceof Error) socketOnError.call(socket, ret);
  else if (!server.httpAllowHalfOpen) socket.end();
  else if (state.outgoing.length) state.outgoing[state.outgoing.length - 1]._last = true;
  else if (socket._httpMessage) socket._httpMessage._last = true;
  else socket.end();
}

function socketOnData(server, socket, parser, state, chunk) {
  const ret = parser.execute(chunk);
  onParserExecuteCommon(server, socket, parser, state, ret, chunk);
}

const noop = () => {};

function socketOnError(error) {
  this.removeListener("error", socketOnError);
  if (this.listenerCount("error", noop) === 0) this.on("error", noop);
  if (!this.server.emit("clientError", error, this)) {
    // Answer only when no response has started writing to the socket.
    if (this.writable && (!this._httpMessage || !this._httpMessage._headerSent)) {
      // Node's write reaches the kernel before its destroy, but pi's runs on another thread and a
      // destroy can drop it. So the socket stops reading, ends after the answer (a response still in
      // flight can no longer write, as on Node's destroyed socket), and is destroyed once that is out.
      this.pause();
      this.end(responses[error.code] || badRequestResponse, () => this.destroy(error));
      return;
    }
    this.destroy(error);
  }
}

function onParserExecuteCommon(server, socket, parser, state, ret, data) {
  if (ret instanceof Error) {
    prepareError(ret, parser, data);
    socketOnError.call(socket, ret);
  } else if (parser.incoming?.upgrade) {
    const req = parser.incoming;
    data ||= parser.getCurrentBuffer();
    socket.removeListener("data", state.onData);
    socket.removeListener("end", state.onEnd);
    socket.removeListener("close", state.onClose);
    socket.removeListener("drain", state.onDrain);
    socket.removeListener("error", socketOnError);
    socket.removeListener("timeout", socketOnTimeout);
    socket.removeListener("resume", onSocketResume);
    parser.finish();
    freeParser(parser, req, socket);
    const eventName = req.method === "CONNECT" ? "connect" : "upgrade";
    if (server.listenerCount(eventName) > 0) {
      const bodyHead = data.slice(ret, data.length);
      socket.readableFlowing = null;
      server.emit(eventName, req, socket, bodyHead);
    } else socket.destroy();
  } else if (parser.incoming && parser.incoming.method === "PRI") socket.destroy();
  if (socket[kHttpPaused] && socket.parser) socket.parser.pause();
}

function clearIncoming(req) {
  req ||= this;
  const parser = req.socket?.parser;
  if (parser && parser.incoming === req) {
    if (req.readableEnded) parser.incoming = null;
    else req.on("end", clearIncoming);
  }
}

function emitCloseNT(message) {
  if (!message._closed) {
    message.destroyed = true;
    message._closed = true;
    message.emit("close");
  }
}

function resOnFinish(req, res, socket, state, server) {
  state.incoming.shift();
  // A request nobody read is dumped so the next one can arrive.
  if (!req._consuming && !req._readableState.resumeScheduled) req._dump();
  res.detachSocket(socket);
  clearIncoming(req);
  process.nextTick(emitCloseNT, res);
  if (res._last) {
    if (typeof socket.destroySoon === "function") socket.destroySoon();
    else socket.end();
  } else if (state.outgoing.length === 0) {
    const keepAliveTimeout = Number.isFinite(server.keepAliveTimeout) && server.keepAliveTimeout >= 0 ? server.keepAliveTimeout : 0;
    const buffer = Number.isFinite(server.keepAliveTimeoutBuffer) && server.keepAliveTimeoutBuffer >= 0 ? server.keepAliveTimeoutBuffer : 1e3;
    if (keepAliveTimeout && typeof socket.setTimeout === "function") {
      socket.setTimeout(keepAliveTimeout + buffer);
      state.keepAliveTimeoutSet = true;
    }
  } else {
    const next = state.outgoing.shift();
    if (next) next.assignSocket(socket);
  }
}

function parserOnIncoming(server, socket, state, req, keepAlive) {
  if (state.keepAliveTimeoutSet) {
    socket.setTimeout(server.timeout || 0);
    state.keepAliveTimeoutSet = false;
  }
  if (req.upgrade) {
    req.upgrade = req.method === "CONNECT" || !!server.shouldUpgradeCallback(req);
    if (req.upgrade) return 2;
  }
  state.incoming.push(req);
  // Stop reading while the responses wait on the socket; the parser pauses after execute.
  if (!socket[kHttpPaused]) {
    const writable = socket._writableState;
    if ((writable && writable.needDrain) || state.outgoingData >= socket.writableHighWaterMark) {
      socket[kHttpPaused] = true;
      socket.pause();
    }
  }
  const res = new server[kServerResponse](req, { highWaterMark: socket.writableHighWaterMark, rejectNonStandardBodyWrites: server.rejectNonStandardBodyWrites });
  res._keepAliveTimeout = server.keepAliveTimeout;
  res._maxRequestsPerSocket = server.maxRequestsPerSocket;
  res._defaultKeepAlive = true;
  res.shouldKeepAlive = keepAlive;
  if (socket._httpMessage) state.outgoing.push(res);
  else res.assignSocket(socket);
  res.on("finish", () => resOnFinish(req, res, socket, state, server));
  let handled = false;
  if (req.httpVersionMajor === 1 && req.httpVersionMinor === 1) {
    if (server.requireHostHeader && req.headers.host === undefined) {
      res.writeHead(400, ["Connection", "close"]);
      res.end();
      return 0;
    }
    const limited = typeof server.maxRequestsPerSocket === "number" && server.maxRequestsPerSocket > 0;
    if (limited) {
      state.requestsCount++;
      res.maxRequestsOnConnectionReached = server.maxRequestsPerSocket <= state.requestsCount;
    }
    if (limited && server.maxRequestsPerSocket < state.requestsCount) {
      handled = true;
      server.emit("dropRequest", req, socket);
      res.writeHead(503);
      res.end();
    } else if (req.headers.expect !== undefined) {
      handled = true;
      if (continueExpression.test(req.headers.expect)) {
        res._expect_continue = true;
        if (server.listenerCount("checkContinue") > 0) server.emit("checkContinue", req, res);
        else {
          res.writeContinue();
          server.emit("request", req, res);
        }
      } else if (server.listenerCount("checkExpectation") > 0) server.emit("checkExpectation", req, res);
      else {
        res.writeHead(417);
        res.end();
      }
    }
  }
  if (!handled) server.emit("request", req, res);
  return 0;
}

module.exports = { connectionListener, setupConnectionsTracking, kConnections, kConnectionsCheckingInterval, kServerResponse, emitCloseNT };
