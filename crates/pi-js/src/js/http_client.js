// http.ClientRequest: an outgoing request over an Agent's socket, and its response parser.
const net = require("net");
const { Buffer } = require("buffer");
const { codeError, invalidArgType, validate } = require("internal/errors");
const { HTTPParser, checkIsHttpToken, freeParser, isLenient, kSkipPendingData, parsers, prepareError } = require("internal/http_common");
const { OutgoingMessage, kHeaders } = require("internal/http_outgoing");

const kOptions = Symbol("kRequestOptions");
const kLenientAll = HTTPParser.kLenientAll | 0;
const kLenientNone = HTTPParser.kLenientNone | 0;
const NO_BODY = new Set(["GET", "HEAD", "DELETE", "OPTIONS", "TRACE", "CONNECT"]);
const hangUp = (message = "socket hang up") => Object.assign(new Error(message), { code: "ECONNRESET" });

function validateHost(host, name) {
  if (host !== null && host !== undefined && typeof host !== "string") throw invalidArgType(`options.${name}`, "of type string", host);
  return host;
}

function ClientRequest(input, options, callback) {
  if (!(this instanceof ClientRequest)) return new ClientRequest(input, options, callback);
  OutgoingMessage.call(this);
  if (typeof input === "string") input = require("url").urlToHttpOptions(new URL(input));
  else if (input instanceof URL) input = require("url").urlToHttpOptions(input);
  else {
    callback = options;
    options = input;
    input = null;
  }
  if (typeof options === "function") {
    callback = options;
    options = input || {};
  } else options = { ...input, ...options };
  const defaultAgent = options._defaultAgent || require("http").globalAgent;
  let agent = options.agent;
  if (agent === false) agent = new defaultAgent.constructor();
  else if (agent === null || agent === undefined) {
    if (typeof options.createConnection !== "function") agent = defaultAgent;
  } else if (typeof agent.addRequest !== "function") {
    throw invalidArgType("options.agent", "of type Agent-like Object, undefined, or false", agent);
  }
  this.agent = agent;
  const protocol = options.protocol || defaultAgent.protocol;
  const expected = (agent && agent.protocol) || defaultAgent.protocol;
  if (options.path && /[\u0000- ]/.test(String(options.path))) throw codeError(TypeError, "ERR_UNESCAPED_CHARACTERS", "Request path contains unescaped characters");
  if (protocol !== expected) throw codeError(TypeError, "ERR_INVALID_PROTOCOL", `Protocol "${protocol}" not supported. Expected "${expected}"`);
  const defaultPort = options.defaultPort || (agent && agent.defaultPort);
  const port = (options.port = options.port || defaultPort || 80);
  const host = (options.host = validateHost(options.hostname, "hostname") || validateHost(options.host, "host") || "localhost");
  const setHost = options.setHost === undefined || !!options.setHost;
  this.socketPath = options.socketPath;
  if (options.timeout !== undefined) {
    if (typeof options.timeout !== "number") throw invalidArgType("timeout", "of type number", options.timeout);
    this.timeout = options.timeout;
  }
  if (options.signal) require("stream").addAbortSignal(options.signal, this);
  let method = options.method;
  if (method !== null && method !== undefined && typeof method !== "string") throw invalidArgType("options.method", "of type string", method);
  if (method) {
    if (!checkIsHttpToken(method)) throw codeError(TypeError, "ERR_INVALID_HTTP_TOKEN", `Method must be a valid HTTP token ["${method}"]`);
    method = method.toUpperCase();
  } else method = "GET";
  const { maxHeaderSize, insecureHTTPParser, joinDuplicateHeaders } = options;
  if (maxHeaderSize !== undefined) validate.integer(maxHeaderSize, "maxHeaderSize", 0);
  if (insecureHTTPParser !== undefined) validate.boolean(insecureHTTPParser, "options.insecureHTTPParser");
  if (joinDuplicateHeaders !== undefined) validate.boolean(joinDuplicateHeaders, "options.joinDuplicateHeaders");
  Object.assign(this, { method, path: options.path || "/", host, protocol, maxHeaderSize, insecureHTTPParser, joinDuplicateHeaders });
  Object.assign(this, { _ended: false, res: null, aborted: false, upgradeOrConnect: false, parser: null, maxHeadersCount: null, reusedSocket: false, _closed: false });
  if (callback) this.once("response", callback);
  this.useChunkedEncodingByDefault = !NO_BODY.has(method);
  if (agent) {
    if (!agent.keepAlive && !Number.isFinite(agent.maxSockets)) {
      this._last = true;
      this.shouldKeepAlive = false;
    } else {
      this._last = false;
      this.shouldKeepAlive = true;
    }
  }
  if (!Array.isArray(options.headers)) {
    if (options.headers) for (const key of Object.keys(options.headers)) this.setHeader(key, options.headers[key]);
    if (host && !this.getHeader("host") && setHost) {
      let hostHeader = host;
      if (hostHeader.indexOf(":") !== -1 && hostHeader.includes(":", hostHeader.indexOf(":") + 1) && hostHeader[0] !== "[") hostHeader = `[${hostHeader}]`;
      if (port && +port !== defaultPort) hostHeader += `:${port}`;
      this.setHeader("Host", hostHeader);
    }
    if (options.auth && !this.getHeader("Authorization")) this.setHeader("Authorization", `Basic ${Buffer.from(options.auth).toString("base64")}`);
    if (this.getHeader("expect")) this._storeHeader(`${method} ${this.path} HTTP/1.1\r\n`, this[kHeaders]);
  } else this._storeHeader(`${method} ${this.path} HTTP/1.1\r\n`, options.headers);
  const connectOptions = { ...options };
  delete connectOptions.signal;
  this[kOptions] = connectOptions;
  if (agent) agent.addRequest(this, connectOptions);
  else {
    this._last = true;
    this.shouldKeepAlive = false;
    if (typeof options.createConnection === "function") {
      let done = false;
      const oncreate = (error, socket) => {
        if (done) return;
        done = true;
        if (error) process.nextTick(() => this.emit("error", error));
        else this.onSocket(socket);
      };
      try {
        const socket = options.createConnection(connectOptions, oncreate);
        if (socket) oncreate(null, socket);
      } catch (error) {
        oncreate(error);
      }
    } else this.onSocket(net.createConnection(connectOptions));
  }
}
Object.setPrototypeOf(ClientRequest.prototype, OutgoingMessage.prototype);
Object.setPrototypeOf(ClientRequest, OutgoingMessage);

