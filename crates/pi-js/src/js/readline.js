// node:readline: the legacy Interface with callback question() and completers, the cursor
// helpers, and emitKeypressEvents, ported from Node 22's lib/readline.js and
// lib/internal/readline/callbacks.js. The Interface itself is in internal/readline_interface.
const { codeError, invalidArgType, invalidArgValue } = require("internal/errors");
const { inspect, promisify } = require("util");
const { addAbortListener } = require("events");
const { emitKeypressEvents } = require("internal/readline_keys");
const internalInterface = require("internal/readline_interface");

const { Interface: _Interface, InterfaceConstructor, kQuestion, kQuestionCancel, kSawReturnAt, kTabCompleter } =
  internalInterface;
const kDispose = Symbol.dispose || Symbol.for("Symbol.dispose");
const kEmptyObject = Object.freeze({ __proto__: null });

function validateFunction(value, name) {
  if (typeof value !== "function") throw invalidArgType(name, "of type function", value);
}

function abortError(cause) {
  const error = new Error("The operation was aborted", cause === undefined ? undefined : { cause });
  return Object.assign(error, { name: "AbortError", code: "ABORT_ERR" });
}

function Interface(input, output, completer, terminal) {
  if (!(this instanceof Interface)) return new Interface(input, output, completer, terminal);
  if (input?.input && typeof input.completer === "function" && input.completer.length !== 2) {
    const { completer } = input;
    input.completer = (v, cb) => cb(null, completer(v));
  } else if (typeof completer === "function" && completer.length !== 2) {
    const realCompleter = completer;
    completer = (v, cb) => cb(null, realCompleter(v));
  }
  InterfaceConstructor.call(this, input, output, completer, terminal);
  if (process.env.TERM === "dumb") this._ttyWrite = _ttyWriteDumb.bind(this);
}
Object.setPrototypeOf(Interface.prototype, _Interface.prototype);
Object.setPrototypeOf(Interface, _Interface);

Interface.prototype.question = function question(query, options, cb) {
  cb = typeof options === "function" ? options : cb;
  if (options === null || typeof options !== "object") options = kEmptyObject;
  if (options.signal) {
    const { signal } = options;
    if (typeof signal !== "object" || !("aborted" in signal)) {
      throw invalidArgType("options.signal", "an instance of AbortSignal", signal);
    }
    if (signal.aborted) return;
    const disposable = addAbortListener(signal, () => this[kQuestionCancel]());
    const originalCb = cb;
    cb = typeof cb === "function" ? (answer) => {
      disposable[kDispose]();
      return originalCb(answer);
    } : disposable[kDispose];
  }
  if (typeof cb === "function") this[kQuestion](query, cb);
};
Interface.prototype.question[promisify.custom] = function question(query, options) {
  if (options === null || typeof options !== "object") options = kEmptyObject;
  if (options.signal?.aborted) return Promise.reject(abortError(options.signal.reason));
  return new Promise((resolve, reject) => {
    let cb = resolve;
    if (options.signal) {
      const disposable = addAbortListener(options.signal, () => reject(abortError(options.signal.reason)));
      cb = (answer) => {
        disposable[kDispose]();
        resolve(answer);
      };
    }
    this.question(query, options, cb);
  });
};

function createInterface(input, output, completer, terminal) {
  return new Interface(input, output, completer, terminal);
}

// The internal methods answer to their old underscore names, which an instance may replace.
const methodNames = ["_setRawMode", "_onLine", "_writeToOutput", "_addHistory", "_refreshLine", "_normalWrite",
  "_insertString", "_tabComplete", "_wordLeft", "_wordRight", "_deleteLeft", "_deleteRight", "_deleteWordLeft",
  "_deleteWordRight", "_deleteLineLeft", "_deleteLineRight", "_line", "_historyNext", "_historyPrev",
  "_getDisplayPos", "_moveCursor", "_ttyWrite"];
