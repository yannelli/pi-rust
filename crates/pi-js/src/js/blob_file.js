// File-backed Blob parts for fs.openAsBlob. As in Node, the file is read when the Blob is read,
// 64 KiB at a time, and the read fails with NotReadableError when the file's size or the
// nanoseconds of its modification time changed since openAsBlob (Node's FdEntry::CheckModified).
const { Blob, Buffer } = require("buffer");

const CHUNK = 65536;

class FilePart {
  constructor(path, start, end, size, mtimeNsec) {
    this.path = path;
    this.start = start;
    this.end = end;
    this.size = size;
    this.mtimeNsec = mtimeNsec;
  }
  get length() {
    return this.end - this.start;
  }
}

const notReadable = () => new (require("internal/web").DOMException)("The blob could not be read", "NotReadableError");
const nsec = (stat) => stat.mtimeNs % 1000000000n;

/** The parts of `parts` (Uint8Array or FilePart) between byte `start` and `end`. */
function sliceParts(parts, start, end) {
  const result = [];
  let offset = 0;
  for (const part of parts) {
    const length = part.length;
    const from = Math.max(start - offset, 0);
    const to = Math.min(end - offset, length);
    offset += length;
    if (to <= from) continue;
    if (part instanceof FilePart) {
      result.push(new FilePart(part.path, part.start + from, part.start + to, part.size, part.mtimeNsec));
    } else {
      result.push(part.subarray(from, to));
    }
  }
  return result;
}

// One file part, chunk by chunk, checking before each read that the file is unchanged.
async function* readFile(part) {
  let handle;
  try {
    handle = await require("fs/promises").open(part.path, "r");
  } catch {
    throw notReadable();
  }
  try {
    let position = part.start;
    while (position < part.end) {
      let stat;
      try {
        stat = await handle.stat({ bigint: true });
      } catch {
        throw notReadable();
      }
      if (Number(stat.size) !== part.size || nsec(stat) !== part.mtimeNsec) throw notReadable();
      const chunk = new Uint8Array(Math.min(CHUNK, part.end - position));
      let read;
      try {
        ({ bytesRead: read } = await handle.read(chunk, 0, chunk.length, position));
      } catch {
        throw notReadable();
      }
      if (read === 0) return;
      position += read;
      yield read === chunk.length ? chunk : chunk.subarray(0, read);
    }
  } finally {
    await handle.close();
  }
}

async function* chunks(parts) {
  for (const part of parts) {
    if (part instanceof FilePart) yield* readFile(part);
    else if (part.length > 0) yield part;
  }
}

async function readAll(parts) {
  const list = [];
  let total = 0;
  for await (const chunk of chunks(parts)) {
    list.push(chunk);
    total += chunk.length;
  }
  const bytes = new Uint8Array(total);
  let offset = 0;
  for (const chunk of list) {
    bytes.set(chunk, offset);
    offset += chunk.length;
  }
  return bytes;
}

// A pull stream with no buffer ahead, so nothing is read until the consumer asks (as in Node).
function stream(parts) {
  let iterator = null;
  return new ReadableStream(
    {
      async pull(controller) {
        iterator ??= chunks(parts);
        const { done, value } = await iterator.next();
        if (done) controller.close();
        else controller.enqueue(new Uint8Array(value));
      },
      cancel() {
        if (iterator) return iterator.return();
      },
    },
    { highWaterMark: 0 },
  );
}

/** Join memory parts and BlobFiles' parts, merging neighboring memory parts. */
function compose(list) {
  const result = [];
  let pending = [];
  const flush = () => {
    if (pending.length === 1) result.push(pending[0].slice());
    else if (pending.length > 1) result.push(new Uint8Array(Buffer.concat(pending)));
    pending = [];
  };
  for (const part of list.flatMap((chunk) => (chunk instanceof BlobFile ? chunk.parts : [chunk]))) {
    if (part instanceof FilePart) {
      flush();
      result.push(part);
    } else if (part.length > 0) {
      pending.push(part);
    }
  }
  flush();
  return result;
}

// What a Blob holds in place of its bytes (see node:buffer): the parts, their total length, and
// the type when Node keeps it as given (openAsBlob) or checked (slice), not lowercased.
class BlobFile {
  constructor(parts, type) {
    this.parts = parts;
    this.length = parts.reduce((total, part) => total + part.length, 0);
    this.type = type;
  }
  // Blob.prototype.slice, as Node's: a type with a character outside U+0020-U+007E becomes "".
  blobSlice(start, end, type) {
    const size = this.length;
    const clamp = (value, fallback) => {
      const number = value === undefined ? fallback : Math.trunc(Number(value)) || 0;
      return number < 0 ? Math.max(size + number, 0) : Math.min(number, size);
    };
    const from = clamp(start, 0);
    const to = Math.max(clamp(end, size), from);
    const kind = type === undefined ? "" : /[^\u0020-\u007E]/.test(`${type}`) ? "" : `${type}`.toLowerCase();
    return blobOf(new BlobFile(sliceParts(this.parts, from, to), kind));
  }
  bytes() {
    return readAll(this.parts);
  }
  arrayBuffer() {
    return readAll(this.parts).then((bytes) => bytes.buffer);
  }
  text() {
    return readAll(this.parts).then((bytes) => new Blob([bytes]).text());
  }
  stream() {
    return stream(this.parts);
  }
}

// The Blob constructor asks this hook for its bytes: the BlobFile being made into a Blob, or a
// BlobFile joining the parts when one of them is file-backed, else undefined.
let making;
internal.blobFile = (chunks) => {
  if (making) {
    const file = making;
    making = undefined;
    return file;
  }
  return chunks.some((chunk) => chunk instanceof BlobFile) ? new BlobFile(compose(chunks), undefined) : undefined;
};
function blobOf(file) {
  making = file;
  return new Blob();
}

// As in Node, the Blob that openAsBlob makes cannot be cloned, but its slices can.
const uncloneable = new WeakSet();

function serialize(blob) {
  if (uncloneable.has(blob)) {
    throw require("internal/errors").codeError(TypeError, "ERR_INVALID_STATE", "Invalid state: File-backed Blobs are not cloneable");
  }
  return [blob.type, internal.blobParts(blob)];
}

function deserialize([type, parts]) {
  if (parts.every(ArrayBuffer.isView)) return new Blob(parts, { type });
  return blobOf(new BlobFile(parts.map((part) => ArrayBuffer.isView(part) ? part :
    new FilePart(part.path, part.start, part.end, part.size, part.mtimeNsec)), type));
}

function open(path, statSync, type) {
  let stat;
  try {
    stat = statSync(path, { bigint: true });
  } catch {
    throw require("internal/errors").codeError(TypeError, "ERR_INVALID_ARG_VALUE", "Unable to open file as blob");
  }
  const size = Number(stat.size);
  const blob = blobOf(new BlobFile([new FilePart(path, 0, size, size, nsec(stat))], type));
  uncloneable.add(blob);
  return blob;
}

module.exports = { open, serialize, deserialize };
