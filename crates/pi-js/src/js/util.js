// node:util.
const { inspect, format, formatWithOptions, stylize } = require("internal/inspect");
const { isDeepStrictEqual } = require("internal/deep_equal");
const errors = require("internal/errors");

const kCustomPromisify = Symbol.for("nodejs.util.promisify.custom");
const kCustomPromisifyArgs = internal.customPromisifyArgs;
const FunctionPrototype = Function.prototype;
// Node's descriptor for the util.promisify.custom a promisified function has on itself, made once:
// without a prototype, defining it reads only its own fields, so no other code runs while it is filled.
const selfDescriptor = { __proto__: null, value: undefined, enumerable: false, writable: false, configurable: true };

function promisify(original) {
  if (typeof original !== "function") errors.validate.function(original, "original");
  if (original[kCustomPromisify]) {
    const custom = original[kCustomPromisify];
    errors.validate.function(custom, "util.promisify.custom");
    selfDescriptor.value = custom;
    try {
      return Object.defineProperty(custom, kCustomPromisify, selfDescriptor);
    } finally {
      selfDescriptor.value = undefined;
    }
  }
  // Names for the callback's values, e.g. ["bytesRead", "buffer"] for fs.read.
  const argumentNames = original[kCustomPromisifyArgs];
  function fn(...args) {
    return new Promise((resolve, reject) => {
      args.push((error, ...values) => {
        if (error) return reject(error);
        if (argumentNames !== undefined && values.length > 1) {
          const result = {};
          for (let i = 0; i < argumentNames.length; i++) result[argumentNames[i]] = values[i];
          resolve(result);
        } else {
          resolve(values[0]);
        }
      });
      if (types.isPromise(Reflect.apply(original, this, args))) {
        process.emitWarning("Calling promisify on a function that returns a Promise is likely a mistake.", "DeprecationWarning", "DEP0174");
      }
    });
  }
  const proto = Object.getPrototypeOf(original);
  if (proto !== FunctionPrototype) Object.setPrototypeOf(fn, proto);
  selfDescriptor.value = fn;
  Object.defineProperty(fn, kCustomPromisify, selfDescriptor);
  selfDescriptor.value = undefined;
  return Object.defineProperties(fn, Object.getOwnPropertyDescriptors(original));
}
promisify.custom = kCustomPromisify;

function callbackify(original) {
  errors.validate.function(original, "original");
  return function callbackified(...args) {
    const last = args.pop();
    if (typeof last !== "function") {
      throw errors.codeError(TypeError, "ERR_INVALID_ARG_TYPE", `The last argument must be of type function. Received ${errors.describe(last)}`);
    }
    const callback = last.bind(this);
    Reflect.apply(original, this, args).then(
      (value) => process.nextTick(callback, null, value),
      (reason) => {
        if (!reason) {
          const error = errors.codeError(Error, "ERR_FALSY_VALUE_REJECTION", "Promise was rejected with falsy value");
          error.reason = reason;
          reason = error;
        }
        process.nextTick(callback, reason);
      },
    );
  };
}

const warned = new Set();
function deprecate(fn, message, code) {
  if (code !== undefined) errors.validate.string(code, "code");
  let warnedOnce = false;
  function deprecated(...args) {
    if (!warnedOnce && !(code && warned.has(code))) {
      warnedOnce = true;
      if (code) warned.add(code);
      process.emitWarning(message, "DeprecationWarning", code);
    }
    return new.target ? Reflect.construct(fn, args, new.target) : Reflect.apply(fn, this, args);
  }
  // Like Node, the wrapper inherits fn's statics and shares its prototype, so instanceof still works.
  Object.setPrototypeOf(deprecated, fn);
  if (fn.prototype) deprecated.prototype = fn.prototype;
  Object.defineProperty(deprecated, "length", { ...Object.getOwnPropertyDescriptor(fn, "length") });
  return deprecated;
}

function inherits(ctor, superCtor) {
  if (ctor === undefined || ctor === null) throw errors.invalidArgType("ctor", "of type function", ctor);
  if (superCtor === undefined || superCtor === null) throw errors.invalidArgType("superCtor", "of type function", superCtor);
  if (superCtor.prototype === undefined) {
    throw errors.invalidArgType("superCtor.prototype", "of type object", superCtor.prototype);
  }
  Object.defineProperty(ctor, "super_", { value: superCtor, writable: true, configurable: true });
  Object.setPrototypeOf(ctor.prototype, superCtor.prototype);
}

