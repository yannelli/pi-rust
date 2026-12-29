// Synchronous hooks run in the importing realm, outside any module.register worker.
const { codeError, describe, invalidArgValue, validate } = require("internal/errors");
const graph = require("internal/module_graph");
const defaults = require("internal/module_default");
const chains = { resolve: [], load: [] };
const importConditions = ["node", "import", "module-sync", "node-addons"];
const requireConditions = ["require", "node", "node-addons", "module-sync"];

class ModuleHooks {
  constructor(resolve, load) {
    this.resolve = resolve;
    this.load = load;
    Object.freeze(this);
    if (resolve) chains.resolve.push(this);
    if (load) chains.load.push(this);
  }

  deregister() {
    for (const chain of [chains.resolve, chains.load]) {
      const index = chain.indexOf(this);
      if (index !== -1) chain.splice(index, 1);
    }
    if (!chains.resolve.length && !chains.load.length) {
      internal.syncRequire = undefined;
      graph.deactivate();
    }
  }
}

function registerHooks({ resolve, load }) {
  if (resolve) validate.function(resolve, "hooks.resolve");
  if (load) validate.function(load, "hooks.load");
  if (resolve || load) {
    graph.install();
    internal.syncHooks = { dispatch, chains };
    internal.syncRequire = requireWithHooks;
  }
  return new ModuleHooks(resolve, load);
}

function invalid(name, property, expected, value) {
  throw codeError(TypeError, "ERR_INVALID_RETURN_PROPERTY_VALUE",
    `Expected ${expected} to be returned for the "${property}" from the "${name}" hook but got ${describe(value)}.`);
}

function checkResolve({ url, format, importAttributes }) {
  if (typeof url !== "string") invalid("resolve", "url", "a URL string", url);
  if (format && typeof format !== "string") invalid("resolve", "format", "a string", format);
  if (importAttributes && typeof importAttributes !== "object") {
    invalid("resolve", "importAttributes", "an object", importAttributes);
  }
  return { __proto__: null, url, format, importAttributes };
}

function checkLoad(url, result, worker) {
  const { format, source } = result;
  if (!url.startsWith("node:") && url !== "pi:host" && !url.startsWith("pi:virtual/") &&
      !(worker && format === "commonjs" && source == null) && format !== "addon" &&
      typeof source !== "string" && !ArrayBuffer.isView(source) &&
      !(source instanceof ArrayBuffer) && !(source instanceof SharedArrayBuffer)) {
    invalid("load", "source", "a string, an ArrayBuffer, or a TypedArray", source);
  }
  if (format !== undefined && typeof format !== "string") invalid("load", "format", "a string", format);
  return result;
}

function run(name, value, context, fallback, worker = false) {
  // Each call sees a stable chain, even when a hook removes itself or calls next twice.
  if (!chains[name].length) return fallback(value, context);
  const hooks = chains[name].slice();
  function invoke(index, arg, changes) {
    if (changes && changes !== context) Object.assign(context, changes);
    let delegated = index < 0;
    const next = (value, options) => {
      delegated = true;
      return invoke(index - 1, value, options);
    };
    const hook = hooks[index]?.[name];
    const result = hook ? hook(arg, context, next) : fallback(arg, context);
    if (!delegated && !result.shortCircuit) invalid(name, "shortCircuit", "true", result.shortCircuit);
    return name === "resolve" ? checkResolve(result) : checkLoad(arg, result, worker);
  }
  return invoke(hooks.length - 1, value);
}

function decode(url, result, requireKey) {
  let { format, source } = result;
  if (format === "virtual" && url.startsWith("pi:virtual/")) return undefined;
  if (source != null && typeof source !== "string") source = new TextDecoder().decode(source);
  // Node exposes the package format to hooks before inspecting the final source.
  if (requireKey && (format === undefined || format === "typescript")) {
    format = native.modules.detectFormat(requireKey, source);
  }
  if (format === "module-typescript") format = "module";
  if (format === "commonjs-typescript") format = "commonjs";
  if (!["module", "commonjs", "json", "builtin"].includes(format)) {
    if (!requireKey) {
      throw codeError(RangeError, "ERR_UNKNOWN_MODULE_FORMAT", `Unknown module format: ${format} for URL ${url}`);
    }
    format = "commonjs";
  }
  return { format, source };
}

function dispatch(name, args, worker) {
  const { importAttributes } = args;
  const conditions = importConditions.slice();
  if (name === "resolve") {
    const { parentURL, specifier, meta } = args;
    const result = run(name, specifier, { parentURL, importAttributes, conditions }, (specifier, ctx) =>
      worker ? worker(name, { specifier, parentURL: ctx.parentURL, importAttributes: ctx.importAttributes, meta })
        : defaults.resolve(specifier, ctx, meta, true));
    result.importAttributes ??= importAttributes;
    return result;
  }
  const { url, format } = args;
  const result = run(name, url, { format, importAttributes, conditions }, (url, ctx) =>
    worker ? worker(name, { url, format: ctx.format, importAttributes: ctx.importAttributes }) ?? { format: "virtual" }
      : defaults.load(url, ctx, true), !!worker);
  return decode(url, result);
}

function requireWithHooks(id, parent, loader) {
  const context = { parentURL: graph.toUrl(parent?.filename), importAttributes: undefined, conditions: requireConditions.slice() };
  const resolution = run("resolve", id, context, name => {
    if (!Array.isArray(context.conditions)) {
      throw invalidArgValue("context.conditions", context.conditions, "expected an array");
    }
    const { key, kind } = loader.resolve(name, parent?.filename);
    return { url: kind === "virtual" ? "pi:virtual/" + encodeURIComponent(key) : graph.toUrl(key) };
  });
  const { url } = resolution;
  const key = graph.filename(url);
  if (url.startsWith("pi:virtual/")) return loader.virtual(key);
  if (loader.cache[key] || (url.startsWith("file:") && loader.customHandler(key))) return loader.file(key, parent);
  const format = resolution.format ?? defaults.requireFormat(url);
  const loadContext = { format, importAttributes: undefined, conditions: requireConditions.slice() };
  const result = run("load", url, loadContext, defaults.requireSource);
  if (result.format === "addon") return loader.file(key, parent);
  const loaded = decode(url, result, key);
  if (loaded.format === "builtin") return loader.builtin(key);
  if (loaded.format === "module") {
    return graph.requireModule(key, loaded, dispatch, () => loader.esm(key, parent?.filename));
  }
  return loader.supplied(key, loaded.source, parent, loaded.format, true);
}

module.exports = { registerHooks };
