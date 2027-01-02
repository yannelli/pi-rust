// node:string_decoder: decode byte chunks without splitting multi-byte characters.
const { Buffer } = require("buffer");
const { TextDecoder } = require("internal/web");

function normalize(name) {
  const lower = String(name || "utf8").toLowerCase();
  if (lower === "utf-8") return "utf8";
  if (lower === "ucs2" || lower === "ucs-2" || lower === "utf-16le") return "utf16le";
  if (lower === "binary") return "latin1";
  if (!Buffer.isEncoding(lower)) {
    throw Object.assign(new TypeError(`Unknown encoding: ${name}`), { code: "ERR_UNKNOWN_ENCODING" });
  }
  return lower;
}

// Unlike TextDecoder, StringDecoder preserves unpaired UTF-16 code units.
function utf16Text(bytes, end) {
  let text = "";
  const units = [];
  for (let i = 0; i + 1 < end; i += 2) {
    units.push(bytes[i] | (bytes[i + 1] << 8));
    if (units.length === 4096) {
      text += String.fromCharCode(...units);
      units.length = 0;
    }
  }
  return text + String.fromCharCode(...units);
}

class StringDecoder {
  #decoder = null;
  #pending = Buffer.alloc(0);
  constructor(encoding) {
    this.encoding = normalize(encoding);
    if (this.encoding === "utf8") this.#decoder = new TextDecoder("utf-8", { ignoreBOM: true });
  }
  #writeUtf16(bytes) {
    const pending = this.#pending.length;
    const joined = pending ? Buffer.concat([this.#pending, bytes]) : bytes;
    // Complete the pending unit or pair before looking for a new partial tail.
    const needed = pending === 0 ? 0 : pending === 1 ? 2 : 4;
    let end = joined.length;
    if (end < needed) end = 0;
    else if (end % 2) end--;
    else if (end > needed && (joined[end - 1] & 0xfc) === 0xd8) end -= 2;
    this.#pending = Buffer.from(joined.subarray(end));
    return utf16Text(joined, end);
  }
  write(chunk) {
    if (typeof chunk === "string") return chunk;
    const bytes = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength);
    if (this.#decoder) return this.#decoder.decode(bytes, { stream: true });
    if (this.encoding === "utf16le") return this.#writeUtf16(bytes);
    if (this.encoding === "base64" || this.encoding === "base64url") {
      const joined = Buffer.concat([this.#pending, bytes]);
      const usable = joined.length - (joined.length % 3);
      this.#pending = joined.subarray(usable);
      return joined.subarray(0, usable).toString(this.encoding);
    }
    return bytes.toString(this.encoding);
  }
  end(chunk) {
    let text = chunk === undefined ? "" : this.write(chunk);
    if (this.#decoder) text += this.#decoder.decode();
    else if (this.#pending.length) {
      text += this.encoding === "utf16le" ? utf16Text(this.#pending, this.#pending.length) : this.#pending.toString(this.encoding);
      this.#pending = Buffer.alloc(0);
    }
    return text;
  }
  text(chunk, start) {
    this.#decoder?.decode();
    this.#pending = Buffer.alloc(0);
    return this.write(chunk.slice(start));
  }
}

internal.StringDecoder = StringDecoder;
module.exports = { StringDecoder };
