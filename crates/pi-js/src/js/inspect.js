// util.format and the value formatter behind console output, following Node's layout.
const customInspect = Symbol.for("nodejs.util.inspect.custom");
const defaultOptions = Object.seal({
  showHidden: false,
  depth: 2,
  colors: false,
  customInspect: true,
  showProxy: false,
  maxArrayLength: 100,
  maxStringLength: 10000,
  breakLength: 80,
  compact: 3,
  sorted: false,
  getters: false,
  numericSeparator: false,
});
const colors = {
  __proto__: null, reset: [0, 0], bold: [1, 22], dim: [2, 22], italic: [3, 23], underline: [4, 24], blink: [5, 25],
  inverse: [7, 27], hidden: [8, 28], strikethrough: [9, 29], doubleunderline: [21, 24],
};
// Node's table order: foreground, background, framed and overlined, then the bright variants.
const HUES = ["Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White"];
HUES.forEach((hue, i) => { colors[hue.toLowerCase()] = [30 + i, 39]; });
HUES.forEach((hue, i) => { colors[`bg${hue}`] = [40 + i, 49]; });
Object.assign(colors, { framed: [51, 54], overlined: [53, 55], gray: [90, 39] });
HUES.slice(1).forEach((hue, i) => { colors[`${hue.toLowerCase()}Bright`] = [91 + i, 39]; });
colors.bgGray = [100, 49];
HUES.slice(1).forEach((hue, i) => { colors[`bg${hue}Bright`] = [101 + i, 49]; });
const COLOR_ALIASES = {
  grey: "gray", blackBright: "gray", bgGrey: "bgGray", bgBlackBright: "bgGray", faint: "dim", crossedout: "strikethrough",
  strikeThrough: "strikethrough", crossedOut: "strikethrough", conceal: "hidden", swapColors: "inverse", swapcolors: "inverse",
  doubleUnderline: "doubleunderline",
};
for (const [alias, target] of Object.entries(COLOR_ALIASES)) {
  Object.defineProperty(colors, alias, {
    get() {
      return this[target];
    },
    set(value) {
      this[target] = value;
    },
    configurable: true,
  });
}
const styles = {
  special: "cyan", number: "yellow", bigint: "yellow", boolean: "yellow", undefined: "grey", null: "bold",
  string: "green", symbol: "green", date: "magenta", regexp: "red", module: "underline",
};

function stylize(ctx, text, type) {
  if (!ctx.colors) return text;
  const color = colors[styles[type]];
  return color ? `\u001b[${color[0]}m${text}\u001b[${color[1]}m` : text;
}

const IDENTIFIER = /^[A-Za-z_$][\w$]*$/;
const INDEX = /^(0|[1-9]\d*)$/;
const ESCAPES = { "\n": "\\n", "\t": "\\t", "\r": "\\r", "\b": "\\b", "\f": "\\f", "\\": "\\\\" };

function pickQuote(text) {
  if (!text.includes("'")) return "'";
  if (!text.includes('"')) return '"';
  if (!text.includes("`") && !text.includes("${")) return "`";
  return "'";
}

function quote(text) {
  const quoteChar = pickQuote(text);
  let out = "";
  for (const char of text) {
    if (char === quoteChar) out += "\\" + char;
    else if (ESCAPES[char]) out += ESCAPES[char];
    // Node's meta table: other C0 controls, DEL and C1 controls as uppercase \xHH.
    else if (char < " " || (char >= "\x7f" && char <= "\x9f")) out += "\\x" + char.charCodeAt(0).toString(16).toUpperCase().padStart(2, "0");
    else out += char;
  }
  return quoteChar + out + quoteChar;
}

function plural(count, word) {
  return `${count} ${word}${count > 1 ? "s" : ""}`;
}

function formatNumeric(value, separator) {
  const text = String(value);
  const suffix = typeof value === "bigint" ? "n" : "";
  if (!separator) return Object.is(value, -0) ? "-0" : text + suffix;
  const integer = suffix !== "" || Number.isInteger(value);
  if (!suffix && (!Number.isFinite(value) || (integer && text.includes("e")))) return text;
  const point = integer ? text.length : text.indexOf(".");
  const whole = text.slice(0, point);
  const sign = whole.startsWith("-") ? 1 : 0;
  const first = sign + ((whole.length - sign) % 3 || 3);
  let grouped = whole.slice(0, first);
  for (let i = first; i < whole.length; i += 3) grouped += "_" + whole.slice(i, i + 3);
  if (integer) return grouped + suffix;
  return `${grouped}.${text.slice(point + 1).replace(/.{3}(?=.)/g, "$&_")}`;
}

