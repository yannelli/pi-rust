// Bootstrap: the CommonJS loader, ES module facades, and lazily loaded Node and web globals.
(function bootstrap(native, config) {
  "use strict";
  const internal = Object.create(null);
  native.modules.installImportHook = globalThis.__pi_install_import_hook;
  delete globalThis.__pi_install_import_hook;
  internal.config = config;
  // ICU reads the locale before an extension can change process.env.
  internal.localeEnv = { LC_ALL: config.env.LC_ALL, LC_MESSAGES: config.env.LC_MESSAGES, LANG: config.env.LANG };
  Object.defineProperty(globalThis, "__pi_internal", { value: internal, enumerable: false, configurable: false, writable: false });

  // QuickJS scopes promise jobs. Host callbacks restore the frame they captured.
  const asyncContext = native.asyncContext;
  const promiseThen = Promise.prototype.then;
  let contextUsed = false;
  internal.asyncContext = asyncContext;
  internal.promiseThen = promiseThen;
  internal.enableAsyncContext = () => {
    if (contextUsed) return;
    asyncContext.enable(asyncContext.set);
    contextUsed = true;
  };
  const thrownFrames = new WeakMap();
  internal.thrownFrame = (error) => thrownFrames.get(error);
  function runInFrame(frame, fn, self, args) {
    const previous = asyncContext.get();
    asyncContext.set(frame);
    try {
      return Reflect.apply(fn, self, args);
    } catch (error) {
      if (error !== null && typeof error === "object" && !thrownFrames.has(error)) thrownFrames.set(error, frame);
      throw error;
    } finally {
      asyncContext.set(previous);
    }
  }
  internal.runInFrame = runInFrame;
  function bindFrame(fn, frame) {
    return function bound(...args) {
      return runInFrame(frame, fn, this, args);
    };
  }
  internal.bindContext = function bindContext(fn) {
    if (!contextUsed || typeof fn !== "function") return fn;
    const frame = asyncContext.get();
    return frame === undefined ? fn : bindFrame(fn, frame);
  };
  // The source rewrite handles explicit awaits, not the implicit await of iterator.next().
  internal.captureForAwait = function captureForAwait() {
    const frame = contextUsed ? asyncContext.get() : undefined;
    return frame === undefined ? undefined : () => asyncContext.set(frame);
  };
  class AwaitResult {
    constructor(frame, ok, value) {
      this.frame = frame;
      this.ok = ok;
      this.value = value;
    }
  }
  function awaitWrap(value) {
    const frame = contextUsed ? asyncContext.get() : undefined;
    if (frame === undefined) return value;
    if (value === null || (typeof value !== "object" && typeof value !== "function") || typeof value.then !== "function") {
      return new AwaitResult(frame, true, value);
    }
    return promiseThen.call(Promise.resolve(value), (v) => new AwaitResult(frame, true, v), (e) => new AwaitResult(frame, false, e));
  }
  function awaitUnwrap(result) {
    if (!(result instanceof AwaitResult)) return result;
    asyncContext.set(result.frame);
    if (!result.ok) throw result.value;
    return result.value;
  }
  Object.defineProperty(globalThis, "__pi_aw", { value: awaitWrap });
  Object.defineProperty(globalThis, "__pi_au", { value: awaitUnwrap });
  if (typeof globalThis.queueMicrotask === "function") {
    const queue = globalThis.queueMicrotask;
    Object.defineProperty(globalThis, "queueMicrotask", {
      value: function queueMicrotask(callback) {
        return queue(internal.bindContext(callback));
      },
      writable: true,
      configurable: true,
    });
  }

  const builtinCache = new Map();
  function loadBuiltin(name) {
    if (name.startsWith("node:")) name = name.slice(5);
    const cached = builtinCache.get(name);
    if (cached) return cached.exports;
    const factory = native.builtins.compile(name);
    const module = { exports: {}, id: name.includes(":") ? name : "node:" + name };
    builtinCache.set(name, module);
    try {
      factory.call(module.exports, module, module.exports, loadBuiltin, native, internal);
    } catch (error) {
      builtinCache.delete(name);
      throw error;
    }
    return module.exports;
  }
  internal.builtin = loadBuiltin;
  // Node's internal/util customPromisifyArgs: names util.promisify gives a callback's values.
  internal.customPromisifyArgs = Symbol("customPromisifyArgs");

  internal.bytesToLatin1 = function bytesToLatin1(value) {
    let view;
    if (value instanceof Uint8Array) view = value;
    else if (ArrayBuffer.isView(value)) view = new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
    else if (value instanceof ArrayBuffer) view = new Uint8Array(value);
    else if (typeof SharedArrayBuffer !== "undefined" && value instanceof SharedArrayBuffer) view = new Uint8Array(value);
    else return undefined;
    let out = "";
    for (let i = 0; i < view.length; i += 8192) out += String.fromCharCode.apply(null, view.subarray(i, i + 8192));
    return out;
  };

  internal.unsupported = function unsupported(api) {
    const error = new Error(api + " is not supported in pi-rust");
    error.code = "ERR_PI_UNSUPPORTED";
    return error;
  };

  // CommonJS modules.
  const path = loadBuiltin("path");
  const moduleCache = Object.create(null);
  let mainModule;

  function nodeModulePaths(from) {
    const paths = [];
    let dir = path.resolve(from);
    for (;;) {
      if (path.basename(dir) !== "node_modules") paths.push(path.join(dir, "node_modules"));
      const parent = path.dirname(dir);
      if (parent === dir) break;
      dir = parent;
    }
    return paths;
  }

  class Module {
    constructor(id = "", parent = null) {
      this.id = id;
      this.path = path.dirname(id);
      this.exports = {};
      this.filename = null;
      this.loaded = false;
      this.children = [];
      this.paths = nodeModulePaths(this.path);
      this.parent = parent;
      if (parent) parent.children.push(this);
    }
    require(id) {
      return requireFrom(id, this);
    }
  }

  function makeRequire(module) {
    const require = function require(id) {
      if (typeof id !== "string" || id === "") throw new TypeError("The \"id\" argument must be a non-empty string");
      return requireFrom(id, module);
    };
    require.resolve = function resolve(request) {
      const resolved = native.modules.resolve(request, module.filename, "require");
      return resolved.kind === "file" ? resolved.key : request;
    };
    require.resolve.paths = (request) => (isBuiltin(request) ? null : module.paths);
    require.main = mainModule;
    require.cache = moduleCache;
    require.extensions = Module._extensions;
    return require;
  }

  const requireLoader = {
    resolve: resolveRequest, file: requireFile, cache: moduleCache, supplied: requireSupplied,
    builtin: loadBuiltin, virtual: virtualValue, esm: requireEsm, customHandler,
  };
  function requireFrom(id, parent) {
    if (internal.syncRequire) return internal.syncRequire(id, parent, requireLoader);
    const resolved = resolveRequest(id, parent ? parent.filename : null);
    if (resolved.kind === "builtin") return loadBuiltin(resolved.key);
    if (resolved.kind === "virtual") return virtualValue(resolved.key);
    return requireFile(resolved.key, parent);
  }

  // Extensions added to require.extensions also resolve extensionless relative requests.
  function resolveRequest(id, parentFile) {
    try {
      return native.modules.resolve(id, parentFile, "require");
    } catch (error) {
      if (!/^\.{0,2}[\\/]|^[A-Za-z]:[\\/]/.test(id) && !id.startsWith(".")) throw error;
      for (const ext of Object.keys(Module._extensions)) {
        if (Module._extensions[ext][kBuiltinHandler]) continue;
        try {
          return native.modules.resolve(id + ext, parentFile, "require");
        } catch {}
      }
      throw error;
    }
  }

  function findExtension(filename) {
    const name = path.basename(filename);
    for (let index = name.indexOf(".", 1); index !== -1; index = name.indexOf(".", index + 1)) {
      if (Module._extensions[name.slice(index)]) return name.slice(index);
    }
    return ".js";
  }

  function customHandler(filename) {
    const handler = Module._extensions[findExtension(filename)];
    return typeof handler === "function" && !handler[kBuiltinHandler] ? handler : undefined;
  }

  // An ES module entry point of the `node` command line goes to `loadEsm`, for the loader.
  function requireFile(filename, parent, loadEsm) {
    const cached = moduleCache[filename];
    if (cached) {
      if (parent && !parent.children.includes(cached)) parent.children.push(cached);
      return cached.exports;
    }
    const handler = customHandler(filename);
    if (handler) return requireWith(handler, filename, parent);
    const compiled = native.modules.compile(filename);
    if (compiled.format === "esm") return loadEsm ? loadEsm(filename) : requireEsm(filename, parent?.filename);
    const module = new Module(filename, parent);
    module.filename = filename;
    if (!mainModule && !parent) mainModule = module;
    moduleCache[filename] = module;
    let ok = false;
    try {
      if (compiled.format === "json") {
        try {
          module.exports = JSON.parse(compiled.text.charCodeAt(0) === 0xfeff ? compiled.text.slice(1) : compiled.text);
        } catch (error) {
          error.message = filename + ": " + error.message;
          throw error;
        }
      } else {
        compiled.fn.call(module.exports, module.exports, makeRequire(module), module, filename, module.path);
      }
      ok = true;
    } finally {
      if (!ok) delete moduleCache[filename];
    }
    module.loaded = true;
    return module.exports;
  }

  function requireWith(handler, filename, parent) {
    const module = new Module(filename, parent);
    module.filename = filename;
    if (!mainModule && !parent) mainModule = module;
    moduleCache[filename] = module;
    let ok = false;
    try {
      handler(module, filename);
      ok = true;
    } finally {
      if (!ok) delete moduleCache[filename];
    }
    module.loaded = true;
    return module.exports;
  }

  // The built-in handlers, also callable from user handlers that wrap them.
  const kBuiltinHandler = Symbol("builtinHandler");
  function builtinHandler(module, filename) {
    const compiled = native.modules.compile(filename);
    if (compiled.format === "esm") module.exports = requireEsm(filename, module.parent?.filename);
    else if (compiled.format === "json") module.exports = JSON.parse(compiled.text.charCodeAt(0) === 0xfeff ? compiled.text.slice(1) : compiled.text);
    else compiled.fn.call(module.exports, module.exports, makeRequire(module), module, filename, module.path);
  }
  builtinHandler[kBuiltinHandler] = true;
  function compileCommonJs(module, content, filename, require) {
    const compiled = native.modules.compile(filename, String(content));
    if (compiled.format !== "cjs") {
      throw Object.assign(new Error(`require() of ES Module ${filename} not supported.`), { code: "ERR_REQUIRE_ESM" });
    }
    return compiled.fn.call(module.exports, module.exports, require, module, filename, path.dirname(filename));
  }
  Module.prototype._compile = function _compile(content, filename) {
    return compileCommonJs(this, content, filename, makeRequire(this));
  };

  // How many require() calls of ES modules are loading or running theirs, during which an
  // import of a CommonJS file that is still running fails, as in Node.
  let requiringEsm = 0;
  function requireEsm(key, parentFilename) {
    requiringEsm++;
    try {
      return esmForRequire(native.modules.requireSync(key, parentFilename));
    } finally {
      requiringEsm--;
    }
  }

  // What require() of an ES module returns, as Node's populateCJSExportsFromESM: the export
  // named "module.exports", the namespace, or for a default export a facade that adds
  // `__esModule: true` for Babel-style interop.
  const esmWrappers = new WeakMap();
  function esmForRequire(namespace) {
    if (Object.hasOwn(namespace, "module.exports")) return namespace["module.exports"];
    if (!Object.hasOwn(namespace, "default") || Object.hasOwn(namespace, "__esModule")) return namespace;
    let wrapped = esmWrappers.get(namespace);
    if (!wrapped) {
      wrapped = Object.create(null);
      const names = Reflect.ownKeys(namespace).filter((key) => typeof key === "string");
      for (const key of [...names, "__esModule"].sort()) {
        const value = key === "__esModule" ? { value: true } : { get: () => namespace[key] };
        Object.defineProperty(wrapped, key, { enumerable: true, ...value });
      }
      Object.defineProperty(wrapped, Symbol.toStringTag, { value: "Module" });
      Object.preventExtensions(wrapped);
      esmWrappers.set(namespace, wrapped);
    }
    return wrapped;
  }

  const virtualValues = new Map();
  function virtualValue(key) {
    if (virtualValues.has(key)) return virtualValues.get(key);
    const result = native.modules.virtualValue(key);
    const value = result.source ? requireEsm(key) : result.value;
    virtualValues.set(key, value);
    return value;
  }

  function isBuiltin(request) {
    if (request.startsWith("node:")) return builtinNames(true).includes(request.slice(5));
    return builtinNames().includes(request);
  }
  let builtinList;
  let prefixedList;
  // Modules such as node:sqlite and node:test load only with the prefix, so they are listed
  // only for prefixed names.
  function builtinNames(prefixed) {
    if (!builtinList) {
      const prefixOnly = native.builtins.prefixOnly();
      prefixedList = native.builtins.list();
      builtinList = prefixedList.filter((name) => !prefixOnly.includes(name));
    }
    return prefixed ? prefixedList : builtinList;
  }

  function createRequire(filename) {
    if (filename && typeof filename === "object" && typeof filename.href === "string") filename = filename.href;
    if (typeof filename !== "string") throw new TypeError("createRequire expects a path or file URL");
    if (filename.startsWith("file:")) filename = loadBuiltin("url").fileURLToPath(filename);
    const module = new Module(filename, null);
    module.filename = filename;
    module.loaded = true;
    return makeRequire(module);
  }

  Module._cache = moduleCache;
  Module._extensions = Object.create(null);
  for (const ext of [".js", ".json", ".cjs", ".mjs", ".ts", ".tsx", ".mts", ".cts", ".jsx"]) {
    Module._extensions[ext] = builtinHandler;
  }
  Module._extensions[".node"] = function loadAddon() {
    throw internal.unsupported("process.dlopen");
  };
  Module.createRequire = createRequire;
  Module.isBuiltin = isBuiltin;
  Module.Module = Module;
  Module.wrap = (script) => "(function (exports, require, module, __filename, __dirname) { " + script + "\n});";
  Module._nodeModulePaths = nodeModulePaths;
  Module._resolveFilename = (request, parent) => makeRequire(parent || new Module(config.cwd + "/[eval]")).resolve(request);
  Module._load = (request, parent) => requireFrom(request, parent || null);
  Object.defineProperty(Module, "builtinModules", { enumerable: true, get: () => builtinNames().slice() });
  internal.Module = Module;
  internal.createRequire = createRequire;
  internal.requireFile = requireFile;

  internal.resolveUrl = function resolveUrl(specifier, parentPath) {
    const name = String(specifier);
    try {
      const parentURL = path.isAbsolute(parentPath) ? loadBuiltin("url").pathToFileURL(parentPath).href : parentPath;
      const url = internal.hookResolveSync
        ? internal.hookResolveSync(name, parentURL)
        : loadBuiltin("internal/module_default").resolve(name, { parentURL }, true).url;
      return url.startsWith("pi:virtual/") ? decodeURIComponent(url.slice(11)) : url;
    } catch (error) {
      // import.meta.resolve returns the URL even when a file can't be imported.
      if ((error?.code === "ERR_MODULE_NOT_FOUND" || error?.code === "ERR_UNSUPPORTED_DIR_IMPORT") && error.url) {
        return error.url;
      }
      throw error;
    }
  };

  // Facades re-export an object's keys so ES modules can import built-ins, JSON, and values.
  const facades = new Map();
  internal.facade = (key) => facades.get(key);
  const IDENTIFIER = /^[A-Za-z_$][\w$]*$/;
  const RESERVED = new Set(("break case catch class const continue debugger default delete do else enum export extends " +
    "false finally for function if import in instanceof new null return super switch this throw true try typeof var " +
    "void while with yield let static implements interface package private protected public await arguments eval __m").split(" "));
  function facadeSource(key, value) {
    facades.set(key, value);
    let source = "const __m = globalThis.__pi_internal.facade(" + JSON.stringify(key) + ");\nexport default __m;\n";
    if (value !== null && (typeof value === "object" || typeof value === "function")) {
      const names = Object.keys(value).filter((name) => IDENTIFIER.test(name) && !RESERVED.has(name) && name !== "__esModule");
      if (names.length) source += "export const { " + names.join(", ") + " } = __m;\n";
    }
    return source;
  }
  internal.builtinFacade = (name) => facadeSource(name.includes(":") ? name : "node:" + name, loadBuiltin(name));
  internal.virtualFacade = (key) => facadeSource(key, virtualValue(key));
  internal.valueFacade = (key, value, type) => facadeSource(type == null ? key : JSON.stringify([key, type]), value);

  // A CommonJS file imported as an ES module, as Node's createCJSModuleWrap: the exports are the
  // names a scan of the file and of the CommonJS files it re-exports finds, and the file runs when
  // the module is evaluated. `scanned` is the file's own scan when the loader has it.
  const cjsNames = new Map();
  function cjsExportNames(filename, source, scanned) {
    let names = cjsNames.get(filename);
    if (names) return names;
    const scan = scanned ?? native.modules.cjsExports(filename, source);
    names = new Set(scan ? scan.exports : []);
    // Set before the re-exports, which may lead back here.
    cjsNames.set(filename, names);
    for (const specifier of scan ? scan.reexports : []) {
      let resolved;
      try {
        resolved = native.modules.resolve(specifier, filename, "require");
      } catch {
        continue; // as Node: a re-export that does not resolve adds no names
      }
      if (resolved.kind !== "file") continue;
      for (const name of cjsExportNames(resolved.key)) names.add(name);
    }
    return names;
  }
  // The value of each export; also of each own enumerable name the scan missed, which Node
  // leaves out, so that these import as they do with jiti and as require() sees them.
  function cjsBindings(exports, names) {
    const bindings = Object.create(null);
    // As Node: an export whose getter throws is undefined.
    const read = (name) => {
      try {
        return exports[name];
      } catch {
        return undefined;
      }
    };
    const isObject = exports !== null && (typeof exports === "object" || typeof exports === "function");
    if (isObject) {
      for (const name of Object.keys(exports)) bindings[name] = read(name);
      for (const name of names) if (!(name in bindings) && Object.hasOwn(exports, name)) bindings[name] = read(name);
    }
    bindings.default = isObject && read("__esModule") ? read("default") : exports;
    bindings["module.exports"] = exports;
    return bindings;
  }
  // A nullish CommonJS load result uses the regular require path. Supplied
  // source gets the ESM loader's require, including for nested CommonJS files.
  function requireSupplied(filename, source, parent, format, synchronous = false) {
    if (source === undefined || moduleCache[filename]) return requireFile(filename, parent);
    return requireWith((module, file) => {
      if (format === "json") {
        module.exports = JSON.parse(source.charCodeAt(0) === 0xfeff ? source.slice(1) : source);
        return;
      }
      if (synchronous || !internal.hookRequire) return module._compile(source, file);
      const require = internal.hookRequire(module, makeRequire(module), requireSupplied);
      compileCommonJs(module, source, file, require);
    }, filename, parent);
  }

  // `specifier` and `importer` name the import that loads the file, when the loader knows it.
  internal.cjsModule = (filename, source, scanned, specifier, importer) => {
    const running = moduleCache[filename];
    if (requiringEsm && running && !running.loaded) {
      const from = importer ? ` (from ${importer})` : "";
      const message = `Cannot import CommonJS Module ${specifier ?? filename} in a cycle.${from}`;
      throw Object.assign(new Error(message), { code: "ERR_REQUIRE_CYCLE_MODULE" });
    }
    const names = new Set(cjsExportNames(filename, source, scanned));
    names.add("default");
    names.add("module.exports");
    const evaluate = () => {
      const exports = requireSupplied(filename, source, null);
      return cjsBindings(exports, names);
    };
    return { names: [...names], evaluate };
  };

  // For the `node` command line (runner.rs).
  internal.resolveMain = (request) => native.modules.resolve(request, null, "require").key;
  internal.moduleNotFound = (message, url) => {
    const error = loadBuiltin("internal/errors").codeError(Error, "ERR_MODULE_NOT_FOUND", message);
    if (url != null) error.url = url;
    return error;
  };
  internal.setupScript = (name) => {
    const module = new Module(name);
    module.filename = path.resolve(name);
    Object.assign(globalThis, {
      module, exports: module.exports, require: makeRequire(module), __filename: name, __dirname: module.path,
    });
  };
  internal.runScript = native.vm.run;

  // Uncaught errors go to process listeners when there are any.
  internal.handleRejectionHandled = (promise) => internal.processRejectionHandled?.(promise);
  internal.handleUncaught = function handleUncaught(kind, error, promise, id, rejectionFrame) {
    try {
      if (builtinCache.has("process")) {
        if (promise !== undefined && contextUsed) {
          const frame = asyncContext.createdIn(promise);
          const domain = internal.rejectionDomain?.(rejectionFrame);
          const store = internal.withoutDomain ? internal.withoutDomain(frame) : frame;
          return runInFrame(store, internal.processUncaught, internal, [kind, error, promise, id, domain]);
        }
        return internal.processUncaught(kind, error, promise, id);
      }
    } catch (failure) {
      if (!internal.workerUncaught) throw failure;
      return internal.workerUncaught(failure, true);
    }
    return internal.workerUncaught ? internal.workerUncaught(error) : false;
  };

  // Globals, loaded on first use.
  function defineLazy(name, load) {
    Object.defineProperty(globalThis, name, {
      configurable: true,
      enumerable: false,
      get() {
        const value = load();
        Object.defineProperty(globalThis, name, { value, writable: true, configurable: true, enumerable: false });
        return value;
      },
      set(value) {
        Object.defineProperty(globalThis, name, { value, writable: true, configurable: true, enumerable: false });
      },
    });
  }
  internal.defineLazy = defineLazy;
  // A WebAssembly.Memory buffer views the engine's memory, which moves when it grows, so like V8 it
  // cannot be detached.
  const nonDetachable = new WeakSet();
  internal.nonDetachable = nonDetachable;
  for (const name of ["transfer", "transferToFixedLength", "transferToImmutable"]) {
    const descriptor = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, name);
    if (!descriptor) continue;
    const original = descriptor.value;
    const method = {
      [name](...args) {
        if (nonDetachable.has(this)) throw new TypeError("ArrayBuffer is not detachable and could not be cloned.");
        return Reflect.apply(original, this, args);
      },
    }[name];
    Object.defineProperty(method, "length", { value: original.length });
    Object.defineProperty(ArrayBuffer.prototype, name, { ...descriptor, value: method });
  }
  // JSON diagnostics derive from V8 (BSD-3-Clause, LICENSE-v8) and count UTF-16 positions.
  // Preserve coercion and reviver exceptions.
  const nativeJsonParse = JSON.parse;
  const jsonMessage = (source) => {
    const length = source.length;
    const code = (at) => (at < length ? source.charCodeAt(at) : -1);
    const isDigit = (c) => c >= 48 && c <= 57;
    const isNumberPart = (c) => isDigit(c) || c === 46 || c === 101 || c === 69 || c === 45 || c === 43;
    const located = (text, at, jsonContext = true) => {
      let line = 1;
      let lineStart = 0;
      for (let i = 0; i < at; i++) {
        if (code(i) === 13 && i < at - 1 && code(i + 1) === 10) i++;
        if (code(i) === 13 || code(i) === 10) [line, lineStart] = [line + 1, i + 1];
      }
      return `${text}${jsonContext ? " in JSON" : ""} at position ${at} (line ${line} column ${at - lineStart + 1})`;
    };
    const unexpected = (at) => {
      const c = code(at);
      if (c < 0) return "Unexpected end of JSON input";
      if (c === 34) return located("Unexpected string", at);
      if (c === 45 || isDigit(c)) return located("Unexpected number", at);
      if (["[object Object]", "undefined", "Infinity", "NaN"].includes(source)) return `"${source}" is not valid JSON`;
      const token = `Unexpected token '${source[at]}', `;
      if (length < 21) return `${token}"${source}" is not valid JSON`;
      if (at < 10) return `${token}"${source.slice(0, at + 10)}"... is not valid JSON`;
      if (at < length - 10) return `${token}..."${source.slice(at - 10, at + 10)}"... is not valid JSON`;
      return `${token}..."${source.slice(at - 10)}" is not valid JSON`;
    };
    let i = 0;
    const skip = () => {
      while (code(i) === 32 || code(i) === 9 || code(i) === 13 || code(i) === 10) i++;
    };
    const string = () => {
      for (i++; ; i++) {
        const c = code(i);
        if (c < 0) return located("Unterminated string", i);
        if (c === 34) return void i++;
        if (c < 32) return located("Bad control character in string literal", i);
        if (c !== 92) continue;
        const escape = code(++i);
        if (escape < 0 || escape > 255) return unexpected(i);
        if (escape === 117) {
          for (let digit = 0; digit < 4; digit++) {
            if (!/[0-9a-fA-F]/.test(source[++i] ?? "")) return located("Bad Unicode escape", i);
          }
        } else if (!'"\\/bfnrt'.includes(source[i])) return located("Bad escaped character", i);
      }
    };
    const digits = () => {
      while (isDigit(code(i))) i++;
    };
    const number = () => {
      const negative = code(i) === 45;
      if (negative) i++;
      if (code(i) === 48) {
        const c = code(++i);
        if (isNumberPart(c) && isDigit(c)) return unexpected(i);
        if (!isNumberPart(c) && !negative) return undefined;
      } else {
        const start = i;
        digits();
        if (i === start) return located("No number after minus sign", i);
        if (!isNumberPart(code(i))) return undefined;
      }
      if (code(i) === 46) {
        if (!isDigit(code(++i))) return located("Unterminated fractional number", i);
        digits();
      }
      if ((code(i) | 32) === 101) {
        if (code(++i) === 45 || code(i) === 43) i++;
        if (!isDigit(code(i))) return located("Exponent part is missing a number", i);
        digits();
      }
      return undefined;
    };
    const literal = (word) => {
      for (let k = 1; k < word.length; k++) {
        if (code(++i) !== word.charCodeAt(k)) return unexpected(i);
      }
      return void i++;
    };
    const member = (missing) => {
      skip();
      if (code(i) !== 34) return located(missing, i);
      const error = string();
      if (error) return error;
      skip();
      if (code(i) !== 58) return located("Expected ':' after property name", i);
      return void i++;
    };
    const open = [];
    for (;;) {
      skip();
      const c = code(i);
      let error;
      if (c === 34) error = string();
      else if (c === 45 || isDigit(c)) error = number();
      else if (c === 116 || c === 102 || c === 110) error = literal(c === 116 ? "true" : c === 102 ? "false" : "null");
      else if (c === 123 || c === 91) {
        i++;
        skip();
        if (code(i) === c + 2) i++;
        else if (c === 91) {
          open.push(c);
          continue;
        } else {
          error = member("Expected property name or '}'");
          if (!error) {
            open.push(c);
            continue;
          }
        }
      } else return unexpected(i);
      if (error) return error;
      for (;;) {
        skip();
        const container = open.at(-1);
        if (container === undefined) {
          return i < length ? located("Unexpected non-whitespace character after JSON", i, false) : undefined;
        }
        if (code(i) === 44) {
          i++;
          if (container === 91) break;
          error = member("Expected double-quoted property name");
          if (error) return error;
          break;
        }
        if (code(i) !== container + 2) {
          const after = container === 91 ? "',' or ']' after array element" : "',' or '}' after property value";
          return located(`Expected ${after}`, i);
        }
        i++;
        open.pop();
      }
    }
  };
  const json = {
    parse(text, reviver) {
      const source = `${text}`;
      let reviverThrew = false;
      const forward = function (...args) {
        try {
          return Reflect.apply(reviver, this, args);
        } catch (error) {
          reviverThrew = true;
          throw error;
        }
      };
      try {
        return typeof reviver === "function" ? nativeJsonParse(source, forward) : nativeJsonParse(source);
      } catch (error) {
        if (!reviverThrew && error instanceof SyntaxError) error.message = jsonMessage(source) ?? error.message;
        throw error;
      }
    },
  };
  Object.defineProperty(JSON, "parse", { value: json.parse, writable: true, configurable: true });
  Object.defineProperty(globalThis, "global", { value: globalThis, writable: true, configurable: true });
  defineLazy("process", () => loadBuiltin("process"));
  defineLazy("console", () => loadBuiltin("console"));
  for (const name of ["setTimeout", "clearTimeout", "setInterval", "clearInterval", "setImmediate", "clearImmediate"]) {
    defineLazy(name, () => loadBuiltin("timers")[name]);
  }
  const lazyGlobals = {
    buffer: ["Buffer", "Blob", "File", "atob", "btoa"],
    url: ["URL", "URLSearchParams"],
    "internal/event_target": ["EventTarget"],
    "internal/web": ["Event", "CustomEvent", "AbortController", "AbortSignal", "DOMException", "TextEncoder", "TextDecoder"],
    "internal/worker_ports": ["MessageChannel", "MessagePort", "BroadcastChannel", "MessageEvent", "structuredClone"],
    "internal/fetch": ["fetch", "Headers", "Request", "Response", "FormData"],
    "stream/web": ["ReadableStream", "ReadableStreamDefaultReader", "ReadableStreamDefaultController", "WritableStream",
      "WritableStreamDefaultWriter", "WritableStreamDefaultController", "TransformStream", "TransformStreamDefaultController",
      "ByteLengthQueuingStrategy", "CountQueuingStrategy", "TextEncoderStream", "TextDecoderStream", "CompressionStream",
      "DecompressionStream", "ReadableStreamBYOBReader", "ReadableByteStreamController", "ReadableStreamBYOBRequest"],
    // `performance` (also read by every Event for its timeStamp) loads without observers or the timeline.
    "internal/perf_timing": ["performance", "Performance", "PerformanceEntry", "PerformanceMark", "PerformanceMeasure"],
    "internal/perf_observe": ["PerformanceObserver", "PerformanceObserverEntryList"],
    "internal/perf_resource": ["PerformanceResourceTiming"],
    "internal/webcrypto": ["Crypto", "CryptoKey", "SubtleCrypto"],
  };
  for (const [module, names] of Object.entries(lazyGlobals)) {
    for (const name of names) defineLazy(name, () => loadBuiltin(module)[name]);
  }
  defineLazy("crypto", () => loadBuiltin("crypto").webcrypto);
  defineLazy("WebAssembly", () => loadBuiltin("internal/webassembly"));
  if (typeof globalThis.Intl === "undefined") {
    defineLazy("Intl", () => loadBuiltin("internal/intl"));
    // Node formats numbers for `toLocaleString` with Intl.NumberFormat; QuickJS adds no grouping.
    const numberValueOf = Number.prototype.valueOf;
    const compare = String.prototype.localeCompare;
    const methods = {
      localeCompare(other) {
        if (this === null || this === undefined) throw new TypeError("String.prototype.localeCompare called on null or undefined");
        if (arguments[1] === undefined) return compare.call(this, other);
        // Coerce both inputs before reading the locale list, once each.
        const left = `${this}`;
        const right = `${other}`;
        loadBuiltin("internal/intl_locale").canonicalizeLocaleList(arguments[1]);
        return compare.call(left, right);
      },
      toLocaleString() {
        let value;
        try {
          value = numberValueOf.call(this);
        } catch {
          throw new TypeError("Number.prototype.toLocaleString requires that 'this' be a Number");
        }
        return new Intl.NumberFormat(arguments[0], arguments[1]).format(value);
      },
    };
    Object.defineProperty(String.prototype, "localeCompare", {
      value: methods.localeCompare,
      writable: true,
      configurable: true,
    });
    Object.defineProperty(Number.prototype, "toLocaleString", {
      value: methods.toLocaleString,
      writable: true,
      configurable: true,
    });
  }
  defineLazy("navigator", () => ({
    hardwareConcurrency: loadBuiltin("os").availableParallelism(),
    language: "en-US",
    platform: config.platform,
    userAgent: "Node.js/" + config.nodeVersion.split(".")[0],
  }));

  // Helpers called by transpiled TypeScript decorators (oxc external helper mode).
  const babelHelpers = {
    decorate(decorators, target, key, desc) {
      const count = arguments.length;
      let result = count < 3 ? target : desc === null ? (desc = Object.getOwnPropertyDescriptor(target, key)) : desc;
      for (let i = decorators.length - 1; i >= 0; i--) {
        const decorator = decorators[i];
        if (decorator) result = (count < 3 ? decorator(result) : count > 3 ? decorator(target, key, result) : decorator(target, key)) || result;
      }
      if (count > 3 && result) Object.defineProperty(target, key, result);
      return result;
    },
    decorateParam(index, decorator) {
      return (target, key) => decorator(target, key, index);
    },
    decorateMetadata(key, value) {
      if (typeof Reflect === "object" && typeof Reflect.metadata === "function") return Reflect.metadata(key, value);
      return undefined;
    },
  };
  Object.defineProperty(globalThis, "babelHelpers", { value: babelHelpers, writable: true, configurable: true });

  return internal;
});
