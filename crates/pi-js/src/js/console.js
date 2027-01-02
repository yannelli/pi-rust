// node:console: the global console and the Console class.
const { formatWithOptions, inspect } = require("internal/inspect");
const { codeError, invalidArgValue, validate } = require("internal/errors");

function nativeStream(name) {
  return {
    write(text) {
      native.io.writeText(name, text);
      return true;
    },
    get isTTY() {
      return native.io.isTTY(name);
    },
  };
}

function writable(stream, name) {
  if (typeof stream?.write !== "function") {
    throw codeError(TypeError, "ERR_CONSOLE_WRITABLE_STREAM", `Console expects a writable stream instance for ${name}`);
  }
  return stream;
}

function inspectOptionsFor(logger, stream) {
  const colors = logger._colorMode === "auto" ? Boolean(stream.isTTY) : logger._colorMode;
  const options = logger._inspectOptions;
  if (!options) return { colors };
  if (options.colors === undefined) options.colors = colors;
  return options;
}

function noop() {}

function writeLine(logger, stream, text) {
  const indent = logger._groupIndent;
  if (indent) text = indent + text.split("\n").join("\n" + indent);
  text += "\n";
  if (!logger._ignoreErrors) return stream.write(text);
  try {
    if (stream.listenerCount?.("error") === 0) stream.once("error", noop);
    stream.write(text, (error) => {
      // Writable calls back before emitting an asynchronous error.
      if (error && !stream._writableState?.errorEmitted && stream.listenerCount?.("error") === 0) {
        stream.once("error", noop);
      }
    });
  } catch (error) {
    if (error instanceof RangeError && /stack overflow|maximum call stack/i.test(error.message)) throw error;
  } finally {
    stream.removeListener?.("error", noop);
  }
}

function renderTable(head, rows) {
  const { getStringWidth } = require("internal/readline_keys");
  const widths = head.map(getStringWidth);
  for (const row of rows) row.forEach((cell, i) => { widths[i] = Math.max(widths[i], getStringWidth(cell)); });
  const line = (left, middle, right) => left + widths.map((width) => "─".repeat(width + 2)).join(middle) + right;
  const render = (cells) => "│" + cells.map((cell, i) => ` ${cell}${" ".repeat(widths[i] - getStringWidth(cell) + 1)}`).join("│") + "│";
  return [line("┌", "┬", "┐"), render(head), line("├", "┼", "┤"), ...rows.map(render), line("└", "┴", "┘")].join("\n");
}

