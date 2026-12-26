// Reads resource bundles from the ICU data built into a Node binary (full ICU).
import { readFileSync } from "node:fs";

/** The ICU common data package inside `binary`: a map from item name to its bytes. */
export function readIcuPackage(binary) {
  const data = readFileSync(binary);
  for (let at = data.indexOf("CmnD"); at >= 0; at = data.indexOf("CmnD", at + 1)) {
    const start = at - 12;
    if (start < 0 || data[start + 2] !== 0xda || data[start + 3] !== 0x27) continue;
    const headerSize = data.readUInt16LE(start);
    const toc = start + headerSize;
    const count = data.readUInt32LE(toc);
    const entries = [];
    for (let i = 0; i < count; i++) {
      const nameOffset = data.readUInt32LE(toc + 4 + 8 * i);
      const dataOffset = data.readUInt32LE(toc + 8 + 8 * i);
      const nameEnd = data.indexOf(0, toc + nameOffset);
      entries.push([data.toString("latin1", toc + nameOffset, nameEnd), toc + dataOffset]);
    }
    const items = new Map();
    for (let i = 0; i < entries.length; i++) {
      const [name, offset] = entries[i];
      const end = i + 1 < entries.length ? entries[i + 1][1] : data.length;
      items.set(name.replace(/^[^/]*\//, ""), data.subarray(offset, end));
    }
    return items;
  }
  throw new Error(`no ICU data found in ${binary}`);
}

// Resource types from ICU's uresdata.h.
const STRING = 0, TABLE = 2, ALIAS = 3, TABLE32 = 4, TABLE16 = 5, STRING_V2 = 6, INT = 7, ARRAY = 8, ARRAY16 = 9;

class Bundle {
  constructor(bytes, pool) {
    const headerSize = bytes.readUInt16LE(0);
    this.root = bytes.subarray(headerSize);
    const word = (i) => this.root.readUInt32LE(i * 4);
    this.rootRes = word(0);
    const indexLength = word(1) & 0xff;
    const indexes = Array.from({ length: indexLength }, (_, i) => word(1 + i));
    this.indexes = indexes;
    const attributes = indexes.length > 5 ? indexes[5] : 0;
    this.usesPool = (attributes & 4) !== 0;
    this.keysTop = indexes[1];
    // Bundles built against the pool keep every key in the pool, offset from its first key.
    if (this.usesPool && indexes[1] > 1 + indexLength) throw new Error("a pool bundle user with local keys");
    this.units16 = indexes.length > 6 ? this.root.subarray(indexes[1] * 4, indexes[6] * 4) : Buffer.alloc(0);
    this.poolStringIndexLimit = (indexes[0] >>> 8) | ((attributes & 0xf000) << 12);
    this.poolStringIndex16Limit = attributes >>> 16;
    this.pool = pool;
    if ((attributes & 2) !== 0) this.poolKeys = this.root.subarray(4 + indexLength * 4);
  }
  key(offset) {
    const [bytes, at] = this.usesPool ? [this.pool.poolKeys, offset] : [this.root, offset];
    return bytes.toString("latin1", at, bytes.indexOf(0, at));
  }
  unit16(index) {
    return this.units16.readUInt16LE(index * 2);
  }
  string16(units, index) {
    const unit = (i) => units.readUInt16LE((index + i) * 2);
    const first = unit(0);
    let length;
    let at = index;
    if (first < 0xdc00 || first > 0xdfff) {
      length = 0;
      while (unit(length) !== 0) length++;
    } else if (first < 0xdfef) {
      length = first & 0x3ff;
      at += 1;
    } else if (first < 0xdfff) {
      length = ((first - 0xdfef) << 16) | unit(1);
      at += 2;
    } else {
      length = (unit(1) << 16) | unit(2);
      at += 3;
    }
    return units.toString("utf16le", at * 2, (at + length) * 2);
  }
  from16(res16) {
    const index = res16 < this.poolStringIndex16Limit ? res16 : res16 - this.poolStringIndex16Limit + this.poolStringIndexLimit;
    return (STRING_V2 << 28) | index;
  }
  value(res) {
    const type = res >>> 28;
    const offset = res & 0x0fffffff;
    const word = (i) => this.root.readUInt32LE(i * 4);
    switch (type) {
      case STRING:
      case ALIAS: {
        if (offset === 0) return "";
        const length = word(offset);
        const text = this.root.toString("utf16le", (offset + 1) * 4, (offset + 1) * 4 + length * 2);
        return type === ALIAS ? { alias: text } : text;
      }
      case STRING_V2:
        return offset < this.poolStringIndexLimit ? this.pool.string16(this.pool.units16, offset)
          : this.string16(this.units16, offset - this.poolStringIndexLimit);
      case INT:
        return (offset << 4) >> 4;
      case TABLE:
      case TABLE32:
      case TABLE16: {
        const table = {};
        if (type === TABLE16) {
          const count = this.unit16(offset);
          for (let i = 0; i < count; i++) {
            table[this.key(this.unit16(offset + 1 + i))] = this.value(this.from16(this.unit16(offset + 1 + count + i)));
          }
        } else if (type === TABLE) {
          if (offset === 0) return table;
          const base = offset * 4;
          const count = this.root.readUInt16LE(base);
          const items = base + 2 + count * 2 + ((~count & 1) * 2);
          for (let i = 0; i < count; i++) {
            table[this.key(this.root.readUInt16LE(base + 2 + i * 2))] = this.value(this.root.readUInt32LE(items + i * 4));
          }
        } else {
          const count = word(offset);
          for (let i = 0; i < count; i++) table[this.key(word(offset + 1 + i))] = this.value(word(offset + 1 + count + i));
        }
        return table;
      }
      case ARRAY: {
        if (offset === 0) return [];
        const count = word(offset);
        return Array.from({ length: count }, (_, i) => this.value(word(offset + 1 + i)));
      }
      case ARRAY16: {
        const count = this.unit16(offset);
        return Array.from({ length: count }, (_, i) => this.value(this.from16(this.unit16(offset + 1 + i))));
      }
      default:
        return { type, offset };
    }
  }
}

/** Parse the bundle `name` (such as "metadata") from a package read by `readIcuPackage`. */
export function readBundle(items, name) {
  const pool = new Bundle(items.get("pool.res"));
  const bytes = items.get(`${name}.res`);
  if (!bytes) throw new Error(`no ${name}.res in the ICU data`);
  const bundle = new Bundle(bytes, pool);
  return bundle.value(bundle.rootRes);
}
