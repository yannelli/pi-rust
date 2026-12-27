// Node's UnhandledPromiseRejection (internal/process/promises): what an unhandled rejection whose
// reason is not an error becomes. Loaded on the first one.
class UnhandledPromiseRejection extends Error {
  code = "ERR_UNHANDLED_REJECTION";
  name = "UnhandledPromiseRejection";
  constructor(reason) {
    super("This error originated either by throwing inside of an async function without a catch block, or by " +
      `rejecting a promise which was not handled with .catch(). The promise rejected with the reason "${noSideEffectsToString(reason)}".`);
  }
}

// V8's Object::NoSideEffectsToString: reads data properties only and runs no user code.
function dataProperty(object, key) {
  for (let current = object; current !== null; current = Object.getPrototypeOf(current)) {
    const descriptor = Object.getOwnPropertyDescriptor(current, key);
    if (descriptor) return "value" in descriptor ? descriptor.value : undefined;
  }
  return undefined;
}

function noSideEffectsToString(value) {
  if (typeof value === "function") return Function.prototype.toString.call(value);
  if (value === null || typeof value !== "object") return String(value);
  const toString = dataProperty(value, "toString");
  if (value instanceof Error || toString === Error.prototype.toString) {
    const name = dataProperty(value, "name");
    const message = dataProperty(value, "message");
    const shownName = name === undefined ? "Error" : String(name);
    const shownMessage = message === undefined ? "" : String(message);
    if (!shownName) return shownMessage;
    return shownMessage ? `${shownName}: ${shownMessage}` : shownName;
  }
  if (toString === Object.prototype.toString) {
    const ctor = dataProperty(value, "constructor");
    const name = typeof ctor === "function" ? dataProperty(ctor, "name") : undefined;
    if (typeof name === "string" && name !== "") return `#<${name}>`;
  }
  const tag = dataProperty(value, Symbol.toStringTag);
  const builtin = Array.isArray(value) ? "Array" : "Object";
  return `[object ${typeof tag === "string" ? tag : builtin}]`;
}

UnhandledPromiseRejection.warn = (process, reason, id) => {
  const name = "UnhandledPromiseRejectionWarning";
  const warning = new Error("Unhandled promise rejection. This error originated either by throwing inside of an async " +
    "function without a catch block, or by rejecting a promise which was not handled with .catch(). To terminate " +
    "the node process on unhandled promise rejection, use the CLI flag `--unhandled-rejections=strict` " +
    `(see https://nodejs.org/api/cli.html#cli_unhandled_rejections_mode). (rejection id: ${id})`);
  warning.name = name;
  if (Error.isError(reason) && typeof reason.stack === "string") {
    warning.stack = reason.stack;
    process.emitWarning(`${noSideEffectsToString(reason)}\n${reason.stack.trimEnd()}`, name);
  } else {
    process.emitWarning(noSideEffectsToString(reason), name);
  }
  process.emitWarning(warning);
};

module.exports = UnhandledPromiseRejection;
