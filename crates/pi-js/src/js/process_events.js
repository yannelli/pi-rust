// process.emitWarning, the uncaught exception capture callback, and the order in which an uncaught
// error or unhandled rejection reaches process listeners, as in Node's internal/process/execution
// and internal/process/warning. Most runs warn of nothing and reject nothing unhandled, so the code
// for those loads on first use: internal/process_warning and internal/process_rejection.
const { codeError, invalidArgType } = require("internal/errors");

module.exports = function setup(process) {
  // Node calls the callback as a method of this object.
  const exceptionHandlerState = { captureFn: null };

  process.setUncaughtExceptionCaptureCallback = function setUncaughtExceptionCaptureCallback(fn) {
    if (fn === null) {
      exceptionHandlerState.captureFn = fn;
      return;
    }
    if (typeof fn !== "function") throw invalidArgType("fn", "of type function or null", fn);
    if (exceptionHandlerState.captureFn !== null) {
      throw codeError(Error, "ERR_UNCAUGHT_EXCEPTION_CAPTURE_ALREADY_SET",
        "`process.setupUncaughtExceptionCapture()` was called while a capture callback was already active");
    }
    exceptionHandlerState.captureFn = fn;
  };
  process.hasUncaughtExceptionCaptureCallback = function hasUncaughtExceptionCaptureCallback() {
    return exceptionHandlerState.captureFn !== null;
  };

  // In the `node` command line (runner.rs sets internal.commandLine), uncaught errors take the path
  // of Node's process._fatalException: internal/process_fatal, loaded on the first one.
  internal.processFatal = (commandLine) =>
    require("internal/process_fatal")(process, exceptionHandlerState, commandLine);

  // Node's process._fatalException: monitors, then the capture callback (which the domain module
  // also sets), then 'uncaughtException' listeners. An unhandled rejection with no
  // 'unhandledRejection' listener takes the same path (--unhandled-rejections=throw).
  let reported;
  internal.processRejectionHandled = (promise) => {
    const id = reported?.get(promise);
    if (id === undefined) return;
    reported.delete(promise);
    if (!process.emit("rejectionHandled", promise)) {
      const warning = new Error(`Promise rejection was handled asynchronously (rejection id: ${id})`);
      warning.name = "PromiseRejectionHandledWarning";
      warning.id = id;
      process.emitWarning(warning);
    }
  };
  let workerErrors;
  internal.processUncaught = function processUncaught(kind, error, promise, id, domain) {
    if (promise !== undefined) (reported ??= new WeakMap()).set(promise, id);
    if (internal.commandLine) return internal.commandLine.errors().uncaught(kind, error, promise, id, domain);
    if (internal.workerUncaught) {
      workerErrors ??= internal.processFatal(internal.workerInfo);
      return workerErrors.uncaught(kind, error, promise, id, domain);
    }
    let origin = "uncaughtException";
    if (kind === "unhandledRejection") {
      if (domain ? domain.emit("error", error) : process.emit("unhandledRejection", error, promise)) return true;
      origin = kind;
      // V8 gives every error its own 'stack'; QuickJS keeps it on Error.prototype.
      const errorLike = typeof error === "object" && error !== null && (Object.hasOwn(error, "stack") || Error.isError(error));
      if (!errorLike) {
        const watched = exceptionHandlerState.captureFn !== null || process.listenerCount("uncaughtException") > 0 ||
          process.listenerCount("uncaughtExceptionMonitor") > 0;
        if (!watched) return false;
        const UnhandledPromiseRejection = require("internal/process_rejection");
        error = new UnhandledPromiseRejection(error);
      }
    }
    process.emit("uncaughtExceptionMonitor", error, origin);
    if (exceptionHandlerState.captureFn !== null) {
      exceptionHandlerState.captureFn(error);
      return true;
    }
    if (origin === "uncaughtException" && internal.domainHandler && internal.domainHandler(error)) return true;
    return process.emit("uncaughtException", error, origin);
  };

  installWarnings(process);
};

function installWarnings(process) {
  let warnings = null;
  const load = () => (warnings ??= require("internal/process_warning")(process));
  // Node's default 'warning' listener, which user listeners do not replace.
  function onWarning(warning) {
    load().onWarning(warning);
  }
  if (process.env.NODE_NO_WARNINGS !== "1") process.on("warning", onWarning);
  process.emitWarning = function emitWarning(warning, type, code, ctor) {
    return load().emitWarning(warning, type, code, ctor);
  };
}