function formatPrimitive(ctx, value) {
  switch (typeof value) {
    case "string": {
      if (value.length <= ctx.maxStringLength) return stylize(ctx, quote(value), "string");
      const rest = value.length - ctx.maxStringLength;
      return stylize(ctx, quote(value.slice(0, ctx.maxStringLength)), "string") + `... ${plural(rest, "more character")}`;
    }
    case "number":
    case "bigint":
      return stylize(ctx, formatNumeric(value, ctx.numericSeparator), typeof value);
    case "boolean":
      return stylize(ctx, String(value), "boolean");
    case "undefined":
      return stylize(ctx, "undefined", "undefined");
    case "symbol":
      return stylize(ctx, value.toString(), "symbol");
    default:
      return stylize(ctx, "null", "null");
  }
}

function constructorName(value) {
  let proto = value;
  while (proto) {
    const descriptor = Object.getOwnPropertyDescriptor(proto, "constructor");
    if (descriptor && typeof descriptor.value === "function" && descriptor.value.name) return descriptor.value.name;
    proto = Object.getPrototypeOf(proto);
  }
  return null;
}

function formatKey(ctx, key) {
  if (typeof key === "symbol") return `[${stylize(ctx, key.toString(), "symbol")}]`;
  return IDENTIFIER.test(key) ? key : stylize(ctx, quote(key), "string");
}

const FUNCTION_TYPES = { AsyncFunction: 1, GeneratorFunction: 1, AsyncGeneratorFunction: 1 };

function functionBase(value) {
  const source = Function.prototype.toString.call(value);
  const name = value.name;
  if (/^class\b/.test(source)) {
    const parent = Object.getPrototypeOf(value);
    const extendsPart = parent && parent.name ? ` extends ${parent.name}` : "";
    return `[class ${name || "(anonymous)"}${extendsPart}]`;
  }
  const tag = value[Symbol.toStringTag];
  const type = FUNCTION_TYPES[tag] ? tag : "Function";
  return name ? `[${type}: ${name}]` : `[${type} (anonymous)]`;
}

function formatError(value) {
  const name = value.name || "Error";
  const message = value.message === undefined ? "" : String(value.message);
  const head = message ? `${name}: ${message}` : name;
  const stack = typeof value.stack === "string" ? value.stack : "";
  if (!stack) return `[${head}]`;
  const coded = typeof value.code === "string" ? `${name} [${value.code}]${message ? `: ${message}` : ""}` : null;
  if (stack.startsWith(head) || (coded && stack.startsWith(coded))) return stack.trimEnd();
  // A user error with a code property does not have Node's coded heading.
  const title = coded && internal.nodeErrors?.has(value) ? coded : head;
  return `${title}\n${stack.trimEnd()}`;
}

function fitsOnOneLine(ctx, output, start, base) {
  let total = output.length + start;
  for (const entry of output) total += entry.length;
  return total <= ctx.breakLength && !base.includes("\n");
}

function reduceToSingleString(ctx, output, base, braces, level) {
  const head = base ? `${base} ` : "";
  if (output.length === 0) return `${head}${braces[0]}${braces[1]}`;
  if (ctx.compact === true) return `${head}${braces[0]} ${output.join(", ")} ${braces[1]}`;
  const start = output.length + ctx.indentationLvl + braces[0].length + base.length + 10;
  if (ctx.compact >= 1 && level <= ctx.compact && fitsOnOneLine(ctx, output, start, base)) {
    const joined = output.join(", ");
    if (!joined.includes("\n")) return `${head}${braces[0]} ${joined} ${braces[1]}`;
  }
  const indentation = `\n${" ".repeat(ctx.indentationLvl)}`;
  return `${head}${braces[0]}${indentation}  ${output.join(`,${indentation}  `)}${indentation}${braces[1]}`;
}

function nested(ctx, format) {
  ctx.indentationLvl += 2;
  try {
    return format();
  } finally {
    ctx.indentationLvl -= 2;
  }
}

