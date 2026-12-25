// MessagePort and structuredClone share the same wire format and transfer checks.
const { codeError, invalidArgType } = require("internal/errors");
const endpoints = new WeakMap();
const untransferable = new WeakSet();
const detached = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "detached").get;
const transfer = ArrayBuffer.prototype.transfer;
const HOST_PORT = 0xfe;
const HOST_SHARED = 0xfd;
const HOST_BLOB = 0xfc;

const domException = (message, name) => new (require("internal/web").DOMException)(message, name);
const dataCloneError = (message) => domException(message, "DataCloneError");

let CloneSerializer;
function defineSerializer() {
  const { Serializer } = require("internal/v8_serdes");
  CloneSerializer = class CloneSerializer extends Serializer {
    constructor(ports) {
      super();
      this._ports = ports;
      this._shared = [];
    }
    _writeObject(value, kind) {
      if (endpoints.has(value)) {
        const index = this._ports.indexOf(value);
        if (index < 0) throw dataCloneError("Object that needs transfer was found in message but not listed in transferList");
        this._assign(value);
        this._tag("\\");
        this.writeUint32(HOST_PORT);
        return this.writeUint32(index);
      }
      if (kind === "SharedArrayBuffer") {
        this._assign(value);
        this._tag("\\");
        this.writeUint32(HOST_SHARED);
        this._shared.push(value);
        return this.writeUint32(this._shared.length - 1);
      }
      if (kind === "EventTarget" && value instanceof require("internal/worker_ports").BroadcastChannel) {
        throw dataCloneError(`${String(value)} could not be cloned.`);
      }
      if ((kind === "Blob" || kind === "File") && value instanceof require("buffer").Blob) {
        this._assign(value);
        this._tag("\\");
        this.writeUint32(HOST_BLOB);
        return this.writeValue(require("internal/blob_file").serialize(value));
      }
      return super._writeObject(value, kind);
    }
    _writeHostObject(value) {
      throw dataCloneError(`${String(value)} could not be cloned.`);
    }
  };
  CloneSerializer.prototype._getDataCloneError = function DataCloneError(message) {
    return dataCloneError(message);
  };
}

let CloneDeserializer;
function defineDeserializer() {
  const { Deserializer } = require("internal/v8_deserializer");
  CloneDeserializer = class CloneDeserializer extends Deserializer {
    constructor(buffer, ports, shared) {
      super(buffer);
      this._ports = ports;
      this._shared = shared || [];
    }
    _readHostObject() {
      const tag = this.readUint32();
      if (tag === HOST_PORT) return this._ports[this.readUint32()];
      if (tag === HOST_BLOB) return require("internal/blob_file").deserialize(this.readValue());
      if (tag !== HOST_SHARED) throw new Error("Unable to deserialize cloned data.");
      const shared = this._shared[this.readUint32()];
      if (shared === undefined) throw new Error("Unable to deserialize cloned data.");
      return shared;
    }
  };
}

function transferItems(transferList) {
  if (transferList === undefined || transferList === null) return [];
  if (typeof transferList !== "object") throw invalidArgType("transferList", "an Array or an object", transferList);
  const list = Array.isArray(transferList) ? transferList : transferList.transfer;
  if (list === undefined) return [];
  if (list === null || typeof list[Symbol.iterator] !== "function") {
    throw invalidArgType("options.transfer", "an Array", list);
  }
  return [...list];
}

// Serialize `value`, then detach what the transfer list moves. Most messages move nothing, so
// the empty lists are passed on as they are.
function serialize(value, transferList, source) {
  const ports = [];
  const buffers = [];
  if (transferList !== undefined && transferList !== null) collectTransfers(transferList, source, ports, buffers);
  if (CloneSerializer === undefined) defineSerializer();
  const serializer = new CloneSerializer(ports);
  serializer.writeHeader();
  // The native queue carries bytes only. Zero means fixed; one encodes a resizable maximum of zero.
  for (let i = 0; i < buffers.length; i++) {
    const buffer = buffers[i];
    serializer.transferArrayBuffer(i, buffer);
    serializer.writeUint32(buffer.resizable ? buffer.maxByteLength + 1 : 0);
  }
  serializer.writeValue(value);
  // The bytes as they are: the native post copies them, and a Buffer would load node:buffer.
  const data = serializer._bytes.subarray(0, serializer._length);
  // Accessors visited during serialization can themselves transfer a buffer or port.
  for (const buffer of buffers) {
    if (detached.call(buffer)) throw dataCloneError("Cannot transfer object of unsupported type.");
  }
  for (const port of ports) {
    if (endpoints.get(port).closed) throw dataCloneError("MessagePort in transfer list is already detached");
  }
  const moved = buffers.length === 0 ? buffers : buffers.map((buffer) => new Uint8Array(transfer.call(buffer)));
  for (const port of ports) endpoints.get(port).detach(true);
  return {
    data,
    buffers: moved,
    ports: ports.length === 0 ? ports : ports.map((port) => endpoints.get(port).id),
    shared: serializer._shared,
  };
}

function collectTransfers(transferList, source, ports, buffers) {
  for (const item of transferItems(transferList)) {
    if (item !== null && typeof item === "object" && untransferable.has(item)) {
      throw dataCloneError("An ArrayBuffer is marked as untransferable");
    }
    const endpoint = endpoints.get(item);
    if (endpoint) {
      if (item === source) throw dataCloneError("Transfer list contains source port");
      if (endpoint.closed || endpoint.closing) throw dataCloneError("MessagePort in transfer list is already detached");
      if (ports.includes(item)) throw dataCloneError("Transfer list contains duplicate MessagePort");
      ports.push(item);
    } else {
      let isDetached;
      try {
        isDetached = detached.call(item);
      } catch {
        throw codeError(TypeError, "ERR_INVALID_TRANSFER_OBJECT", "Found invalid object in transferList");
      }
      if (isDetached || internal.nonDetachable.has(item)) throw dataCloneError("Cannot transfer object of unsupported type.");
      if (buffers.includes(item)) throw dataCloneError("Transfer list contains duplicate ArrayBuffer");
      buffers.push(item);
    }
  }
}

function deserialize(envelope, createPort) {
  const ids = envelope.ports;
  const ports = ids.length === 0 ? ids : ids.map(createPort);
  if (CloneDeserializer === undefined) defineDeserializer();
  const deserializer = new CloneDeserializer(envelope.data, ports, envelope.shared);
  const buffers = envelope.buffers;
  deserializer.readHeader();
  for (let i = 0; i < buffers.length; i++) {
    const bytes = buffers[i];
    const limit = deserializer.readUint32();
    let buffer = bytes.buffer;
    if (limit && !buffer.resizable) {
      buffer = new ArrayBuffer(bytes.byteLength, { maxByteLength: limit - 1 });
      new Uint8Array(buffer).set(bytes);
    }
    deserializer.transferArrayBuffer(i, buffer);
  }
  return { value: deserializer.readValue(), ports };
}

module.exports = { endpoints, untransferable, transferItems, serialize, deserialize, domException };
