// node:worker_threads. A Worker is a new pi-js runtime on its own OS thread. It talks to its
// parent over two native port pairs: one public (postMessage) and one for control messages.
const EventEmitter = require("events");
const path = require("path");
const { codeError, invalidArgType, validate } = require("internal/errors");
const ports = require("internal/worker_ports");
const nativeWorker = native.worker;

const SHARE_ENV = Symbol.for("nodejs.worker_threads.SHARE_ENV");
const info = internal.workerInfo;
const isMainThread = !info;
const threadId = info ? info.threadId : 0;
const environmentData = new Map();
let parentPort = null;
let workerData = null;
// For postMessageToThread: on the main thread, the port to each thread (a child's control port
// or one a nested worker registered); in a worker, its port to the main thread.
const threadsPorts = new Map();
let mainThreadPort = null;
let messaging;
const lazyMessaging = () =>
  (messaging ??= require("internal/worker_threads_messaging").setup(threadsPorts, mainThreadPort));

// Node's is an async function of four parameters.
async function postMessageToThread(threadId, value, transferList, timeout) {
  return lazyMessaging().postMessageToThread(threadId, value, transferList, timeout);
}

function setEnvironmentData(key, value) {
  if (value === undefined) environmentData.delete(key);
  else environmentData.set(key, value);
}

function getEnvironmentData(key) {
  return environmentData.get(key);
}

// Node's parseResourceLimits: numbers only, in the order young, old, code range, stack; -1 is unset.
function parseResourceLimits(object) {
  const limits = [-1, -1, -1, -1];
  if (typeof object !== "object" || object === null) return limits;
  if (typeof object.maxOldGenerationSizeMb === "number") limits[1] = Math.max(object.maxOldGenerationSizeMb, 2);
  if (typeof object.maxYoungGenerationSizeMb === "number") limits[0] = object.maxYoungGenerationSizeMb;
  if (typeof object.codeRangeSizeMb === "number") limits[2] = object.codeRangeSizeMb;
  if (typeof object.stackSizeMb === "number") limits[3] = object.stackSizeMb;
  return limits;
}

function makeResourceLimits(limits) {
  return { maxYoungGenerationSizeMb: limits[0], maxOldGenerationSizeMb: limits[1], codeRangeSizeMb: limits[2],
    stackSizeMb: limits[3] };
}

function eventLoopUtilization(util1, util2) {
  const zero = { idle: 0, active: 0, utilization: 0 };
  if (!this[kIsOnline] || !this[kHandle]) return zero;
  const times = nativeWorker.loopTimes(this[kHandle]);
  if (!times) return zero;
  return require("internal/perf_node").internalEventLoopUtilization(times, util1, util2);
}

// worker.stdout or worker.stderr, made when first read or written to: a worker that prints
// nothing leaves node:stream unloaded. Unless the option asked for the stream itself, it pipes
// into the parent's own.
function stdioStream(worker, name) {
  const stdio = worker[kStdio];
  let stream = stdio[name];
  if (stream === undefined) {
    const { Readable } = require("stream");
    stream = stdio[name] = new Readable({ read() {} });
    if (stdio.pipe[name]) pipeWithoutWarning(stream, process[name]);
    if (stdio.ended) stream.push(null);
  }
  return stream;
}

// Node's pipeWithoutWarning: piping many workers into process.stdout raises no listener warning.
function pipeWithoutWarning(source, destination) {
  const sourceMax = source._maxListeners;
  const destinationMax = destination._maxListeners;
  source.setMaxListeners(Infinity);
  destination.setMaxListeners(Infinity);
  source.pipe(destination);
  source._maxListeners = sourceMax;
  destination._maxListeners = destinationMax;
}

function scriptFile(filename) {
  if (filename !== null && typeof filename === "object" && typeof filename.href === "string") {
    const url = new URL(filename.href);
    if (url.protocol !== "file:") throw codeError(TypeError, "ERR_INVALID_URL_SCHEME", "The URL must be of scheme file");
    return require("url").fileURLToPath(url);
  }
  if (typeof filename !== "string") throw invalidArgType("filename", "of type string or an instance of URL", filename);
  if (filename.startsWith("file:")) return require("url").fileURLToPath(filename);
  if (!path.isAbsolute(filename) && !/^\.\.?[\\/]/.test(filename)) {
    throw codeError(TypeError, "ERR_WORKER_PATH", "The worker script or module filename must be an absolute path or a " +
      `relative path starting with './' or '../'. Received "${filename}"`);
  }
  return path.resolve(filename);
}