const symbolOf = (name) => internalInterface[`k${name[1].toUpperCase()}${name.slice(2)}`];
for (const name of methodNames) {
  const symbol = symbolOf(name);
  Object.defineProperty(Interface.prototype, symbol, { get() { return this[name]; } });
  Interface.prototype[name] = _Interface.prototype[symbol];
}
for (const name of ["_decoder", "_line_buffer", "_oldPrompt", "_previousKey", "_prompt", "_questionCallback",
  "_sawKeyPress", "_sawReturnAt"]) {
  const symbol = symbolOf(name);
  Object.defineProperty(Interface.prototype, name, {
    get() { return this[symbol]; },
    set(value) { this[symbol] = value; },
  });
}
Interface.prototype._getCursorPos = _Interface.prototype.getCursorPos;
Interface.prototype._tabComplete = function (lastKeypressWasTab) {
  this.pause();
  const string = this.line.slice(0, this.cursor);
  this.completer(string, (err, value) => {
    if (this.closed) return;
    this.resume();
    if (err) {
      this._writeToOutput(`Tab completion error: ${inspect(err)}`);
      return;
    }
    this[kTabCompleter](lastKeypressWasTab, value);
  });
};

function _ttyWriteDumb(s, key) {
  key ||= kEmptyObject;
  if (key.name === "escape") return;
  if (this[kSawReturnAt] && key.name !== "enter") this[kSawReturnAt] = 0;
  if (key.ctrl) {
    if (key.name === "c") {
      if (this.listenerCount("SIGINT") > 0) this.emit("SIGINT");
      else this.close();
      return;
    } else if (key.name === "d") {
      this.close();
      return;
    }
  }
  switch (key.name) {
    case "return":
      this[kSawReturnAt] = Date.now();
      this._line();
      break;
    case "enter":
      if (this[kSawReturnAt] === 0 || Date.now() - this[kSawReturnAt] > this.crlfDelay) this._line();
      this[kSawReturnAt] = 0;
      break;
    default:
      if (typeof s === "string" && s) {
        this.line += s;
        this.cursor += s.length;
        this._writeToOutput(s);
      }
  }
}

function cursorTo(stream, x, y, callback) {
  if (callback !== undefined) validateFunction(callback, "callback");
  if (typeof y === "function") {
    callback = y;
    y = undefined;
  }
  if (Number.isNaN(x)) throw invalidArgValue("x", x);
  if (Number.isNaN(y)) throw invalidArgValue("y", y);
  if (stream == null || (typeof x !== "number" && typeof y !== "number")) {
    if (typeof callback === "function") process.nextTick(callback, null);
    return true;
  }
  if (typeof x !== "number") {
    throw codeError(TypeError, "ERR_INVALID_CURSOR_POS", "Cannot set cursor row without setting its column");
  }
  const data = typeof y !== "number" ? `\x1b[${x + 1}G` : `\x1b[${y + 1};${x + 1}H`;
  return stream.write(data, callback);
}

function moveCursor(stream, dx, dy, callback) {
  if (callback !== undefined) validateFunction(callback, "callback");
  if (stream == null || !(dx || dy)) {
    if (typeof callback === "function") process.nextTick(callback, null);
    return true;
  }
  let data = "";
  if (dx < 0) data += `\x1b[${-dx}D`;
  else if (dx > 0) data += `\x1b[${dx}C`;
  if (dy < 0) data += `\x1b[${-dy}A`;
  else if (dy > 0) data += `\x1b[${dy}B`;
  return stream.write(data, callback);
}

function clearLine(stream, dir, callback) {
  if (callback !== undefined) validateFunction(callback, "callback");
  if (stream === null || stream === undefined) {
    if (typeof callback === "function") process.nextTick(callback, null);
    return true;
  }
  const type = dir < 0 ? "\x1b[1K" : dir > 0 ? "\x1b[0K" : "\x1b[2K";
  return stream.write(type, callback);
}

function clearScreenDown(stream, callback) {
  if (callback !== undefined) validateFunction(callback, "callback");
  if (stream === null || stream === undefined) {
    if (typeof callback === "function") process.nextTick(callback, null);
    return true;
  }
  return stream.write("\x1b[0J", callback);
}

module.exports = {
  Interface,
  clearLine,
  clearScreenDown,
  createInterface,
  cursorTo,
  emitKeypressEvents,
  moveCursor,
  promises: require("readline/promises"),
};
