// node:readline/promises: the Interface with promise-returning question() and async completers,
// and Readline, ported from Node 22's lib/readline/promises.js and internal/readline/promises.js.
const { addAbortListener } = require("events");
const { AbortError, invalidArgType, validate } = require("internal/errors");
const { Interface: _Interface, kQuestion, kQuestionCancel, kQuestionReject } = require("internal/readline_interface");

const kDispose = Symbol.dispose || Symbol.for("Symbol.dispose");

class Interface extends _Interface {
  question(query, options = {}) {
    return new Promise((resolve, reject) => {
      let cb = resolve;
      let disposable;
      if (options?.signal) {
        const { signal } = options;
        if (typeof signal !== "object" || !("aborted" in signal)) {
          throw invalidArgType("options.signal", "an instance of AbortSignal", signal);
        }
        if (signal.aborted) return reject(new AbortError(undefined, { cause: signal.reason }));
        disposable = addAbortListener(signal, () => {
          this[kQuestionCancel]();
          reject(new AbortError(undefined, { cause: signal.reason }));
        });
        cb = (answer) => {
          disposable[kDispose]();
          resolve(answer);
        };
      }
      // Ctrl+C and Ctrl+D reject the latest question, as in Node.
      this[kQuestionReject] = reject;
      try {
        this[kQuestion](query, cb);
      } catch (error) {
        // A closed interface rejects; do not leave the abort listener on the signal.
        disposable?.[kDispose]();
        throw error;
      }
    });
  }
}

// Node's isWritable from internal/streams/utils: an open, not yet ended Writable.
function isWritable(stream) {
  if (typeof stream?.writable !== "boolean" || stream.destroyed || stream._writableState?.destroyed) return false;
  const nodeStream = typeof stream.write === "function" && typeof stream.on === "function" &&
    (!stream._readableState || stream._writableState?.writable !== false);
  return nodeStream && stream.writable && !(stream.writableEnded || stream._writableState?.ended);
}

class Readline {
  #autoCommit = false;
  #stream;
  #todo = [];
  constructor(stream, options = undefined) {
    if (!isWritable(stream)) throw invalidArgType("stream", "an instance of Writable", stream);
    this.#stream = stream;
    if (options?.autoCommit != null) {
      validate.boolean(options.autoCommit, "options.autoCommit");
      this.#autoCommit = options.autoCommit;
    }
  }
  #queue(data) {
    if (this.#autoCommit) process.nextTick(() => this.#stream.write(data));
    else this.#todo.push(data);
    return this;
  }
  cursorTo(x, y = undefined) {
    validate.integer(x, "x");
    if (y != null) validate.integer(y, "y");
    return this.#queue(y == null ? `\x1b[${x + 1}G` : `\x1b[${y + 1};${x + 1}H`);
  }
  moveCursor(dx, dy) {
    if (dx || dy) {
      validate.integer(dx, "dx");
      validate.integer(dy, "dy");
      let data = "";
      if (dx < 0) data += `\x1b[${-dx}D`;
      else if (dx > 0) data += `\x1b[${dx}C`;
      if (dy < 0) data += `\x1b[${-dy}A`;
      else if (dy > 0) data += `\x1b[${dy}B`;
      this.#queue(data);
    }
    return this;
  }
  clearLine(dir) {
    validate.integer(dir, "dir", -1, 1);
    return this.#queue(dir < 0 ? "\x1b[1K" : dir > 0 ? "\x1b[0K" : "\x1b[2K");
  }
  clearScreenDown() {
    return this.#queue("\x1b[0J");
  }
  commit() {
    return new Promise((resolve) => {
      this.#stream.write(this.#todo.join(""), resolve);
      this.#todo = [];
    });
  }
  rollback() {
    this.#todo = [];
    return this;
  }
}

function createInterface(input, output, completer, terminal) {
  return new Interface(input, output, completer, terminal);
}

module.exports = { Interface, Readline, createInterface };
