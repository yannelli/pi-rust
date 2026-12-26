// The internal loader thread runs the hook chain. The importer evaluates the modules.
const { codeError, describe, validate } = require("internal/errors");
const graph = require("internal/module_graph");
const defaults = require("internal/module_default");
const hooks = [];

function invalidReturn(expected, name, property, value) {
  return codeError(TypeError, "ERR_INVALID_RETURN_PROPERTY_VALUE",
    `Expected ${expected} to be returned for the "${property}" from the "${name}" hook but got ${describe(value)}.`);
}

async function chain(name, first, context, meta = false) {
  let finished = false;
  let identifier;
  const nextName = name === "resolve" ? "nextResolve" : "nextLoad";

  async function invoke(index, value, changes) {
    while (index >= 0 && typeof hooks[index][name] !== "function") index--;
    const entry = hooks[index] ?? defaults;
    const label = identifier = `${entry.specifier ?? "node:internal/modules/esm/hooks"} '${name}'`;
    const caller = `${label} hook's ${nextName}()`;
    if (name === "resolve") validate.string(value, caller + " specifier");
    else if (typeof value !== "string" || !URL.canParse(value)) {
      throw codeError(TypeError, "ERR_INVALID_ARG_TYPE", `The "${caller} url" argument must be a URL string. Received ${describe(value)}`);
    }
    if (changes) {
      validate.object(changes, caller + " context");
      Object.assign(context, changes);
    }
    if (index < 0) finished = true;
    const hook = entry[name];
    const result = index < 0
      ? await hook(value, context, meta)
      : await hook(value, context, (arg, options) => invoke(index - 1, arg, options));
    if (result === null || typeof result !== "object") {
      throw codeError(TypeError, "ERR_INVALID_RETURN_VALUE",
        `Expected an object to be returned from the "${caller}" function but got ${describe(result)}.`);
    }
    if (result.shortCircuit === true) finished = true;
    return result;
  }

  const result = await invoke(hooks.length - 1, first);
  if (!finished) {
    throw codeError(Error, "ERR_LOADER_CHAIN_INCOMPLETE", `"${identifier}" did not call the next hook in its chain and did not explicitly signal a short circuit. If this is intentional, include \`shortCircuit: true\` in the hook's return.`);
  }
  return { identifier, result };
}

async function resolve({ specifier, parentURL, importAttributes, meta }) {
  const conditions = ["node", "import", "module-sync", "node-addons"];
  const { result, identifier } = await chain("resolve", specifier, { conditions, importAttributes, parentURL }, meta);
  const { format, url } = result;
  if (typeof url !== "string" || !URL.canParse(url)) throw invalidReturn("a URL string", identifier, "url", url);
  const attributes = "importAttributes" in result ? result.importAttributes : result.importAssertions;
  if (attributes != null && typeof attributes !== "object") {
    throw invalidReturn("an object", identifier, "importAttributes", attributes);
  }
  if (format != null && typeof format !== "string") throw invalidReturn("a string", identifier, "format", format);
  return { url, format, importAttributes: attributes ?? importAttributes };
}

async function load({ url, format, importAttributes }) {
  const { result, identifier } = await chain("load", url, { format, importAttributes });
  const { format: loaded, responseURL = url } = result;
  if (typeof responseURL !== "string" || URL.parse(responseURL)?.href !== responseURL) {
    throw invalidReturn("undefined or a fully resolved URL string", identifier, "responseURL", responseURL);
  }
  if (loaded != null && typeof loaded !== "string") throw invalidReturn("a string", identifier, "format", loaded);
  let source = result.source;
  if (source != null && typeof source !== "string") {
    if (ArrayBuffer.isView(source) || source instanceof ArrayBuffer || source instanceof SharedArrayBuffer) {
      source = new TextDecoder().decode(source);
    } else {
      throw invalidReturn("a string, an ArrayBuffer, or a TypedArray", identifier, "source", source);
    }
  }
  if (loaded === "virtual" && url.startsWith("pi:virtual/")) return undefined;
  if (!["module", "commonjs", "json", "builtin", "module-typescript", "commonjs-typescript"].includes(loaded)) {
    throw codeError(RangeError, "ERR_UNKNOWN_MODULE_FORMAT", `Unknown module format: ${loaded} for URL ${url}`);
  }
  if (source == null && loaded !== "builtin" && loaded !== "commonjs") {
    throw invalidReturn("string, array buffer, or typed array", "load", "source", source);
  }
  return { format: loaded, source: source ?? undefined };
}

async function dispatch(method, args) {
  if (method === "resolve") return resolve(args);
  if (method === "load") return load(args);
  const { specifier, parentURL, data } = args;
  const namespace = await graph.importWithHooks(specifier, parentURL);
  if (typeof namespace.initialize === "function") await namespace.initialize(data);
  hooks.push({ specifier, resolve: namespace.resolve, load: namespace.load });
}

function start(channel) {
  graph.install(dispatch);
  channel.on("message", async ({ id, reply, method, args }) => {
    const port = reply ?? channel;
    try {
      const value = await dispatch(method, args);
      port.postMessage({ id, ok: true, value });
    } catch (error) {
      try {
        // Structured clone omits custom Error properties such as Node's code.
        const fields = {};
        if (error instanceof Error) {
          for (const name of ["name", "code", "url", "path", "syscall", "errno", "input", "base"]) {
            const descriptor = Object.getOwnPropertyDescriptor(error, name);
            if (descriptor && "value" in descriptor) fields[name] = descriptor;
          }
        }
        port.postMessage({ id, ok: false, error, fields: error instanceof Error ? fields : undefined });
      } catch (cloneError) {
        port.postMessage({ id, ok: false, error: cloneError });
      }
    } finally {
      reply?.close();
    }
  });
}

module.exports = { start };
