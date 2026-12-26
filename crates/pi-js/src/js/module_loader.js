// One private loader thread per importing runtime. Registration and import.meta.resolve
// need a synchronous reply without running any of the caller's pending jobs.
const ports = require("internal/worker_ports");
const { codeError } = require("internal/errors");
const graph = require("internal/module_graph");
require("worker_threads");

const { port1: channel, port2 } = new ports.MessageChannel();
const worker = internal.createLoaderWorker(port2);
worker.unref();
const requests = new Map();
let nextId = 0;
let failure;

function stopped() {
  return codeError(Error, "ERR_WORKER_NOT_RUNNING", "Worker instance not running");
}

function stop(error) {
  failure ??= error;
  channel.close();
  for (const request of requests.values()) request.reject(failure);
  requests.clear();
}
worker.on("error", stop);
worker.on("exit", () => stop(stopped()));
channel.on("close", () => stop(stopped()));
channel.on("messageerror", stop);

function unpack(reply) {
  if (!reply) throw stopped();
  if (reply.ok) return reply.value;
  const error = reply.error;
  if (reply.fields) Object.defineProperties(error, reply.fields);
  throw error;
}

channel.on("message", (reply) => {
  const request = requests.get(reply.id);
  if (!request) return;
  requests.delete(reply.id);
  if (!requests.size) channel.unref();
  try {
    request.resolve(unpack(reply));
  } catch (error) {
    request.reject(error);
  }
});
channel.unref();

function dispatch(method, args) {
  return new Promise((resolve, reject) => {
    if (failure) throw failure;
    const id = ++nextId;
    channel.postMessage({ id, method, args });
    requests.set(id, { resolve, reject });
    channel.ref();
  });
}

function sendSync(method, args, transfers = []) {
  if (failure) throw failure;
  const { port1, port2 } = new ports.MessageChannel();
  try {
    channel.postMessage({ reply: port2, method, args }, [port2, ...transfers]);
    return unpack(ports.waitForReply(port1));
  } finally {
    port1.close();
    port2.close();
  }
}

function hookRequire(module, ordinary, requireSupplied) {
  const parentURL = graph.toUrl(module.filename);
  function resolve(name, load) {
    let filename;
    try {
      filename = ordinary.resolve(name);
    } catch (error) {
      if (error.code === "MODULE_NOT_FOUND") {
        error.message = `Cannot find module '${name}'\nRequire stack:\n- ${module.filename}`;
        error.requireStack = [module.filename];
      }
      throw error;
    }
    const specifier = graph.toUrl(filename);
    const importAttributes = load && filename.endsWith(".json") ? { type: "json" } : {};
    return sendSync("resolve", { specifier, parentURL, importAttributes });
  }
  function require(name) {
    const resolution = resolve(name, true);
    const key = graph.filename(resolution.url);
    if (key.startsWith("node:")) return ordinary(key);
    if (ordinary.cache[key]) return requireSupplied(key, undefined, module);
    const result = sendSync("load", resolution);
    if (result?.format === "commonjs" || result?.format === "json") {
      return requireSupplied(key, result.source, module, result.format);
    }
    return ordinary(key);
  }
  require.resolve = name => graph.filename(resolve(name, false).url);
  require.main = ordinary.main;
  return require;
}

function register(specifier, parentURL, options) {
  const transfers = require("internal/worker_clone").transferItems(options.transferList);
  sendSync("register", { specifier, parentURL, data: options.data }, transfers);
  graph.install(dispatch);
  internal.hookRequire = hookRequire;
  internal.hookResolveSync = (specifier, parent) => {
    try {
      return sendSync("resolve", { specifier, parentURL: graph.toUrl(parent), importAttributes: {} }).url;
    } catch (error) {
      // import.meta.resolve can return the URL of a file that doesn't exist yet.
      if ((error?.code === "ERR_MODULE_NOT_FOUND" || error?.code === "ERR_UNSUPPORTED_DIR_IMPORT") && error.url) {
        return error.url;
      }
      throw error;
    }
  };
}

module.exports = { register };
