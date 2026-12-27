// internal/intl_list: Intl.ListFormat as Node 22 implements it (V8 over ICU 78's ListFormatter),
// with the list patterns of every locale V8 offers, generated from Node into intl_list_data.js.
let data;
const { canonicalizeLocaleList, matchLocale, supportedLocalesOf, getOption, pairs } = require("internal/intl_locale");
// The default-locale code and ICU's bundle tables load only for a locale V8 does not match.
const defaults = () => require("internal/intl_default_locale");

// An option getter can replace global functions before the first pattern is decoded.
const parseIndex = Number.parseInt;
const NAME = "Intl.ListFormat";
const TYPES = ["conjunction", "disjunction", "unit"];
const STYLES = ["long", "short", "narrow"];

function localeRecords(text) {
  const entries = new Map();
  text.split(" ").forEach((entry) => {
    const at = entry.indexOf(":");
    if (at < 0) entries.set(entry, null);
    else entries.set(entry.slice(0, at), parseIndex(entry.slice(at + 1), 36));
  });
  return entries;
}

function load() {
  return data ??= require("internal/intl_list_data");
}

let available;
function locales() {
  return available ??= localeRecords(load().locales);
}

let fallbackTables;
function loadFallback() {
  if (fallbackTables !== undefined) return fallbackTables;
  const { bundles, parents, scripts } = load();
  fallbackTables = { bundles: localeRecords(bundles), parents: pairs(parents), scripts: pairs(scripts) };
  return fallbackTables;
}

/** A tag without a record inherits from its nearest available prefix. */
function localeRecord(tag) {
  const entries = locales();
  for (;;) {
    const record = entries.get(tag);
    if (record != null) return record;
    let position = tag.lastIndexOf("-");
    if (position < 0) return load().root;
    if (position >= 2 && tag[position - 2] === "-") position -= 2;
    tag = tag.slice(0, position);
  }
}

const chop = (id) => (id.includes("_") ? id.slice(0, id.lastIndexOf("_")) : null);

/** The data of an existing ICU bundle: its own, else that of its nearest existing truncation. */
function bundleRecord(id) {
  const { bundles } = loadFallback();
  for (let candidate = id; candidate !== null; candidate = chop(candidate)) {
    const record = bundles.get(candidate);
    if (record != null) return record;
  }
  return load().root;
}

// uresbund.cpp's getParentLocaleID: where ICU looks next for a locale without a bundle.
function parentLocaleId(name, original) {
  const { parents, scripts } = loadFallback();
  const { subtags } = defaults();
  const { language, script, region, variant } = subtags(name);
  if (name.endsWith("_") || variant !== "") return chop(name);
  if (parents.has(name)) return parents.get(name);
  const defaultScript = (withRegion) => (withRegion && scripts.get(`${language}_${region}`)) || scripts.get(language) || "Latn";
  if (script && region) return `${language}_${defaultScript(true) === script ? region : script}`;
  if (region) return `${language}_${subtags(original).script || defaultScript(true)}`;
  if (script && defaultScript(false) === script && language !== "") return language;
  return null;
}

/** ures_open's findFirstExisting: the data of the first ID with a bundle on `id`'s fallback path, and the last ID it tried. */
function firstExisting(id) {
  let name = id === "" ? "root" : id;
  for (;;) {
    if (name === "root") return { record: load().root, name };
    if (loadFallback().bundles.has(name)) return { record: bundleRecord(name), name };
    const parent = parentLocaleId(name, id);
    if (parent === null) return { record: null, name };
    name = parent === "" ? "und" : parent;
  }
}

/** The list data ures_open loads for an ICU locale ID: without a bundle on its path, ICU's default locale's, unless that path led there. */
function icuRecord(id, defaultId) {
  const found = firstExisting(id);
  if (found.record !== null) return found.record;
  const fallback = defaultId.startsWith(found.name) ? found : firstExisting(defaultId);
  return fallback.record ?? load().root;
}

// ICU's contextual patterns: Spanish "y" and "o" before i/hi and o/ho/8/11, Hebrew vav before
// a non-Hebrew letter.
const SPANISH_E = (text) => /^(?:[iI]|[hH][iI](?![aAeE]))/.test(text);
const SPANISH_U = (text) => /^(?:[oO8]|[hH][oO]|11(?: |$))/.test(text);
const NOT_HEBREW = (text) => text !== "" && !/^[\u0591-\u05C7\u05D0-\u05EA\u05EF-\u05F4\uFB1D-\uFB36\uFB38-\uFB3C\uFB3E\uFB40\uFB41\uFB43\uFB44\uFB46-\uFB4F]/.test(text);

