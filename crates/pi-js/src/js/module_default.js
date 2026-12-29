// The last resolve and load steps in a module.register hook chain.
const { codeError, validate } = require("internal/errors");
const { fileURLToPath, pathToFileURL } = require("url");
const path = require("path");
const formats = { ".mjs": "module", ".mts": "module", ".cjs": "commonjs", ".cts": "commonjs", ".json": "json" };

function fileFormat(key) {
  const ext = path.extname(key);
  if (ext === ".mts") return "module-typescript";
  if (ext === ".cts") return "commonjs-typescript";
  if (ext !== ".js" && ext !== ".ts") return formats[ext];
  const type = path.isAbsolute(key) ? native.modules.packageType(key) : undefined;
  const kind = type === "commonjs" || type === "module" ? type : undefined;
  return ext === ".js" ? kind : kind && kind + "-typescript";
}

function resolve(specifier, { parentURL }, meta = false, sync = false) {
  const parent = parentURL?.startsWith("file:") ? fileURLToPath(parentURL) : undefined;
  const relative = /^\.{1,2}(?:\/|$)/.test(specifier);
  let target;
  if (path.isAbsolute(specifier)) {
    target = process.platform === "win32" ? pathToFileURL(specifier) : new URL(specifier, "file:///");
  } else if (relative && parentURL) {
    try {
      target = new URL(specifier, parentURL);
    } catch (cause) {
      if (cause.code !== "ERR_INVALID_URL") throw cause;
      const error = codeError(TypeError, "ERR_UNSUPPORTED_RESOLVE_REQUEST",
        `Failed to resolve module specifier "${specifier}" from "${parentURL}": Invalid relative URL or base scheme is not hierarchical.`);
      error.cause = cause;
      throw error;
    }
  } else if (URL.canParse(specifier)) {
    target = new URL(specifier);
  }
  if (target?.protocol === "node:") return { url: target.href, format: "builtin" };
  if (target && target.protocol !== "file:" && specifier !== "pi:host") {
    return { url: target.href };
  }

  if (target?.protocol === "file:" && /%2f|%5c/i.test(target.pathname)) {
    const from = parent ?? parentURL;
    throw codeError(TypeError, "ERR_INVALID_MODULE_SPECIFIER",
      `Invalid module "${target.pathname}" must not include encoded "/" or "\\" characters` +
      (from ? ` imported from ${from}` : ""));
  }
  const filename = target?.protocol === "file:" ? fileURLToPath(target) : undefined;
  let resolved;
  try {
    resolved = native.modules.resolve(filename ?? specifier, parent, "import");
  } catch (error) {
    if (error.code !== "ERR_MODULE_NOT_FOUND" || !parent) throw error;
    if (filename) {
      error.url = target.href;
      error.message = `Cannot find module '${filename}' imported from ${parent}`;
    } else if (!error.url) {
      const name = specifier.split("/").slice(0, specifier.startsWith("@") ? 2 : 1).join("/");
      error.message = `Cannot find package '${name}' imported from ${parent}`;
    }
    throw error;
  }
  if (resolved.kind === "builtin") return { url: resolved.key, format: "builtin" };
  if (resolved.kind === "virtual") return { url: "pi:virtual/" + encodeURIComponent(resolved.key) };
  // Extension and index probes are for loading files, not for import.meta.resolve.
  if (meta && filename && resolved.key !== filename &&
      !require("fs").statSync(filename, { throwIfNoEntry: false })?.isFile()) {
    const error = codeError(Error, "ERR_MODULE_NOT_FOUND", `Cannot find module '${filename}' imported from ${parent}`);
    error.url = target.href;
    throw error;
  }
  const url = pathToFileURL(resolved.key);
  if (target) {
    url.search = target.search;
    url.hash = target.hash;
  }
  const format = sync ? fileFormat(resolved.key) ?? null : formats[path.extname(resolved.key)];
  return { url: url.href, format };
}

function validateAttributes(url, format, attributes) {
  function unsupported(name) {
    throw codeError(TypeError, "ERR_IMPORT_ATTRIBUTE_UNSUPPORTED",
      `Import attribute "${name}" with value "${attributes[name]}" is not supported in ${url}`);
  }
  for (const name of Object.keys(attributes)) {
    if (name !== "type") unsupported(name);
  }
  if (!Object.hasOwn(attributes, "type")) {
    if (format === "json") throw codeError(TypeError, "ERR_IMPORT_ATTRIBUTE_MISSING",
      `Module "${url}" needs an import attribute of "type: json"`);
    return;
  }
  validate.string(attributes.type, "type");
  if (attributes.type !== "json") unsupported("type");
  if (format !== "json") throw codeError(TypeError, "ERR_IMPORT_ATTRIBUTE_TYPE_INCOMPATIBLE",
    `Module "${url}" is not of type "json"`);
}

function load(url, { format, importAttributes = {} }, sync = false) {
  let source = null;
  if (url.startsWith("node:") || url === "pi:host") {
    format = "builtin";
  } else if (url.startsWith("pi:virtual/")) {
    format = "virtual";
  } else if (url.startsWith("data:")) {
    const comma = url.indexOf(",");
    const type = url.slice(5, comma);
    const text = decodeURIComponent(url.slice(comma + 1).split("#", 1)[0]);
    source = type.endsWith(";base64") ? Buffer.from(text, "base64") : Buffer.from(text);
    format ??= type.startsWith("application/json") ? "json" : "module";
  } else if (url.startsWith("file:")) {
    const key = fileURLToPath(url);
    const registered = native.modules.registeredSource(key);
    const finish = source => {
      if (format == null) {
        format = formats[path.extname(key)] ?? native.modules.detectFormat(key, source.toString());
        if (sync && key.endsWith(".ts")) format += "-typescript";
      }
      // pi also accepts local JSON imports without attributes on its native loader.
      const implicitJson = sync && format === "json" && key.endsWith(".json") && !Object.keys(importAttributes).length;
      if (!implicitJson) validateAttributes(url, format, importAttributes);
      return { format, source: !sync && format === "commonjs" ? null : source, responseURL: url };
    };
    if (registered != null) return finish(Buffer.from(registered));
    if (sync) return finish(require("fs").readFileSync(key));
    return require("fs/promises").readFile(key).then(finish);
  } else {
    throw codeError(Error, "ERR_UNSUPPORTED_ESM_URL_SCHEME",
      `Only URLs with a scheme in: file, data, and node are supported by the default ESM loader. Received protocol '${new URL(url).protocol}'`);
  }
  validateAttributes(url, format, importAttributes);
  return { format, source, responseURL: url };
}

function requireFormat(url) {
  if (url.startsWith("node:") || url === "pi:host") return "builtin";
  const key = url.startsWith("file:") ? fileURLToPath(url) : url;
  return fileFormat(key) ?? (key.endsWith(".ts") ? "typescript" : undefined);
}

function requireSource(url, { format }) {
  if (format === "builtin" || format === "addon") return { format, source: null };
  const key = url.startsWith("file:") ? fileURLToPath(url) : url;
  const source = native.modules.registeredSource(key) ?? require("fs").readFileSync(key, "utf8");
  return { format, source };
}

module.exports = { resolve, load, requireFormat, requireSource };
