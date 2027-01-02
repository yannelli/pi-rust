// node:querystring, also used by URLSearchParams and the legacy url.parse.
const { codeError } = require("internal/errors");
const NO_ESCAPE = /[A-Za-z0-9\-_.!~*'()]/;
const FORM_SAFE = /[A-Za-z0-9*\-._]/;
const ENCODED_BYTE = /%[0-9A-Fa-f]{2}/;

const hex = (byte) => (byte < 16 ? "%0" : "%") + byte.toString(16).toUpperCase();

// Node's encodeStr: UTF-8 percent-encoding that pairs any surrogate with the next code unit.
function encodeStr(str, safe, spaceAsPlus) {
  let out = "";
  for (let i = 0; i < str.length; i++) {
    let c = str.charCodeAt(i);
    if (c < 0x80) out += safe.test(str[i]) ? str[i] : spaceAsPlus && c === 0x20 ? "+" : hex(c);
    else if (c < 0x800) out += hex(0xc0 | (c >> 6)) + hex(0x80 | (c & 0x3f));
    else if (c < 0xd800 || c >= 0xe000) out += hex(0xe0 | (c >> 12)) + hex(0x80 | ((c >> 6) & 0x3f)) + hex(0x80 | (c & 0x3f));
    else {
      if (++i >= str.length) throw codeError(URIError, "ERR_INVALID_URI", "URI malformed");
      c = 0x10000 + (((c & 0x3ff) << 10) | (str.charCodeAt(i) & 0x3ff));
      out += hex(0xf0 | (c >> 18)) + hex(0x80 | ((c >> 12) & 0x3f)) + hex(0x80 | ((c >> 6) & 0x3f)) + hex(0x80 | (c & 0x3f));
    }
  }
  return out;
}

// Node's unescapeBuffer as a byte string: code units are truncated to bytes.
function unescapeBytes(s, decodeSpaces) {
  let out = "";
  for (let i = 0; i < s.length; i++) {
    let c = s.charCodeAt(i);
    if (c === 0x2b && decodeSpaces) c = 0x20;
    else if (c === 0x25 && ENCODED_BYTE.test(s.slice(i, i + 3))) {
      c = parseInt(s.slice(i + 1, i + 3), 16);
      i += 2;
    }
    out += String.fromCharCode(c & 0xff);
  }
  return out;
}

function escape(str) {
  if (typeof str !== "string") str = typeof str === "object" ? String(str) : str + "";
  return encodeStr(str, NO_ESCAPE, false);
}

function unescape(s, decodeSpaces) {
  try {
    return decodeURIComponent(s);
  } catch {
    return module.exports.unescapeBuffer(s, decodeSpaces).toString();
  }
}

function unescapeBuffer(s, decodeSpaces) {
  return require("buffer").Buffer.from(unescapeBytes(s, decodeSpaces), "latin1");
}

function stringifyPrimitive(value) {
  if (typeof value === "string") return value;
  if ((typeof value === "number" && Number.isFinite(value)) || typeof value === "bigint" || typeof value === "boolean") return String(value);
  return "";
}

function stringify(object, sep, eq, options) {
  sep ||= "&";
  eq ||= "=";
  const encode = typeof options?.encodeURIComponent === "function" ? options.encodeURIComponent : module.exports.escape;
  if (object === null || typeof object !== "object") return "";
  const pairs = [];
  for (const key of Object.keys(object)) {
    const value = object[key];
    const name = encode(stringifyPrimitive(key)) + eq;
    if (Array.isArray(value)) {
      for (const item of value) pairs.push(name + encode(stringifyPrimitive(item)));
    } else {
      pairs.push(name + encode(stringifyPrimitive(value)));
    }
  }
  return pairs.join(sep);
}

function decodeStr(text, decode) {
  try {
    return decode(text);
  } catch {
    return module.exports.unescape(text, true);
  }
}

function parse(text, sep, eq, options) {
  const result = Object.create(null);
  if (typeof text !== "string" || text.length === 0) return result;
  sep = sep ? String(sep) : "&";
  eq = eq ? String(eq) : "=";
  let pairs = 1000;
  if (typeof options?.maxKeys === "number") pairs = options.maxKeys > 0 ? options.maxKeys : -1;
  const decode = typeof options?.decodeURIComponent === "function" ? options.decodeURIComponent : module.exports.unescape;
  const custom = decode !== unescape;
  const plus = custom ? "%20" : " ";
  const parts = text.split(sep);
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i];
    if (part === "") {
      if (i === parts.length - 1 || --pairs === 0) break;
      continue;
    }
    const index = part.indexOf(eq);
    const rawKey = index >= 0 ? part.slice(0, index) : part;
    const rawValue = index >= 0 ? part.slice(index + eq.length) : "";
    // Without a custom decoder, Node decodes only parts with a valid %XX. Its value check skips '+'
    // and also scans the rest of the key after the key's first %XX.
    const keyMatch = ENCODED_BYTE.exec(rawKey);
    const valueScan = (keyMatch ? rawKey.slice(keyMatch.index + 3) + "=" : "") + rawValue;
    let key = rawKey.replace(/\+/g, plus);
    let value = rawValue.replace(/\+/g, plus);
    if (key.length > 0 && (custom || keyMatch)) key = decodeStr(key, decode);
    if (value.length > 0 && (custom || ENCODED_BYTE.test(valueScan.replace(/\+/g, "")))) value = decodeStr(value, decode);
    const current = result[key];
    if (current === undefined) result[key] = value;
    else if (current.pop) current[current.length] = value;
    else result[key] = [current, value];
    if (--pairs === 0) break;
  }
  return result;
}

module.exports = {
  unescapeBuffer,
  unescape,
  escape,
  stringify,
  encode: stringify,
  parse,
  decode: parse,
};
// application/x-www-form-urlencoded helpers for URLSearchParams.
internal.form = {
  encode: (text) => encodeStr(String(text).toWellFormed(), FORM_SAFE, true),
  // Like Node's URLSearchParams parser: unescape only text with a valid %XX; '+' does not break one.
  decode: (text) => {
    text = String(text);
    const spaced = text.replace(/\+/g, " ");
    return ENCODED_BYTE.test(text.replace(/\+/g, "")) ? module.exports.unescape(spaced) : spaced;
  },
};