const tagOf = (value) => Object.prototype.toString.call(value).slice(8, -1);
const TypedArray = Object.getPrototypeOf(Uint8Array);
const getterOf = (proto, key) => Object.getOwnPropertyDescriptor(proto, key).get;
// Node checks internal slots, so objects from other realms count while proxies and objects that
// only inherit a built-in prototype do not. A built-in that throws on anything else checks the same.
function succeeds(method, thisArg, args) {
  try {
    Reflect.apply(method, thisArg, args);
    return true;
  } catch {
    return false;
  }
}
const brand = (method, ...args) => (value) => value !== null && typeof value === "object" && succeeds(method, value, args);
const typedArrayName = getterOf(TypedArray.prototype, Symbol.toStringTag);
const regExpGlobal = getterOf(RegExp.prototype, "global");
const isArrayBuffer = brand(getterOf(ArrayBuffer.prototype, "byteLength"));
const isSharedArrayBuffer = typeof SharedArrayBuffer === "function" ? brand(getterOf(SharedArrayBuffer.prototype, "byteLength")) : () => false;
const isNumberObject = brand(Number.prototype.valueOf);
const isStringObject = brand(String.prototype.valueOf);
const isBooleanObject = brand(Boolean.prototype.valueOf);
const isBigIntObject = brand(BigInt.prototype.valueOf);
const isSymbolObject = brand(Symbol.prototype.valueOf);
const types = {
  isPromise: (value) => native.util.isPromise(value),
  isDate: brand(Date.prototype.getTime),
  // The getter returns undefined for RegExp.prototype, which is not a RegExp.
  isRegExp: (value) => succeeds(regExpGlobal, value, []) && regExpGlobal.call(value) !== undefined,
  isMap: brand(getterOf(Map.prototype, "size")),
  isSet: brand(getterOf(Set.prototype, "size")),
  isWeakMap: brand(WeakMap.prototype.has, {}),
  isWeakSet: brand(WeakSet.prototype.has, {}),
  isMapIterator: (value) => tagOf(value) === "Map Iterator",
  isSetIterator: (value) => tagOf(value) === "Set Iterator",
  isNativeError: (value) => value instanceof Error || Object.prototype.toString.call(value) === "[object Error]",
  isAsyncFunction: (value) => typeof value === "function" && value[Symbol.toStringTag] === "AsyncFunction",
  isGeneratorFunction: (value) => typeof value === "function" &&
    (value[Symbol.toStringTag] === "GeneratorFunction" || value[Symbol.toStringTag] === "AsyncGeneratorFunction"),
  isGeneratorObject: (value) => tagOf(value) === "Generator",
  // Only arguments objects have the built-in "Arguments" tag; a custom Symbol.toStringTag only imitates it.
  isArgumentsObject: (value) => tagOf(value) === "Arguments" && value[Symbol.toStringTag] === undefined,
  isArrayBuffer,
  isSharedArrayBuffer,
  isAnyArrayBuffer: (value) => isArrayBuffer(value) || isSharedArrayBuffer(value),
  isArrayBufferView: (value) => ArrayBuffer.isView(value),
  isDataView: brand(getterOf(DataView.prototype, "buffer")),
  isTypedArray: (value) => typedArrayName.call(value) !== undefined,
  isBoxedPrimitive: (value) => isNumberObject(value) || isStringObject(value) || isBooleanObject(value) ||
    isBigIntObject(value) || isSymbolObject(value),
  isNumberObject,
  isStringObject,
  isBooleanObject,
  isBigIntObject,
  isSymbolObject,
  isWeakRef: (value) => typeof WeakRef !== "undefined" && value instanceof WeakRef,
  isProxy: (value) => native.util.isProxy(value),
  isExternal: () => false,
  isModuleNamespaceObject: (value) => tagOf(value) === "Module",
};
for (const name of ["Uint8Array", "Uint8ClampedArray", "Uint16Array", "Uint32Array", "Int8Array", "Int16Array",
  "Int32Array", "Float16Array", "Float32Array", "Float64Array", "BigInt64Array", "BigUint64Array"]) {
  types[`is${name}`] = (value) => typedArrayName.call(value) === name;
}

function debuglog(section) {
  const enabled = new RegExp(`^(${String((globalThis.process && process.env.NODE_DEBUG) || "")
    .replace(/[|\\{}()[\]^$+?.]/g, "\\$&").replace(/\*/g, ".*").replace(/,/g, "$|^")})$`, "i").test(section);
  const logger = (...args) => {
    if (enabled) process.stderr.write(`${section.toUpperCase()} ${process.pid}: ${format(...args)}\n`);
  };
  logger.enabled = enabled;
  return logger;
}