const kLoader = Symbol("loader");
const kHandle = Symbol("kHandle");
const kPort = Symbol("kPort");
const kControl = Symbol("kControl");
const kOnEvent = Symbol("kOnEvent");
const kLimits = Symbol("kLimits");
const kIsOnline = Symbol("kIsOnline");
const kForget = Symbol("kForget");
const kStdio = Symbol("kStdio");

class Worker extends EventEmitter {
  constructor(filename, options = {}) {
    super();
    validate.object(options, "options");
    const isEval = !!options.eval;
    if (isEval && typeof filename !== "string") throw invalidArgType("filename", "of type string", filename);
    const file = isEval ? null : scriptFile(filename);
    const argv = options.argv === undefined ? [] : (validate.array(options.argv, "options.argv"), options.argv.map(String));
    let execArgv = process.execArgv;
    if (options.execArgv !== undefined) {
      validate.array(options.execArgv, "options.execArgv");
      execArgv = options.execArgv.map(String);
    }
    const [error, dnsOrder, rejections] = nativeWorker.options(execArgv);
    if (error) throw codeError(Error, "ERR_WORKER_INVALID_EXEC_ARGV",
      "Initiated Worker with invalid execArgv flags: " + error);
    let env = { ...process.env };
    let envStore;
    if (options.env === SHARE_ENV) {
      internal.envStore ??= nativeWorker.envCreate({ ...process.env });
      envStore = internal.envStore;
    } else if (options.env !== undefined && options.env !== null) {
      validate.object(options.env, "options.env");
      env = Object.fromEntries(Object.entries(options.env).map(([key, value]) => [key, String(value)]));
    }
    const name = options.name === undefined ? "" : (validate.string(options.name, "options.name"), options.name);
    const raw = parseResourceLimits(options.resourceLimits);
    const limits = (this[kLimits] = nativeWorker.resourceLimits(raw));
    const stdin = !!options.stdin;
    const stdio = (this[kStdio] = { pipe: { stdout: !options.stdout, stderr: !options.stderr }, ended: false });
    let transferList = options.transferList;
    const payload = { workerData: options.workerData, environmentData: [...environmentData] };
    if (options[kLoader]) payload.loader = true;
    const hasStdin = !!options.stdin;
    this.threadId = nativeWorker.nextThreadId();
    const [portParent, portChild] = nativeWorker.channel();
    const [controlParent, controlChild] = nativeWorker.channel();
    const port = (this[kPort] = ports.createPort(portParent));
    const control = (this[kControl] = ports.createPort(controlParent));
    try {
      if (!isMainThread) {
        payload.mainThreadPort = lazyMessaging().createMainThreadPort(this.threadId);
        transferList = [payload.mainThreadPort, ...require("internal/worker_clone").transferItems(transferList)];
      }
      const workerInfo = { threadId: this.threadId, portId: portChild, controlId: controlChild, eval: isEval,
        code: isEval ? filename : null, filename: file, execArgv, dnsOrder, rejections, stdin: hasStdin, envStore, name,
        resourceLimits: limits[1] };
      const init = `__pi_internal.workerInfo = ${JSON.stringify(workerInfo)}; __pi_internal.builtin("worker_threads");` +
        " __pi_internal.workerStart";
      stdio.stdin = stdin ? new (require("stream").Writable)({
        write(chunk, encoding, callback) {
          control.postMessage({ type: "stdin", chunk: Buffer.from(chunk, encoding) });
          callback();
        },
        final(callback) {
          control.postMessage({ type: "stdinEnd" });
          callback();
        },
      }) : null;
      port.on("message", (value) => this.emit("message", value));
      port.on("messageerror", (error) => this.emit("messageerror", error));
      port.unref();
      control.on("message", (message) => {
        if (message?.type === "error") {
          if (message.fields) Object.defineProperties(message.error, message.fields);
          this.emit("error", message.error);
        } else if (isMainThread) lazyMessaging().handleMessageFromThread(message);
      });
      control.unref();
      control.postMessage(payload, transferList);
      // QuickJS has one heap: it holds both generations, and the young generation's size sets how
      // much the worker allocates between GC runs (V8 collects it when one semi-space fills).
      const [requested, effective] = limits;
      const MB = 1024 * 1024;
      this[kHandle] = nativeWorker.spawn({
        loader: !!payload.loader,
        name: `pi-js-worker-${this.threadId}`,
        argv: [process.execPath, ...(file ? [file] : []), ...argv],
        env,
        init,
        ports: [portChild, controlChild],
        memoryLimit: requested[0] > 0 || requested[1] > 0 ? Math.ceil((effective[0] + effective[1]) * MB) : null,
        youngBytes: requested[0] > 0 ? Math.max(1, Math.floor((effective[0] * MB) / 3)) : 0,
        stackSize: Math.ceil(effective[3] * MB),
      }, (kind, value) => this[kOnEvent](kind, value));
    } catch (error) {
      payload.mainThreadPort?.close();
      port.close();
      control.close();
      nativeWorker.close(portChild);
      nativeWorker.close(controlChild);
      throw error;
    }
    if (isMainThread) threadsPorts.set(this.threadId, control);
    this[kIsOnline] = false;
    this.performance = { eventLoopUtilization: eventLoopUtilization.bind(this) };
    process.nextTick(() => process.emit("worker", this));
  }
  [kOnEvent](kind, value) {
    if (kind === "online") {
      this[kIsOnline] = true;
      this.emit("online");
    } else if (kind === "stdout" || kind === "stderr") stdioStream(this, kind).push(Buffer.from(value));
    else if (kind === "error") this.emit("error", value);
    else if (kind === "exit") {
      ports.drain(this[kPort]);
      ports.drain(this[kControl]);
      this[kForget]();
      this[kHandle] = null;
      this[kPort].close();
      this[kControl].close();
      const stdio = this[kStdio];
      stdio.ended = true;
      stdio.stdout?.push(null);
      stdio.stderr?.push(null);
      this.threadId = -1;
      this.emit("exit", value);
    }
  }
  [kForget]() {
    if (isMainThread) threadsPorts.delete(this.threadId);
    else lazyMessaging().destroyMainThreadPort(this.threadId);
  }
  get stdin() {
    return this[kStdio].stdin;
  }
  get stdout() {
    return stdioStream(this, "stdout");
  }
  get stderr() {
    return stdioStream(this, "stderr");
  }
  get resourceLimits() {
    if (this[kHandle] === null) return {};
    return makeResourceLimits(this[kLimits][nativeWorker.started(this[kHandle]) ? 1 : 0]);
  }
  postMessage(...args) {
    if (this[kHandle] !== null) this[kPort].postMessage(...args);
  }
  terminate(callback) {
    if (typeof callback === "function") {
      process.emitWarning("Passing a callback to worker.terminate() is deprecated. It returns a Promise instead.",
        "DeprecationWarning", "DEP0132");
      this.once("exit", (code) => process.nextTick(callback, null, code));
    }
    if (this[kHandle] === null) return Promise.resolve();
    return new Promise((resolve) => {
      this.once("exit", resolve);
      nativeWorker.terminate(this[kHandle]);
    });
  }
  ref() {
    if (this[kHandle] !== null) nativeWorker.ref(this[kHandle], true);
  }
  unref() {
    if (this[kHandle] !== null) nativeWorker.ref(this[kHandle], false);
  }
  getHeapSnapshot() {
    return Promise.reject(internal.unsupported("worker.getHeapSnapshot"));
  }
}