class Console {
  constructor(options, errorStream, ignore) {
    if (!options || typeof options.write === "function") options = { stdout: options, stderr: errorStream, ignoreErrors: ignore };
    const { stdout, stderr = stdout, ignoreErrors = true, colorMode = "auto", groupIndentation = 2, inspectOptions } = options;
    this._stdout = writable(stdout, "stdout");
    this._stderr = writable(stderr, "stderr");
    if (colorMode !== "auto" && typeof colorMode !== "boolean") {
      throw invalidArgValue("colorMode", colorMode, "must be one of: 'auto', true, false");
    }
    validate.integer(groupIndentation, "groupIndentation", 0, 1000);
    if (inspectOptions !== undefined) {
      validate.object(inspectOptions, "options.inspectOptions");
      if (inspectOptions.colors !== undefined && options.colorMode !== undefined) {
        throw codeError(TypeError, "ERR_INCOMPATIBLE_OPTION_PAIR", 'Option "options.inspectOptions.color" cannot be used in combination with option "colorMode"');
      }
    }
    this._ignoreErrors = Boolean(ignoreErrors);
    this._colorMode = colorMode;
    this._inspectOptions = inspectOptions;
    this._groupStep = " ".repeat(groupIndentation);
    this._groupIndent = "";
    this._counts = new Map();
    this._timers = new Map();
    for (const name of Object.getOwnPropertyNames(Console.prototype)) {
      if (name !== "constructor" && typeof this[name] === "function") this[name] = this[name].bind(this);
    }
  }
  _write(stream, args) {
    const target = stream === "stderr" ? this._stderr : this._stdout;
    writeLine(this, target, formatWithOptions(inspectOptionsFor(this, target), ...args));
  }
  log(...args) {
    this._write("stdout", args);
  }
  info(...args) {
    this._write("stdout", args);
  }
  debug(...args) {
    this._write("stdout", args);
  }
  warn(...args) {
    this._write("stderr", args);
  }
  error(...args) {
    this._write("stderr", args);
  }
  trace(...args) {
    const error = new Error(formatWithOptions({}, ...args));
    error.name = "Trace";
    this._write("stderr", [`Trace: ${error.message}\n${(error.stack || "").trimEnd()}`]);
  }
  dir(value, options) {
    writeLine(this, this._stdout, inspect(value, { customInspect: false, ...inspectOptionsFor(this, this._stdout), ...options }));
  }
  dirxml(...args) {
    this.log(...args);
  }
  assert(condition, ...args) {
    if (condition) return;
    if (typeof args[0] === "string") args[0] = `Assertion failed: ${args[0]}`;
    else args.unshift("Assertion failed");
    this.warn(...args);
  }
  count(label = "default") {
    label = `${label}`;
    const count = (this._counts.get(label) || 0) + 1;
    this._counts.set(label, count);
    this.log(`${label}: ${count}`);
  }
  countReset(label = "default") {
    if (!this._counts.delete(label)) process.emitWarning(`Count for '${label}' does not exist`);
  }
  group(...args) {
    if (args.length) this.log(...args);
    this._groupIndent += this._groupStep;
  }
  groupCollapsed(...args) {
    this.group(...args);
  }
  groupEnd() {
    this._groupIndent = this._groupIndent.slice(0, -this._groupStep.length);
  }
  time(label = "default") {
    if (this._timers.has(label)) {
      process.emitWarning(`Label '${label}' already exists for console.time()`);
      return;
    }
    this._timers.set(label, performance.now());
  }
  _elapsed(label) {
    const start = this._timers.get(label);
    if (start === undefined) {
      process.emitWarning(`No such label '${label}' for console.timeEnd()`);
      return undefined;
    }
    const ms = performance.now() - start;
    return ms >= 1000 ? `${(ms / 1000).toFixed(3)}s` : `${ms.toFixed(3)}ms`;
  }
  timeEnd(label = "default") {
    const elapsed = this._elapsed(label);
    this._timers.delete(label);
    if (elapsed !== undefined) this.log(`${label}: ${elapsed}`);
  }
  timeLog(label = "default", ...data) {
    const elapsed = this._elapsed(label);
    if (elapsed !== undefined) this.log(`${label}: ${elapsed}`, ...data);
  }
  table(data, properties) {
    if (properties !== undefined) validate.array(properties, "properties");
    if (data === null || typeof data !== "object") {
      this.log(data);
      return;
    }
    const options = inspectOptionsFor(this, this._stdout);
    const cell = (value) => {
      const depth = value && typeof value === "object" && !Array.isArray(value) && Object.keys(value).length > 2 ? -1 : 0;
      return inspect(value, { depth, maxArrayLength: 3, breakLength: Infinity, ...options });
    };
    if (data instanceof Map || data instanceof Set) {
      const map = data instanceof Map;
      const head = ["(iteration index)", ...(map ? ["Key"] : []), "Values"];
      const rows = Array.from(data, (item, i) => map ? [cell(i), cell(item[0]), cell(item[1])] : [cell(i), cell(item)]);
      return this.log(renderTable(head, rows));
    }
    const columns = Object.create(null);
    let hasValues = false;
    const entries = Object.keys(data).map((index) => {
      const value = data[index];
      const primitive = value === null || (typeof value !== "object" && typeof value !== "function");
      const cells = Object.create(null);
      if (!properties && primitive) {
        hasValues = true;
        return { index, cells, text: cell(value) };
      }
      for (const key of properties || Object.keys(value)) {
        columns[key] = true;
        if (!primitive && Object.hasOwn(value, key)) cells[key] = cell(value[key]);
      }
      return { index, cells, text: "" };
    });
    const shown = Object.keys(columns);
    const head = ["(index)", ...shown, ...(hasValues ? ["Values"] : [])];
    const rows = entries.map(({ index, cells, text }) => [index, ...shown.map((key) => cells[key] ?? ""), ...(hasValues ? [text] : [])]);
    this.log(renderTable(head, rows));
  }
  clear() {
    if (this._stdout.isTTY) this._stdout.write("\u001b[1;1H\u001b[0J");
  }
  profile() {}
  profileEnd() {}
  timeStamp() {}
}

const console = new Console({ stdout: nativeStream("stdout"), stderr: nativeStream("stderr") });
console.Console = Console;
module.exports = console;
