// process.binding('buffer'): Node's node_buffer.cc entry points over this runtime's Buffer.
const { Buffer, constants, isUtf8, isAscii } = require("buffer");
const { codeError } = require("internal/errors");

// internal/util encodingsMap, which Node's lib passes to the binding as numbers.
const ENCODINGS = ["ascii", "utf8", "base64", "utf16le", "latin1", "hex", "buffer", "base64url"];

const view = (value) => Buffer.from(value.buffer ?? value, value.byteOffset ?? 0, value.byteLength);

function normalizeCompare(value, aLength, bLength) {
  if (value === 0) return aLength > bLength ? 1 : aLength < bLength ? -1 : 0;
  return value > 0 ? 1 : -1;
}

// SLICE_START_END in node_buffer.cc.
function slicer(encoding) {
  return function (start, end) {
    const buffer = view(this);
    start = start === undefined ? 0 : Math.max(0, Math.trunc(Number(start)) || 0);
    end = end === undefined ? buffer.length : Math.max(0, Math.trunc(Number(end)) || 0);
    if (end < start) end = start;
    if (end > buffer.length) throw codeError(RangeError, "ERR_OUT_OF_RANGE", "Index out of range");
    return buffer.toString(encoding, start, end);
  };
}

function writer(encoding) {
  return function (string, offset, length) {
    if (typeof string !== "string") throw codeError(TypeError, "ERR_INVALID_ARG_TYPE", "argument must be a string");
    const buffer = view(this);
    offset = offset === undefined ? 0 : Math.trunc(Number(offset)) || 0;
    if (offset < 0 || offset > buffer.length) {
      throw codeError(RangeError, "ERR_BUFFER_OUT_OF_BOUNDS", '"offset" is outside of buffer bounds');
    }
    const room = buffer.length - offset;
    length = length === undefined ? room : Math.min(room, Math.max(0, Math.trunc(Number(length)) || 0));
    return buffer.write(string, offset, length, encoding);
  };
}

function named(name, fn) {
  return () => Object.defineProperty(fn, "name", { value: name });
}

function search() {
  return function (buffer, value, byteOffset, encoding, dir) {
    const found = view(buffer)[dir ? "indexOf" : "lastIndexOf"];
    return Reflect.apply(found, view(buffer), [value, byteOffset, ENCODINGS[encoding]]);
  };
}

function swapper(size) {
  return function (buffer) {
    const bytes = view(buffer);
    for (let at = 0; at + size <= bytes.length; at += size) bytes.subarray(at, at + size).reverse();
    return buffer;
  };
}

module.exports = {
  atob: named("atob", (input) => {
    let data = `${input}`.replace(/[\t\n\f\r ]/g, "");
    if (data.length % 4 === 0) data = data.replace(/={1,2}$/, "");
    if (/[^A-Za-z0-9+/]/.test(data)) return -2;
    if (data.length % 4 === 1) return -1;
    return Buffer.from(data, "base64").toString("latin1");
  }),
  btoa: named("btoa", (input) => {
    input = `${input}`;
    for (let index = 0; index < input.length; index++) if (input.charCodeAt(index) > 255) return -1;
    return Buffer.from(input, "latin1").toString("base64");
  }),
  byteLengthUtf8: named("byteLengthUtf8", (string) => Buffer.byteLength(`${string}`, "utf8")),
  copy: named("copy", (source, target, targetStart, sourceStart, count) => {
    view(target).set(view(source).subarray(sourceStart, sourceStart + count), targetStart);
    return count;
  }),
  compare: named("compare", (a, b) => Buffer.compare(view(a), view(b))),
  compareOffset: named("compareOffset", (source, target, targetStart, sourceStart, targetEnd, sourceEnd) => {
    const [from, to] = [view(source), view(target)];
    if (sourceStart > from.length) throw codeError(RangeError, "ERR_OUT_OF_RANGE", 'The value of "sourceStart" is out of range.');
    if (targetStart > to.length) throw codeError(RangeError, "ERR_OUT_OF_RANGE", 'The value of "targetStart" is out of range.');
    const count = Math.min(sourceEnd - sourceStart, targetEnd - targetStart, from.length - sourceStart);
    const compared = count > 0
      ? Buffer.compare(from.subarray(sourceStart, sourceStart + count), to.subarray(targetStart, targetStart + count))
      : 0;
    return normalizeCompare(compared, sourceEnd - sourceStart, targetEnd - targetStart);
  }),
  fill: named("fill", (buffer, value, start, end, encoding) => {
    const bytes = view(buffer);
    if (start > end || end > bytes.length) return -2;
    if (typeof value === "number") {
      bytes.fill(value & 255, start, end);
      return undefined;
    }
    const pattern = typeof value === "string" ? Buffer.from(value, encoding) : view(value);
    if (pattern.length === 0) return -1;
    for (let at = start; at < end; at += pattern.length) bytes.set(pattern.subarray(0, Math.min(pattern.length, end - at)), at);
    return undefined;
  }),
  indexOfBuffer: named("indexOfBuffer", search()),
  indexOfNumber: named("indexOfNumber", (buffer, number, byteOffset, dir) => search()(buffer, number, byteOffset, 1, dir)),
  indexOfString: named("indexOfString", search()),
  copyArrayBuffer: named("copyArrayBuffer", (destination, destinationOffset, source, sourceOffset, count) => {
    new Uint8Array(destination, destinationOffset, count).set(new Uint8Array(source, sourceOffset, count));
  }),
  createUnsafeArrayBuffer: named("createUnsafeArrayBuffer", (size) => new ArrayBuffer(size)),
  swap16: named("swap16", swapper(2)),
  swap32: named("swap32", swapper(4)),
  swap64: named("swap64", swapper(8)),
  isUtf8: named("isUtf8", (input) => isUtf8(input)),
  isAscii: named("isAscii", (input) => isAscii(input)),
  kMaxLength: () => constants.MAX_LENGTH,
  kStringMaxLength: () => constants.MAX_STRING_LENGTH,
  asciiSlice: named("asciiSlice", slicer("ascii")),
  base64Slice: named("base64Slice", slicer("base64")),
  base64urlSlice: named("base64urlSlice", slicer("base64url")),
  latin1Slice: named("latin1Slice", slicer("latin1")),
  hexSlice: named("hexSlice", slicer("hex")),
  ucs2Slice: named("ucs2Slice", slicer("ucs2")),
  utf8Slice: named("utf8Slice", slicer("utf8")),
  base64Write: named("base64Write", writer("base64")),
  base64urlWrite: named("base64urlWrite", writer("base64url")),
  hexWrite: named("hexWrite", writer("hex")),
  ucs2Write: named("ucs2Write", writer("ucs2")),
  asciiWriteStatic: named("asciiWriteStatic", writer("ascii")),
  latin1WriteStatic: named("latin1WriteStatic", writer("latin1")),
  utf8WriteStatic: named("utf8WriteStatic", writer("utf8")),
};