function contextual(language, two, end) {
  const handler = (plain, alternative, test) => {
    if (two !== plain && end !== plain) return null;
    return { test, two: two === plain ? alternative : two, end: end === plain ? alternative : end };
  };
  if (language === "es") return handler("{0} y {1}", "{0} e {1}", SPANISH_E) ?? handler("{0} o {1}", "{0} u {1}", SPANISH_U);
  if (language === "he" || language === "iw") return handler("{0} \u05d5{1}", "{0} \u05d5-{1}", NOT_HEBREW);
  return null;
}

/** "{0}<middle>{1}<suffix>" as [middle, suffix]. */
function splitPattern(pattern) {
  const at = pattern.indexOf("{1}");
  return [pattern.slice(3, at), pattern.slice(at + 3)];
}

// Each index occupies two base-36 digits. Only decode the selected type and style.
function indexAt(text, index) {
  return parseIndex(text.slice(index * 2, index * 2 + 2), 36);
}

function formatter(language, record, type, style) {
  const { records, sets, patterns } = load();
  const set = indexAt(records, 9 * record + 3 * TYPES.indexOf(type) + STYLES.indexOf(style));
  const pattern = (i) => patterns[indexAt(sets, 4 * set + i)];
  const two = pattern(0);
  const end = pattern(3);
  const context = contextual(language, two, end);
  return {
    two: splitPattern(two),
    start: splitPattern(pattern(1)),
    middle: splitPattern(pattern(2)),
    end: splitPattern(end),
    twoAlternative: context && splitPattern(context.two),
    endAlternative: context && splitPattern(context.end),
    test: context?.test,
  };
}

// V8's rendering of a value in "is not iterable" and "is not a function" errors.
function callSite(value) {
  if (value === undefined) return "undefined";
  if (value === null) return "object null";
  if (typeof value === "number" || typeof value === "boolean") return `${typeof value} ${value}`;
  if (typeof value === "string") return `string "${value}"`;
  return typeof value;
}

const hiddenProperty = Symbol();
function dataProperty(object, key) {
  for (let current = object; current !== null; current = Object.getPrototypeOf(current)) {
    if (native.util.isProxy(current)) return hiddenProperty;
    const descriptor = Object.getOwnPropertyDescriptor(current, key);
    if (descriptor !== undefined) return Object.hasOwn(descriptor, "value") ? descriptor.value : hiddenProperty;
  }
  return undefined;
}

const typedArrayTag = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), Symbol.toStringTag).get;