ClientRequest.prototype._implicitHeader = function () {
  if (this._header) throw codeError(Error, "ERR_HTTP_HEADERS_SENT", "Cannot render headers after they are sent to the client");
  this._storeHeader(`${this.method} ${this.path} HTTP/1.1\r\n`, this[kHeaders]);
};

// perf_hooks 'http' entries (internal/perf_net).
ClientRequest.prototype._finish = function _finish() {
  OutgoingMessage.prototype._finish.call(this);
  internal.perfNet?.clientStart(this);
};

ClientRequest.prototype.abort = function () {
  if (this.aborted) return;
  this.aborted = true;
  process.nextTick(() => this.emit("abort"));
  this.destroy();
};

ClientRequest.prototype.destroy = function (error) {
  if (this.destroyed) return this;
  this.destroyed = true;
  if (this.res) this.res._dump();
  this._destroyError = error;
  if (this.socket) this.socket.destroy(error);
  return this;
};

ClientRequest.prototype.onSocket = function (socket, error) {
  process.nextTick(() => {
    if (error) return this._fail(socket, error);
    if (this.destroyed) {
      this._fail(socket, this._destroyError);
      return;
    }
    tickOnSocket(this, socket);
  });
};

ClientRequest.prototype._fail = function (socket, error) {
  if (socket && !socket.destroyed) socket.destroy();
  if (!this._hadError) {
    this._hadError = true;
    this.emit("error", error || hangUp());
  }
  this._closed = true;
  this.emit("close");
};