internal.createLoaderWorker = (port) =>
  new Worker("", { eval: true, [kLoader]: true, workerData: port, transferList: [port] });

// Inside a worker: read the start-up message, then set up parentPort, stdin, and error reports.
if (info) {
  const control = ports.createPort(info.controlId);
  const start = ports.receiveMessageOnPort(control);
  const payload = start ? start.message : {};
  mainThreadPort = payload.mainThreadPort ?? control;
  workerData = payload.workerData ?? null;
  info.loader = !!payload.loader;
  for (const [key, value] of payload.environmentData || []) environmentData.set(key, value);
  parentPort = ports.createPort(info.portId);
  if (info.envStore !== undefined && info.envStore !== null) internal.envStore = info.envStore;
  process.execArgv = info.execArgv;
  if (info.dnsOrder != null) {
    try {
      require("internal/dns_lookup").initialize(info.dnsOrder);
    } catch (error) {
      const site = native.process.throwSite(error);
      require("internal/process_report")(process, new Map())(error, site);
      native.process.exit(1);
    }
  }
  process.chdir = () => {
    throw codeError(TypeError, "ERR_WORKER_UNSUPPORTED_OPERATION", "process.chdir() is not supported in workers");
  };
  // As in Node, process.stdin is made when first read; chunks that come before wait for it.
  let stdin;
  const early = [];
  Object.defineProperty(process, "stdin", {
    configurable: true,
    enumerable: true,
    get() {
      if (stdin === undefined) {
        const { Readable } = require("stream");
        stdin = new Readable({
          read() { control.ref(); },
          destroy(error, done) {
            control.unref();
            done(error);
          },
        });
        if (!info.stdin) stdin.push(null);
        for (const chunk of early.splice(0)) stdin.push(chunk);
      }
      return stdin;
    },
  });
  const pushStdin = (chunk) => {
    if (stdin === undefined) early.push(chunk);
    else stdin.push(chunk);
    if (chunk === null) control.unref();
  };
  control.on("message", (message) => {
    if (message && message.type === "stdin") pushStdin(Buffer.from(message.chunk));
    else if (message && message.type === "stdinEnd") pushStdin(null);
    else if (!payload.mainThreadPort) lazyMessaging().handleMessageFromMainThread(message);
  });
  control.unref();
  if (payload.mainThreadPort) {
    mainThreadPort.on("message", (message) => lazyMessaging().handleMessageFromMainThread(message));
    mainThreadPort.unref();
  }
  // Node skips 'exit' listeners if the uncaught exception handler itself threw.
  internal.workerUncaught = (error, handlerThrew = false) => {
    if (process._exiting || nativeWorker.outOfMemory()) return true;
    try {
      process._exiting = true;
      process.exitCode = 1;
      if (!handlerThrew) process.emit("exit", 1);
    } catch {}
    try {
      // Structured cloning drops these own properties. Node preserves them on uncaught errors.
      let fields;
      if (Error.isError(error)) {
        fields = {};
        for (const key of ["name", "code"]) {
          const descriptor = Object.getOwnPropertyDescriptor(error, key);
          if (descriptor && "value" in descriptor) fields[key] = descriptor;
        }
      }
      control.postMessage({ type: "error", error, fields });
    } catch {
      control.postMessage({ type: "error", error: new Error(String(error)) });
    }
    process.exit(1);
    return true;
  };
  internal.workerStart = () => {
    if (info.loader) return require("internal/module_loader_worker").start(workerData);
    if (info.eval) {
      const filename = path.join(process.cwd(), "[worker eval]");
      const module = { exports: {}, filename, id: filename };
      try {
        const run = new Function("exports", "require", "module", "__filename", "__dirname", info.code);
        run.call(module.exports, module.exports, internal.createRequire(filename), module, filename, process.cwd());
      } catch (error) {
        internal.handleUncaught("uncaughtException", error);
      }
      return;
    }
    import(info.filename).catch((error) => internal.handleUncaught("uncaughtException", error));
  };
}

module.exports = {
  isMainThread,
  isInternalThread: !!info?.loader,
  parentPort: info?.loader ? null : parentPort,
  threadId,
  workerData: info?.loader ? null : workerData,
  resourceLimits: info ? makeResourceLimits(info.resourceLimits) : {},
  postMessageToThread,
  Worker,
  MessageChannel: ports.MessageChannel,
  MessagePort: ports.MessagePort,
  BroadcastChannel: ports.BroadcastChannel,
  receiveMessageOnPort: ports.receiveMessageOnPort,
  markAsUntransferable: ports.markAsUntransferable,
  isMarkedAsUntransferable: ports.isMarkedAsUntransferable,
  moveMessagePortToContext: ports.moveMessagePortToContext,
  setEnvironmentData,
  getEnvironmentData,
  SHARE_ENV,
};