/** V8's Object::NoSideEffectsToString never invokes accessors or proxy traps. */
function describe(value) {
  while (native.util.isProxy(value)) {
    try {
      value = native.util.proxyTarget(value);
    } catch (error) {
      if (error instanceof TypeError && error.message.includes("revoked")) return "null";
      throw error;
    }
  }
  if (typeof value === "symbol") return Symbol.prototype.toString.call(value);
  if (typeof value === "function") return Function.prototype.toString.call(value);
  if (value === null || typeof value !== "object") return String(value);
  const toString = dataProperty(value, "toString");
  if (toString === Object.prototype.toString) {
    const constructor = dataProperty(value, "constructor");
    if (typeof constructor === "function") {
      let name = dataProperty(constructor, "name");
      if (name === hiddenProperty) name = /^(?:class|function)\s+([^\s({]+)/.exec(Function.prototype.toString.call(constructor))?.[1];
      if (typeof name === "string" && name !== "") return `#<${name}>`;
    }
  }
  const tag = dataProperty(value, Symbol.toStringTag);
  const builtin = tag === hiddenProperty ? (Array.isArray(value) ? "Array" : typedArrayTag.call(value) ?? "Object")
    : Object.prototype.toString.call(value).slice(8, -1);
  if (toString === Error.prototype.toString || (builtin === "Error" && tag === undefined)) {
    const text = (key) => {
      const field = dataProperty(value, key);
      return typeof field === "string" ? field : "";
    };
    const name = text("name"), message = text("message");
    return name === "" ? message : message === "" ? name : `${name}: ${message}`;
  }
  return `[object ${builtin}]`;
}

function notString(value, iterator) {
  try {
    return new TypeError(`Iterable yielded ${describe(value)} which is not a string`);
  } finally {
    try {
      const close = iterator.return;
      if (close !== undefined && close !== null) Reflect.apply(close, iterator, []);
    } catch {
      // IteratorClose keeps the original error.
    }
  }
}

/** V8's StringListFromIterable. */
function stringList(iterable) {
  if (iterable === undefined) return [];
  const method = iterable === null ? undefined : iterable[Symbol.iterator];
  if (typeof method !== "function") throw new TypeError(`${callSite(iterable)} is not iterable (cannot read property Symbol(Symbol.iterator))`);
  const iterator = Reflect.apply(method, iterable, []);
  if (iterator === null || (typeof iterator !== "object" && typeof iterator !== "function")) {
    throw new TypeError("Result of the Symbol.iterator method is not an object");
  }
  const next = iterator.next;
  const list = [];
  for (;;) {
    if (typeof next !== "function") throw new TypeError(`${callSite(next)} is not a function`);
    const result = Reflect.apply(next, iterator, []);
    if (result === null || (typeof result !== "object" && typeof result !== "function")) {
      throw new TypeError(`Iterator result ${describe(result)} is not an object`);
    }
    if (result.done) return list;
    const value = result.value;
    if (typeof value !== "string") throw notString(value, iterator);
    list.push(value);
  }
}

/** The pattern before items[index] (index > 0) of `count` items. */
function patternAt(format, items, index) {
  const count = items.length;
  const last = index === count - 1;
  if (last && format.test?.(items[index])) return count === 2 ? format.twoAlternative : format.endAlternative;
  return count === 2 ? format.two : last ? format.end : index === 1 ? format.start : format.middle;
}

function formatText(format, items) {
  if (items.length === 0) return "";
  let text = items[0];
  for (let index = 1; index < items.length; index++) {
    const pattern = patternAt(format, items, index);
    text += pattern[0] + items[index];
    if (index === items.length - 1) text += pattern[1];
  }
  return text;
}

/** ICU's ListFormatter::formatStringsToValue as parts: empty items leave no element. */
function formatParts(format, items) {
  const parts = [];
  const add = (type, value) => {
    if (value === "") return;
    const last = parts.at(-1);
    if (type === "literal" && last?.type === "literal") last.value += value;
    else parts.push({ type, value });
  };
  const count = items.length;
  for (let index = 0; index < count; index++) {
    if (index > 0) {
      const pattern = patternAt(format, items, index);
      add("literal", pattern[0]);
      add("element", items[index]);
      if (index === count - 1) add("literal", pattern[1]);
    } else {
      add("element", items[0]);
    }
  }
  return parts;
}

const slots = new WeakMap();
const NO_OPTIONS = Object.freeze(Object.create(null));
// Formatter states by locale, type, and style, shared by the instances that resolve alike.
const states = new Map();

function slotsOf(receiver, method) {
  const state = typeof receiver === "object" && receiver !== null ? slots.get(receiver) : undefined;
  if (state === undefined) throw new TypeError(`Method ${NAME}.prototype.${method} called on incompatible receiver ${describe(receiver)}`);
  return state;
}

function ListFormat() {
  if (new.target === undefined) throw new TypeError(`Constructor ${NAME} requires 'new'`);
  const requested = canonicalizeLocaleList(arguments[0]);
  let options = arguments[1];
  if (options === undefined) options = NO_OPTIONS;
  else if (options === null || (typeof options !== "object" && typeof options !== "function")) throw new TypeError("invalid_argument");
  getOption(options, "localeMatcher", ["best fit", "lookup"], NAME);
  const match = requested.length ? matchLocale(locales(), requested) : null;
  // ResolveLocale fails before the type and style options are read when ICU cannot build the default locale.
  if (match === null) defaults().defaultLocale();
  const type = getOption(options, "type", TYPES, NAME);
  const style = getOption(options, "style", STYLES, NAME);
  const key = `${match ?? ""} ${type} ${style}`;
  let state = states.get(key);
  if (state === undefined) {
    const { locale, language, record } = resolve(match);
    state = { locale, type, style, format: formatter(language, record, type, style) };
    states.set(key, state);
  }
  slots.set(this, state);
}

/** The locale, language, and list data of a match, or of the default locale for null. */
function resolve(match) {
  if (match === null) {
    const fallback = defaults().defaultLocale();
    return { locale: fallback.tag, language: defaults().subtags(fallback.id).language, record: icuRecord(fallback.id, fallback.defaultId) };
  }
  return { locale: match, language: match.split("-")[0], record: localeRecord(match) };
}

const methods = {
  resolvedOptions() {
    const { locale, type, style } = slotsOf(this, "resolvedOptions");
    return { locale, type, style };
  },
  format(list) {
    const { format } = slotsOf(this, "format");
    return formatText(format, stringList(list));
  },
  formatToParts(list) {
    const { format } = slotsOf(this, "formatToParts");
    return formatParts(format, stringList(list));
  },
  supportedLocalesOf(requested) {
    return supportedLocalesOf(NAME, locales(), requested, arguments[1]);
  },
};

const hidden = (value) => ({ value, writable: true, enumerable: false, configurable: true });
Object.defineProperty(ListFormat, "prototype", { writable: false });
Object.defineProperty(ListFormat, "supportedLocalesOf", hidden(methods.supportedLocalesOf));
["resolvedOptions", "format", "formatToParts"].forEach((name) => Object.defineProperty(ListFormat.prototype, name, hidden(methods[name])));
Object.defineProperty(ListFormat.prototype, Symbol.toStringTag, { value: NAME, writable: false, enumerable: false, configurable: true });

module.exports = { ListFormat };