function deferToConnect(req, apply) {
  if (req.socket && !req.socket.connecting) apply(req.socket);
  else req.once("socket", (socket) => (socket.connecting ? socket.once("connect", () => apply(socket)) : apply(socket)));
}
ClientRequest.prototype.setNoDelay = function (noDelay) {
  deferToConnect(this, (socket) => socket.setNoDelay(noDelay));
};
ClientRequest.prototype.setSocketKeepAlive = function (enable, delay) {
  deferToConnect(this, (socket) => socket.setKeepAlive(enable, delay));
};
ClientRequest.prototype.setTimeout = function (msecs, callback) {
  if (callback) this.once("timeout", callback);
  this.timeout = msecs;
  if (this.socket) this.socket.setTimeout(msecs);
  return this;
};
ClientRequest.prototype.clearTimeout = function (callback) {
  this.setTimeout(0, callback);
};

const statusIsInformational = (status) => status < 200 && status >= 100 && status !== 101;

function tickOnSocket(req, socket) {
  const parser = parsers.alloc();
  req.socket = socket;
  const lenient = req.insecureHTTPParser === undefined ? isLenient() : req.insecureHTTPParser;
  parser.initialize(HTTPParser.RESPONSE, { type: "HTTPINCOMINGMESSAGE", req }, req.maxHeaderSize || 0, lenient ? kLenientAll : kLenientNone);
  parser.socket = socket;
  parser.outgoing = req;
  req.parser = parser;
  socket.parser = parser;
  socket._httpMessage = req;
  if (typeof req.maxHeadersCount === "number") parser.maxHeaderPairs = req.maxHeadersCount << 1;
  parser.joinDuplicateHeaders = req.joinDuplicateHeaders;
  parser.onIncoming = (res, shouldKeepAlive) => onIncoming(res, shouldKeepAlive);
  if (req.timeout !== undefined) socket.setTimeout(req.timeout);

  function onIncoming(res, shouldKeepAlive) {
    if (req.res) {
      // A second response: drop it, and whatever is still pending for the first.
      socket.destroy();
      if (socket.parser) {
        socket.parser.incoming = req.res;
        socket.parser.incoming[kSkipPendingData] = true;
      }
      return 0;
    }
    req.res = res;
    if (res.upgrade) return 2;
    if (req.method === "CONNECT") {
      res.upgrade = true;
      return 2;
    }
    if (statusIsInformational(res.statusCode)) {
      req.res = null;
      if (res.statusCode === 100) req.emit("continue");
      const { statusCode, statusMessage, httpVersion, httpVersionMajor, httpVersionMinor, headers, rawHeaders } = res;
      req.emit("information", { statusCode, statusMessage, httpVersion, httpVersionMajor, httpVersionMinor, headers, rawHeaders });
      return 1;
    }
    if (req.shouldKeepAlive && !shouldKeepAlive && !req.upgradeOrConnect) req.shouldKeepAlive = false;
    internal.perfNet?.clientResponse(req, res);
    res.req = req;
    res.on("end", onResponseEnd);
    req.on("finish", onFinish);
    socket.on("timeout", onResponseTimeout);
    if (req.aborted || !req.emit("response", res)) res._dump();
    if (req.method === "HEAD") return 1;
    if (res.statusCode === 304) {
      res.complete = true;
      return 1;
    }
    return 0;
  }
  const onData = (chunk) => {
    const ret = parser.execute(chunk);
    if (ret instanceof Error) {
      prepareError(ret, parser, chunk);
      freeParser(parser, req, socket);
      socket.removeListener("data", onData);
      socket.removeListener("end", onEnd);
      socket.destroy();
      req._hadError = true;
      req.emit("error", ret);
    } else if (parser.incoming?.upgrade) {
      const res = parser.incoming;
      req.res = res;
      socket.removeListener("data", onData);
      socket.removeListener("end", onEnd);
      socket.removeListener("drain", onDrain);
      socket.removeListener("timeout", onTimeout);
      socket.removeListener("timeout", onResponseTimeout);
      parser.finish();
      freeParser(parser, req, socket);
      const bodyHead = chunk.slice(ret, chunk.length);
      const event = req.method === "CONNECT" ? "connect" : "upgrade";
      if (req.listenerCount(event) > 0) {
        req.upgradeOrConnect = true;
        socket.emit("agentRemove");
        socket.removeListener("close", onClose);
        socket.removeListener("error", onError);
        socket._httpMessage = null;
        socket.readableFlowing = null;
        req.emit(event, res, socket, bodyHead);
        req.destroyed = true;
        req._closed = true;
        req.emit("close");
      } else socket.destroy();
    } else if (parser.incoming?.complete && !statusIsInformational(parser.incoming.statusCode)) {
      // A 1xx is followed by the final response, so the parser stays.
      socket.removeListener("data", onData);
      socket.removeListener("end", onEnd);
      socket.removeListener("drain", onDrain);
      freeParser(parser, req, socket);
    }
  };
  const finishParser = () => {
    const current = socket.parser;
    if (current) {
      current.finish();
      freeParser(current, req, socket);
    }
  };
  const onEnd = () => {
    if (!req.res && !req._hadError) {
      req._hadError = true;
      req.emit("error", hangUp());
    }
    finishParser();
    socket.destroy();
  };
  const onError = (error) => {
    if (!req._hadError) {
      req._hadError = true;
      req.emit("error", error);
    }
    finishParser();
    socket.removeListener("data", onData);
    socket.removeListener("end", onEnd);
    socket.destroy();
  };
  const onClose = () => {
    const current = socket.parser;
    const res = req.res;
    req.destroyed = true;
    if (res) {
      if (!res.complete) res.destroy(hangUp("aborted"));
      req._closed = true;
      req.emit("close");
      if (!res.aborted && res.readable) res.push(null);
    } else {
      if (!req._hadError) {
        req._hadError = true;
        req.emit("error", req._destroyError || hangUp());
      }
      req._closed = true;
      req.emit("close");
    }
    if (current) {
      current.finish();
      freeParser(current, req, socket);
    }
  };
  const onTimeout = () => req.emit("timeout");
  const onResponseTimeout = () => req.res?.emit("timeout");
  const onDrain = () => {
    if (req._needDrain) {
      req._needDrain = false;
      req.emit("drain");
    }
  };
  const onFinish = () => {
    if (req._ended && req.shouldKeepAlive) keepAlive();
  };
  function onResponseEnd() {
    socket.removeListener("timeout", onResponseTimeout);
    req._ended = true;
    if (!req.shouldKeepAlive) {
      if (socket.writable) socket.destroySoon();
    } else if (!this.aborted && (req.writableFinished || (req.finished && req._pending.length === 0))) {
      // Node's socket writes finish before the response can arrive, but ours finish on another
      // thread; the socket keeps the request's last bytes in order ahead of the next request's.
      keepAlive();
    }
  }
  function detach() {
    socket.removeListener("data", onData);
    socket.removeListener("end", onEnd);
    socket.removeListener("error", onError);
    socket.removeListener("close", onClose);
    socket.removeListener("timeout", onTimeout);
    socket.removeListener("timeout", onResponseTimeout);
    socket.removeListener("drain", onDrain);
    req.removeListener("finish", onFinish);
  }
  function keepAlive() {
    detach();
    if (req.timeout !== undefined) socket.setTimeout(0);
    req.destroyed = true;
    // The response must not destroy the socket once another request owns it.
    if (req.res) req.res.socket = null;
    if (req.agent && socket.listenerCount("free")) socket.emit("free");
    else if (req.agent) req.agent.emit("free", socket, req[kOptions]);
    else socket.destroy();
    const close = () => {
      process.nextTick(() => {
        req._closed = true;
        req.emit("close");
      });
    };
    // As in Node, 'close' follows 'finish'.
    if (req.writableFinished) close();
    else req.once("finish", close);
  }
  socket.on("error", onError);
  socket.on("data", onData);
  socket.on("end", onEnd);
  socket.on("close", onClose);
  socket.on("drain", onDrain);
  socket.on("timeout", onTimeout);
  req.emit("socket", socket);
  req._flushOutput(socket);
}

module.exports = { ClientRequest };