function stripVTControlCharacters(text) {
  return String(text).replace(/[\u001B\u009B][[\]()#;?]*(?:(?:(?:[a-zA-Z\d]*(?:;[-a-zA-Z\d/#&.:=?%@~_]*)*)?\u0007)|(?:(?:\d{1,4}(?:;\d{0,4})*)?[\dA-PR-TZcf-ntqry=><~]))/g, "");
}

// lib/internal/util/colors.js shouldColorize with internal/tty.js getColorDepth for FORCE_COLOR.
function shouldColorize(stream) {
  const force = process.env.FORCE_COLOR;
  if (force !== undefined) return ["", "1", "true", "2", "3"].includes(force);
  return !!stream?.isTTY && (typeof stream.getColorDepth === "function" ? stream.getColorDepth() > 2 : true);
}

// Node's isNodeStream, isReadableStream, or isWritableStream.
const isStyleStream = (stream) => !!stream && (!!(stream._readableState || stream._writableState) ||
  (typeof stream.on === "function" && (typeof stream.write === "function" || typeof stream.pipe === "function")) ||
  (typeof stream.pipeThrough === "function" && typeof stream.getReader === "function" && typeof stream.cancel === "function") ||
  (typeof stream.getWriter === "function" && typeof stream.abort === "function"));

function styleText(format, text, { validateStream = true, stream = process.stdout } = {}) {
  errors.validate.string(text, "text");
  errors.validate.boolean(validateStream, "options.validateStream");
  let skipColorize = false;
  if (validateStream) {
    if (!isStyleStream(stream)) throw errors.invalidArgType("stream", "an instance of ReadableStream, WritableStream, or Stream", stream);
    skipColorize = !shouldColorize(stream);
  }
  const codes = [];
  for (const key of Array.isArray(format) ? format : [format]) {
    if (key === "none") continue;
    const style = Object.prototype.hasOwnProperty.call(inspect.colors, key) ? inspect.colors[key] : undefined;
    if (style == null) {
      const allowed = Object.keys(inspect.colors).map((name) => `'${name}'`).join(", ");
      throw errors.invalidArgValue("format", key, `must be one of: ${allowed}`);
    }
    if (!skipColorize) codes.push(style);
  }
  if (skipColorize) return text;
  const escape = (code) => `\u001b[${code}m`;
  // A nested style's reset inside the text reopens this style, as in Node.
  const body = codes.reduce((current, code) => current.replace(new RegExp(`\\u001b\\[${code[1]}m`, "g"), (match, offset) => {
    if (offset + match.length >= current.length) return match;
    const reopen = escape(code[0]);
    return code[0] === inspect.colors.dim?.[0] || code[0] === inspect.colors.bold?.[0] ? `${match}${reopen}` : reopen;
  }), text);
  return `${codes.map((code) => escape(code[0])).join("")}${body}${codes.map((code) => escape(code[1])).reverse().join("")}`;
}

async function aborted(signal, resource) {
  if (signal === null || typeof signal !== "object" || !("aborted" in signal)) {
    throw errors.invalidArgType("signal", "an instance of AbortSignal", signal);
  }
  if (resource === null || (typeof resource !== "object" && typeof resource !== "function")) {
    throw errors.invalidArgType("resource", "of type object", resource);
  }
  if (signal.aborted) return;
  return new Promise((resolve) => signal.addEventListener("abort", resolve, { once: true }));
}

const legacy = {
  isArray: Array.isArray,
  isBoolean: (value) => typeof value === "boolean",
  isNull: (value) => value === null,
  isNullOrUndefined: (value) => value === null || value === undefined,
  isNumber: (value) => typeof value === "number",
  isString: (value) => typeof value === "string",
  isSymbol: (value) => typeof value === "symbol",
  isUndefined: (value) => value === undefined,
  isRegExp: types.isRegExp,
  isObject: (value) => value !== null && typeof value === "object",
  isDate: types.isDate,
  isError: (value) => value instanceof Error || tagOf(value) === "Error",
  isFunction: (value) => typeof value === "function",
  isPrimitive: (value) => value === null || (typeof value !== "object" && typeof value !== "function"),
};

function extend(target, source) {
  if (source === null || typeof source !== "object") return target;
  const keys = Object.keys(source);
  for (let i = keys.length - 1; i >= 0; i--) target[keys[i]] = source[keys[i]];
  return target;
}

function transferableAbortSignal(signal) {
  if (!(signal instanceof AbortSignal)) throw errors.invalidArgType("signal", "an instance of AbortSignal", signal);
  return signal;
}

module.exports = {
  ...legacy,
  inspect,
  format,
  formatWithOptions,
  promisify,
  callbackify,
  deprecate,
  inherits,
  types,
  isDeepStrictEqual,
  debuglog,
  debug: debuglog,
  stripVTControlCharacters,
  styleText,
  aborted,
  toUSVString: (text) => String(text).toWellFormed ? String(text).toWellFormed() : String(text),
  get TextEncoder() {
    return require("internal/web").TextEncoder;
  },
  get TextDecoder() {
    return require("internal/web").TextDecoder;
  },
  parseArgs: (config) => require("internal/parse_args").parseArgs(config),
  getSystemErrorName: errors.getSystemErrorName,
  getSystemErrorMap: () => new Map(errors.getSystemErrorMap()),
  getSystemErrorMessage: errors.getSystemErrorMessage,
  get MIMEType() {
    return require("internal/mime").MIMEType;
  },
  get MIMEParams() {
    return require("internal/mime").MIMEParams;
  },
  transferableAbortController: () => new AbortController(),
  transferableAbortSignal,
  _stylize: stylize,
  isBuffer: deprecate((value) => Buffer.isBuffer(value), "The `util.isBuffer` API is deprecated. Please use `Buffer.isBuffer()` instead.", "DEP0046"),
  _extend: deprecate(extend, "The `util._extend` API is deprecated. Please use Object.assign() instead.", "DEP0060"),
};
