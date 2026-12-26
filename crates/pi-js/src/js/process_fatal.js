// Uncaught errors in the `node` command line (runner.rs), as Node's process._fatalException
// (lib/internal/process/execution.js) with TriggerUncaughtException and ReportFatalException
// (src/node_errors.cc): the 'exit' event and the exit code, and the ES module loader's path for
// errors. Loaded on the first such error; the report on stderr is internal/process_report.
const kGenericUserError = 1;
const kExceptionInFatalExceptionHandler = 7;
const noop = () => {};

module.exports = function setup(process, handlerState, commandLine) {
  let reporter = null;
  function getReporter() {
    return reporter ??= require("internal/process_report")(process, commandLine.evalSources);
  }

  function unsettled() {
    process.exitCode = 13;
    if (commandLine.awaitOffset === undefined || commandLine.noWarnings) return;
    getReporter().unsettled(commandLine.pending, commandLine.awaitOffset);
  }

  // process._fatalException: false when no capture callback, domain or listener took the error.
  function fatalException(error, fromPromise) {
    const type = fromPromise ? "unhandledRejection" : "uncaughtException";
    process.emit("uncaughtExceptionMonitor", error, type);
    if (handlerState.captureFn !== null) {
      handlerState.captureFn(error);
    } else if (!(type === "uncaughtException" && internal.domainHandler && internal.domainHandler(error)) &&
      !process.emit("uncaughtException", error, type)) {
      if (internal.workerUncaught) return false;
      try {
        if (!process._exiting) {
          process._exiting = true;
          process.exitCode = kGenericUserError;
          process.emit("exit", kGenericUserError);
        }
      } catch {
        // Nothing to be done about it at this point.
      }
      return false;
    }
    // Node makes sure the next loop iteration runs, with timers.setImmediate; the native queue under it
    // does the same without loading the timers module.
    native.timers.immediate(noop);
    return true;
  }

  // TriggerUncaughtException: a handler that throws ends the process with 7 and no 'exit' event;
  // an error no one took ends it with process.exitCode, which _fatalException set to 1 unless an
  // 'exit' listener changed it. A `site` of null is where the error was made, found when reported.
  function trigger(error, fromPromise, site) {
    let handled;
    try {
      handled = fatalException(error, fromPromise);
    } catch (thrown) {
      if (internal.workerUncaught) return internal.workerUncaught(thrown, true);
      getReporter()(thrown, throwSite(thrown));
      native.process.exit(kExceptionInFatalExceptionHandler);
    }
    if (handled) return;
    if (internal.workerUncaught) return internal.workerUncaught(error);
    getReporter()(error, site);
    native.process.exit(process.exitCode ?? kGenericUserError);
  }

  // From the runtime: an error a callback threw, or a rejection no handler took by the end of the
  // microtask queue (Node's throwUnhandledRejectionsMode). Returns only when it was handled.
  function uncaught(kind, error, promise, id, domain) {
    if (kind !== "unhandledRejection") {
      trigger(error, false, throwSite(error));
      return true;
    }
    const mode = commandLine.rejections ?? "throw";
    const reason = () => isErrorLike(error) ? error : new (require("internal/process_rejection"))(error);
    if (mode === "strict") trigger(reason(), true, null);
    let handled;
    try {
      handled = domain ? domain.emit("error", error) : process.emit("unhandledRejection", error, promise);
    } catch (thrown) {
      trigger(thrown, false, throwSite(thrown));
      return true;
    }
    if (!handled && mode === "throw") trigger(reason(), true, null);
    if (mode === "warn" || (!handled && (mode === "strict" || mode === "warn-with-error-code"))) {
      require("internal/process_rejection").warn(process, error, id);
      if (mode === "warn-with-error-code") process.exitCode = kGenericUserError;
    }
    return true;
  }

  // V8's message location for an error just thrown: the instruction that threw it.
  function throwSite(value) {
    return native.process.throwSite(value) ?? undefined;
  }

  // asyncRunEntryPointWithESMLoader's path for an error from an --import module or the entry point
  // after them, or from an ES module entry point. Node prints an error that -e code threw with the
  // line it was thrown at, as vm's displayErrors decorates it; any other with the line it was made.
  function loaderError(error, evaluated) {
    if (handlerState.captureFn !== null) {
      fatalException(error);
      return;
    }
    const isObject = error !== null && (typeof error === "object" || typeof error === "function");
    trigger(error, true, (evaluated && isObject ? throwSite(error) : undefined) ?? null);
  }

  function rejectPrint() {
    throw require("internal/errors").codeError(Error, "ERR_EVAL_ESM_CANNOT_PRINT", "--print cannot be used with ESM input");
  }

  function rejectFile() {
    throw require("internal/errors").codeError(Error, "ERR_INPUT_TYPE_NOT_ALLOWED",
      "--input-type can only be used with string input via --eval, --print, or STDIN");
  }

  function rejectTypeScript(code, message, header) {
    trigger(require("internal/errors").codeError(SyntaxError, code, message), false, header);
  }

  return { uncaught, loaderError, rejectPrint, rejectFile, rejectTypeScript, unsettled };
};

// Node's isErrorLike; V8 gives every error its own 'stack', QuickJS keeps it on Error.prototype.
function isErrorLike(value) {
  return typeof value === "object" && value !== null && (Object.hasOwn(value, "stack") || Error.isError(value));
}
