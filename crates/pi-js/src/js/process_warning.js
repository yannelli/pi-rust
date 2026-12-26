// process.emitWarning and Node's default 'warning' listener (internal/process/warning), for
// internal/process_events, which loads this on the first warning.
const { invalidArgType, validate } = require("internal/errors");

module.exports = function setup(process) {
  let traceHelperShown = false;
  const disabled = () => process.env.NODE_NO_WARNINGS === "1" ||
    (internal.commandLine?.noWarnings ?? process.execArgv.includes("--no-warnings"));

  // What Node's default 'warning' listener writes.
  function onWarning(warning) {
    if (disabled() || !(warning instanceof Error)) return;
    const isDeprecation = warning.name === "DeprecationWarning";
    if (isDeprecation && process.noDeprecation) return;
    const trace = process.traceProcessWarnings || (isDeprecation && process.traceDeprecation);
    let message = `(${process.release.name}:${process.pid}) `;
    if (warning.code) message += `[${warning.code}] `;
    // V8's stack starts with the error's name and message; QuickJS's has the frames only.
    if (trace && warning.stack) message += `${warning.name}: ${warning.message}\n${warning.stack.trimEnd()}`;
    else message += typeof warning.toString === "function" ? `${warning.toString()}` : Error.prototype.toString.call(warning);
    if (typeof warning.detail === "string") message += `\n${warning.detail}`;
    if (!trace && !traceHelperShown) {
      const flag = isDeprecation ? "--trace-deprecation" : "--trace-warnings";
      const argv0 = require("path").basename(process.argv0 || "node", ".exe");
      message += `\n(Use \`${argv0} ${flag} ...\` to show where the warning was created)`;
      traceHelperShown = true;
    }
    require("console").error(message);
  }

  function createWarning(message, type, code, ctor, detail) {
    const limit = Error.stackTraceLimit;
    Error.stackTraceLimit = 0;
    const warning = new Error(message);
    Error.stackTraceLimit = limit;
    warning.name = String(type || "Warning");
    if (code !== undefined) warning.code = code;
    if (detail !== undefined) warning.detail = detail;
    Error.captureStackTrace(warning, ctor || process.emitWarning);
    return warning;
  }

  function emitWarning(warning, type, code, ctor) {
    if (process.noDeprecation && type === "DeprecationWarning") return;
    let detail;
    if (type !== null && typeof type === "object" && !Array.isArray(type)) {
      ctor = type.ctor;
      code = type.code;
      if (typeof type.detail === "string") detail = type.detail;
      type = type.type || "Warning";
    } else if (typeof type === "function") {
      ctor = type;
      code = undefined;
      type = "Warning";
    }
    if (type !== undefined) validate.string(type, "type");
    if (typeof code === "function") {
      ctor = code;
      code = undefined;
    } else if (code !== undefined) validate.string(code, "code");
    if (typeof warning === "string") warning = createWarning(warning, type, code, ctor, detail);
    else if (!(warning instanceof Error)) throw invalidArgType("warning", "of type string or an instance of Error", warning);
    if (warning.name === "DeprecationWarning") {
      if (process.noDeprecation) return;
      if (process.throwDeprecation) {
        process.nextTick(() => {
          throw warning;
        });
        return;
      }
    }
    process.nextTick(() => process.emit("warning", warning));
  }

  return { onWarning, emitWarning };
};