function formatDescriptor(ctx, value, descriptor, recurseTimes) {
  if ("value" in descriptor) return nested(ctx, () => formatValue(ctx, descriptor.value, recurseTimes));
  const special = (text) => stylize(ctx, text, "special");
  if (!descriptor.get) return descriptor.set ? special("[Setter]") : formatPrimitive(ctx, undefined);
  const label = descriptor.set ? "Getter/Setter" : "Getter";
  if (ctx.getters !== true && ctx.getters !== (descriptor.set ? "set" : "get")) return special(`[${label}]`);
  let result;
  try {
    const item = Reflect.apply(descriptor.get, value, []);
    result = nested(ctx, () => formatValue(ctx, item, recurseTimes));
    if (item !== null && typeof item === "object") return `${special(`[${label}]`)} ${result}`;
  } catch (error) {
    result = `<Inspection threw (${error.message})>`;
  }
  return `${special(`[${label}:`)} ${result}${special("]")}`;
}

function formatProperty(ctx, value, key, recurseTimes) {
  const descriptor = Object.getOwnPropertyDescriptor(value, key) || { value: value[key], enumerable: true };
  const name = descriptor.enumerable === false ? `[${formatKey(ctx, key)}]` : formatKey(ctx, key);
  return `${name}: ${formatDescriptor(ctx, value, descriptor, recurseTimes)}`;
}

function ownKeys(ctx, value) {
  const names = ctx.showHidden ? Object.getOwnPropertyNames(value) : Object.keys(value);
  const symbols = Object.getOwnPropertySymbols(value).filter((symbol) =>
    ctx.showHidden || Object.prototype.propertyIsEnumerable.call(value, symbol));
  return names.concat(symbols);
}

function formatValue(ctx, value, recurseTimes) {
  if (value === null || (typeof value !== "object" && typeof value !== "function")) return formatPrimitive(ctx, value);
  if (ctx.customInspect) {
    const custom = value[customInspect];
    if (typeof custom === "function" && custom !== inspect) {
      const depth = ctx.depth === null ? null : ctx.depth - recurseTimes;
      const options = { stylize: (text, type) => stylize(ctx, text, type) };
      for (const key of Object.keys(defaultOptions)) options[key] = ctx[key];
      const result = custom.call(value, depth, { ...options, ...ctx.userOptions }, inspect);
      if (result !== value) return typeof result === "string" ? result : formatValue(ctx, result, recurseTimes);
    }
  }
  if (ctx.seen.includes(value)) {
    let index = ctx.circular.get(value);
    if (index === undefined) {
      index = ctx.circular.size + 1;
      ctx.circular.set(value, index);
    }
    return stylize(ctx, `[Circular *${index}]`, "special");
  }
  return formatRaw(ctx, value, recurseTimes);
}

function isBoxed(value) {
  return value instanceof Number || value instanceof String || value instanceof Boolean ||
    value instanceof BigInt || value instanceof Symbol;
}

// Describe how one object prints: its base text, braces, entries, and keys to show.
function describe(ctx, value, name, prefix, keys) {
  const withoutIndexes = () => keys.filter((key) => !(typeof key === "string" && INDEX.test(key)));
  if (Array.isArray(value)) {
    const shown = withoutIndexes().filter((key) => ctx.showHidden || key !== "length");
    return { braces: [`${name === "Array" ? "" : prefix}[`, "]"], keys: shown, entries: (level) => formatList(ctx, value, level) };
  }
  if (typeof value === "function") {
    const hidden = ["length", "name", "prototype", "arguments", "caller"];
    return { base: functionBase(value), keys: keys.filter((key) => !hidden.includes(key)), alone: true, type: "special" };
  }
  if (value instanceof Map || value instanceof Set) {
    const map = value instanceof Map;
    const size = value.size;
    const entries = (level) => nested(ctx, () => {
      const output = [];
      const limit = Math.min(Math.max(0, ctx.maxArrayLength), size);
      for (const item of value) {
        if (output.length >= limit) break;
        output.push(map ? `${formatValue(ctx, item[0], level)} => ${formatValue(ctx, item[1], level)}` : formatValue(ctx, item, level));
      }
      if (size > limit) output.push(`... ${plural(size - limit, "more item")}`);
      return output;
    });
    return { braces: [`${name || (map ? "Map" : "Set")}(${size}) {`, "}"], keys, entries };
  }
  if (ArrayBuffer.isView(value) && !(value instanceof DataView)) {
    return { braces: [`${name}(${value.length}) [`, "]"], keys: withoutIndexes(), entries: (level) => formatList(ctx, value, level) };
  }
  if (value instanceof Date) {
    const text = Number.isNaN(value.getTime()) ? "Invalid Date" : value.toISOString();
    return { base: stylize(ctx, text, "date"), keys, alone: true };
  }
  if (value instanceof RegExp) {
    const text = RegExp.prototype.toString.call(value);
    return { base: stylize(ctx, text, "regexp"), keys: keys.filter((key) => key !== "lastIndex"), alone: true };
  }
  if (value instanceof Error || Object.prototype.toString.call(value) === "[object Error]") {
    // As Node, a 'name' the first line of the stack shows is left out; V8 writes that line from
    // the name when the stack is first read.
    const base = formatError(value);
    const shown = (key) => key === "name" && typeof value.name === "string" && base.includes(value.name);
    return { base, keys: keys.filter((key) => key !== "stack" && key !== "message" && !shown(key)), alone: true };
  }
  if (value instanceof Promise) {
    const state = native.util.promiseState(value);
    const entries = (level) => {
      if (state.state === "pending") return ["<pending>"];
      const shown = formatValue(ctx, state.value, level);
      return [state.state === "rejected" ? `<rejected> ${shown}` : shown];
    };
    return { braces: ["Promise {", "}"], keys, entries };
  }
  if (isBoxed(value)) {
    const primitive = value.valueOf();
    const base = `[${name}: ${formatPrimitive(Object.assign({}, ctx, { colors: false }), primitive)}]`;
    const shown = value instanceof String ? withoutIndexes().filter((key) => key !== "length") : keys;
    return { base: stylize(ctx, base, typeof primitive), keys: shown, alone: true };
  }
  return { braces: [`${prefix}{`, "}"], keys };
}

function formatRaw(ctx, value, recurseTimes) {
  const name = constructorName(value);
  if (value instanceof ArrayBuffer) {
    const bytes = Array.from(new Uint8Array(value).slice(0, 50), (byte) => byte.toString(16).padStart(2, "0"));
    return `ArrayBuffer { [Uint8Contents]: <${bytes.join(" ")}${value.byteLength > 50 ? " ..." : ""}>, byteLength: ${value.byteLength} }`;
  }
  if (value instanceof WeakMap || value instanceof WeakSet) return `${name} { <items unknown> }`;
  // Like Node, list the tag only when it is not an own enumerable property (shown as a key).
  let tag = value[Symbol.toStringTag];
  const own = ctx.showHidden ? Object.prototype.hasOwnProperty : Object.prototype.propertyIsEnumerable;
  if (typeof tag !== "string" || own.call(value, Symbol.toStringTag)) tag = "";
  let prefix = name === null ? "[Object: null prototype] " : name !== "Object" || tag !== "" ? `${name} ` : "";
  if (tag !== "" && tag !== name) prefix = `${prefix}[${tag}] `;
  const shape = describe(ctx, value, name, prefix, ownKeys(ctx, value));
  if (shape.alone && shape.keys.length === 0) return shape.base;
  if (!shape.entries && shape.keys.length === 0 && !shape.base) return `${shape.braces[0]}}`;
  if (ctx.depth !== null && recurseTimes > ctx.depth) return stylize(ctx, `[${name || tag || "Object"}]`, "special");
  ctx.seen.push(value);
  const output = shape.entries ? shape.entries(recurseTimes + 1) : [];
  const sortExtras = ctx.sorted && (Array.isArray(value) || ArrayBuffer.isView(value));
  const properties = sortExtras ? [] : output;
  for (const key of shape.keys) properties.push(formatProperty(ctx, value, key, recurseTimes + 1));
  ctx.seen.pop();
  if (ctx.sorted) properties.sort(ctx.sorted === true ? undefined : ctx.sorted);
  if (sortExtras) for (const property of properties) output.push(property);
  let result = reduceToSingleString(ctx, output, shape.base || "", shape.braces || ["{", "}"], recurseTimes);
  const index = ctx.circular.get(value);
  if (index !== undefined) result = `${stylize(ctx, `<ref *${index}>`, "special")} ${result}`;
  return result;
}

function formatList(ctx, value, recurseTimes) {
  const output = [];
  const limit = Math.min(Math.max(0, ctx.maxArrayLength), value.length);
  let index = 0;
  let keys;
  let cursor = 0;
  while (output.length < limit && index < value.length) {
    const descriptor = Object.getOwnPropertyDescriptor(value, index);
    if (descriptor) {
      output.push(formatDescriptor(ctx, value, descriptor, recurseTimes));
      index++;
    } else {
      // A run of holes uses one display slot, even in a very large sparse array.
      keys ??= Object.keys(value);
      while (cursor < keys.length && Number(keys[cursor]) <= index) cursor++;
      const next = INDEX.test(keys[cursor]) ? Math.min(Number(keys[cursor]), value.length) : value.length;
      output.push(stylize(ctx, `<${plural(next - index, "empty item")}>`, "undefined"));
      index = next;
    }
  }
  if (value.length > index) output.push(`... ${plural(value.length - index, "more item")}`);
  return output;
}

function inspect(value, options) {
  const ctx = { ...defaultOptions, seen: [], circular: new Map(), indentationLvl: 0 };
  if (arguments.length > 2 && arguments[2] !== undefined) ctx.depth = arguments[2];
  if (arguments.length > 3 && arguments[3] !== undefined) ctx.colors = arguments[3];
  if (typeof options === "boolean") ctx.showHidden = options;
  else if (options) {
    for (const key of Object.keys(options)) {
      if (Object.hasOwn(defaultOptions, key)) ctx[key] = options[key];
      else ctx.userOptions = options;
    }
  }
  if (ctx.maxArrayLength === null) ctx.maxArrayLength = Infinity;
  if (ctx.maxStringLength === null) ctx.maxStringLength = Infinity;
  return formatValue(ctx, value, 0);
}
inspect.custom = customInspect;
inspect.colors = colors;
inspect.styles = styles;
Object.defineProperty(inspect, "defaultOptions", {
  get: () => defaultOptions,
  set(options) {
    require("internal/errors").validate.object(options, "options");
    Object.assign(defaultOptions, options);
  },
});

function formatArgument(code, arg, options) {
  const numeric = (value) => formatNumeric(value, options?.numericSeparator ?? defaultOptions.numericSeparator);
  switch (code) {
    case "s":
      if (typeof arg === "number" || typeof arg === "bigint") return numeric(arg);
      if (typeof arg === "symbol") return arg.toString();
      if (arg !== null && typeof arg === "object") return inspect(arg, Object.assign({}, options, { depth: 0 }));
      return String(arg);
    case "d":
      return typeof arg === "symbol" ? "NaN" : numeric(typeof arg === "bigint" ? arg : Number(arg));
    case "i":
      return typeof arg === "symbol" ? "NaN" : numeric(typeof arg === "bigint" ? arg : parseInt(arg));
    case "f":
      return typeof arg === "symbol" ? "NaN" : numeric(parseFloat(arg));
    case "j":
      try {
        return JSON.stringify(arg);
      } catch {
        return "[Circular]";
      }
    case "o":
      return inspect(arg, Object.assign({}, options, { showHidden: true, depth: 4 }));
    case "O":
      return inspect(arg, options);
    default:
      return "";
  }
}

function formatWithOptions(options, ...args) {
  const first = args[0];
  let start = 0;
  let out = "";
  if (typeof first === "string") {
    if (args.length === 1) return first;
    let index = 1;
    let last = 0;
    for (let i = 0; i < first.length - 1; i++) {
      if (first.charCodeAt(i) !== 37) continue;
      const code = first[i + 1];
      if (code === "%") {
        out += first.slice(last, i) + "%";
        last = i + 2;
        i++;
      } else if (index < args.length && "sdifjoOc".includes(code)) {
        out += first.slice(last, i) + formatArgument(code, args[index], options);
        last = i + 2;
        i++;
        index++;
      }
    }
    out += first.slice(last);
    start = index;
  }
  for (let i = start; i < args.length; i++) {
    const arg = args[i];
    if (i > 0) out += " ";
    out += typeof arg === "string" ? arg : inspect(arg, options);
  }
  return out;
}

function format(...args) {
  return formatWithOptions(undefined, ...args);
}

module.exports = { inspect, format, formatWithOptions, stylize };
