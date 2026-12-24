// internalBinding('http_parser'): HTTPParser and ConnectionsList over llhttp (native.http).
const { Buffer } = require("buffer");
const nativeHttp = native.http;
const bufferPrototype = Buffer.prototype;

const released = new FinalizationRegistry((id) => nativeHttp.close(id));
const lenientFlags = ["Headers", "ChunkedLength", "KeepAlive", "TransferEncoding", "Version", "DataAfterClose", "OptionalLFAfterCR", "OptionalCRLFAfterChunk", "OptionalCRBeforeLF", "SpacesAfterChunkSize"];

function checkInt32(value, name) {
  if (typeof value !== "number" || value !== (value | 0)) {
    throw Object.assign(new TypeError(`The "${name}" argument must be an int32`), { code: "ERR_INVALID_ARG_TYPE" });
  }
}

let settings;
let listId;
class ConnectionsList {
  #id = nativeHttp.listCreate();

  constructor() {
    released.register(this, this.#id);
  }

  all() {
    return nativeHttp.listAll(this.#id);
  }

  idle() {
    return nativeHttp.listIdle(this.#id);
  }

  active() {
    return nativeHttp.listActive(this.#id);
  }

  expired(headersTimeout, requestTimeout) {
    if (typeof headersTimeout !== "number" || typeof requestTimeout !== "number") {
      throw Object.assign(new TypeError("headersTimeout and requestTimeout must be numbers"), { code: "ERR_INVALID_ARG_TYPE" });
    }
    return nativeHttp.listExpired(this.#id, headersTimeout >>> 0, requestTimeout >>> 0);
  }

  static {
    listId = (list) => list.#id;
  }
}

class HTTPParser {
  #id = nativeHttp.create();

  constructor() {
    released.register(this, this.#id, this);
  }

  initialize(type, resource, maxHeaderSize, lenient, connections) {
    checkInt32(type, "type");
    if (resource === null || typeof resource !== "object") {
      throw Object.assign(new TypeError("The \"resource\" argument must be an object"), { code: "ERR_INVALID_ARG_TYPE" });
    }
    let max = 0;
    if (arguments.length > 2) {
      if (typeof maxHeaderSize !== "number") throw Object.assign(new TypeError("The \"maxHeaderSize\" argument must be a number"), { code: "ERR_INVALID_ARG_TYPE" });
      max = maxHeaderSize;
    }
    if (!(max >= 1)) max = (settings ??= require("internal/http_common").settings).maxHeaderSize;
    let flags = 0;
    if (arguments.length > 3) {
      checkInt32(lenient, "lenient");
      flags = lenient;
    }
    let list;
    if (arguments.length > 4 && connections !== null && connections !== undefined) {
      if (!(connections instanceof ConnectionsList)) throw Object.assign(new TypeError("The \"connections\" argument must be a ConnectionsList"), { code: "ERR_INVALID_ARG_TYPE" });
      list = listId(connections);
    }
    nativeHttp.initialize(this.#id, this, type, Math.trunc(max), flags >>> 0, list);
  }

  execute(buffer) {
    return nativeHttp.execute(this.#id, this, buffer, bufferPrototype);
  }

  finish() {
    return nativeHttp.finish(this.#id, this, bufferPrototype);
  }

  pause() {
    nativeHttp.pause(this.#id);
  }

  resume() {
    nativeHttp.resume(this.#id);
  }

  // pi's sockets are not libuv streams, so a parser always reads through 'data' events.
  consume() {
    throw Object.assign(new TypeError("The stream is not a StreamBase handle"), { code: "ERR_INVALID_ARG_TYPE" });
  }

  unconsume() {}

  getCurrentBuffer() {
    const bytes = nativeHttp.currentBuffer(this.#id);
    return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.length);
  }

  close() {
    released.unregister(this);
    nativeHttp.close(this.#id);
  }

  free() {}

  remove() {
    nativeHttp.remove(this.#id);
  }
}

// The order of Node's binding, which defines `constructor` last.
for (const name of ["close", "free", "remove", "execute", "finish", "initialize", "pause", "resume", "consume", "unconsume", "getCurrentBuffer", "constructor"]) {
  const descriptor = Object.getOwnPropertyDescriptor(HTTPParser.prototype, name);
  delete HTTPParser.prototype[name];
  Object.defineProperty(HTTPParser.prototype, name, descriptor);
}

const constants = { REQUEST: 1, RESPONSE: 2, kOnMessageBegin: 0, kOnHeaders: 1, kOnHeadersComplete: 2, kOnBody: 3, kOnMessageComplete: 4, kOnExecute: 5, kOnTimeout: 6, kLenientNone: 0 };
lenientFlags.forEach((name, bit) => (constants[`kLenient${name}`] = 1 << bit));
constants.kLenientAll = (1 << lenientFlags.length) - 1;
for (const [name, value] of Object.entries(constants)) {
  Object.defineProperty(HTTPParser, name, { value, writable: true, enumerable: true, configurable: true });
}

module.exports = { HTTPParser, ConnectionsList, methods: nativeHttp.methods, allMethods: nativeHttp.allMethods, llhttpVersion: nativeHttp.version };
