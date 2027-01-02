// internal/readline_interface: readline's Interface, ported from Node 22's
// lib/internal/readline/interface.js. The terminal line editor is in internal/readline_tty.
const EventEmitter = require("events");
const { codeError, invalidArgType, invalidArgValue, outOfRange } = require("internal/errors");
const { createDecoder, emitKeypressEvents, kSawKeyPress, kSubstringSearch } = require("internal/readline_keys");
const editor = require("internal/readline_tty");

const kHistorySize = 30;
const kMincrlfDelay = 100;
const lineEnding = /\r?\n|\r(?!\n)/g;
const ESCAPE_CODE_TIMEOUT = 500;

const names = ["_addHistory", "_beforeEdit", "_decoder", "_deleteLeft", "_deleteLineLeft", "_deleteLineRight",
  "_deleteRight", "_deleteWordLeft", "_deleteWordRight", "_getDisplayPos", "_historyNext", "_historyPrev",
  "_insertString", "_line", "_line_buffer", "_killRing", "_killRingCursor", "_moveCursor", "_normalWrite",
  "_oldPrompt", "_onLine", "_previousKey", "_prompt", "_pushToKillRing", "_pushToUndoStack", "_questionCallback",
  "_questionReject", "_redo", "_redoStack", "_refreshLine", "_sawReturnAt", "_setRawMode", "_tabComplete",
  "_tabCompleter", "_ttyWrite", "_undo", "_undoStack", "_wordLeft", "_wordRight", "_writeToOutput", "_yank",
  "_yanking", "_yankPop"];
// Symbols keyed by the camel-cased name: kAddHistory for "_addHistory", kLine_buffer for "_line_buffer".
const symbols = { kSawKeyPress, kSubstringSearch, kQuestion: Symbol("kQuestion"),
  kQuestionCancel: Symbol("kQuestionCancel"), kLineObjectStream: Symbol("line object stream") };
for (const name of names) symbols[`k${name[1].toUpperCase()}${name.slice(2)}`] = Symbol(name);
const { kDecoder, kLine_buffer, kLineObjectStream, kNormalWrite, kOldPrompt, kOnLine, kPreviousKey, kPrompt,
  kQuestion, kQuestionCallback, kRefreshLine, kSawReturnAt, kSetRawMode, kTtyWrite, kWriteToOutput,
  kAddHistory, kQuestionCancel, kPushToUndoStack, kBeforeEdit, kUndoStack, kRedoStack, kKillRing,
  kKillRingCursor } = symbols;

function validateUint32(value, name, positive) {
  if (typeof value !== "number") throw invalidArgType(name, "of type number", value);
  if (!Number.isInteger(value)) throw outOfRange(name, "an integer", value);
  const min = positive ? 1 : 0;
  if (value < min || value > 4294967295) throw outOfRange(name, `>= ${min} && <= 4294967295`, value);
}

function validateAbortSignal(signal, name) {
  if (signal !== undefined && (signal === null || typeof signal !== "object" || !("aborted" in signal))) {
    throw invalidArgType(name, "an instance of AbortSignal", signal);
  }
}

function InterfaceConstructor(input, output, completer, terminal) {
  this[kSawReturnAt] = 0;
  this.isCompletionEnabled = true;
  this[kSawKeyPress] = false;
  this[kPreviousKey] = null;
  this.escapeCodeTimeout = ESCAPE_CODE_TIMEOUT;
  this.tabSize = 8;
  EventEmitter.call(this);
  let history;
  let historySize;
  let removeHistoryDuplicates = false;
  let crlfDelay;
  let prompt = "> ";
  let signal;
  if (input?.input) {
    output = input.output;
    completer = input.completer;
    terminal = input.terminal;
    history = input.history;
    historySize = input.historySize;
    signal = input.signal;
    if (input.tabSize !== undefined) {
      validateUint32(input.tabSize, "tabSize", true);
      this.tabSize = input.tabSize;
    }
    removeHistoryDuplicates = input.removeHistoryDuplicates;
    if (input.prompt !== undefined) prompt = input.prompt;
    if (input.escapeCodeTimeout !== undefined) {
      if (Number.isFinite(input.escapeCodeTimeout)) this.escapeCodeTimeout = input.escapeCodeTimeout;
      else throw invalidArgValue("input.escapeCodeTimeout", this.escapeCodeTimeout);
    }
    if (signal) validateAbortSignal(signal, "options.signal");
    crlfDelay = input.crlfDelay;
    input = input.input;
  }
  if (completer !== undefined && typeof completer !== "function") throw invalidArgValue("completer", completer);
  if (history === undefined) history = [];
  else if (!Array.isArray(history)) throw invalidArgType("history", "an instance of Array", history);
  if (historySize === undefined) historySize = kHistorySize;
  if (typeof historySize !== "number") throw invalidArgType("historySize", "of type number", historySize);
  if (historySize < 0 || Number.isNaN(historySize)) throw outOfRange("historySize", ">= 0", historySize);
  if (terminal === undefined && !(output === null || output === undefined)) terminal = !!output.isTTY;
  const self = this;
  this.line = "";
  this[kSubstringSearch] = null;
  this.output = output;
  this.input = input;
  this[kUndoStack] = [];
  this[kRedoStack] = [];
  this.history = history;
  this.historySize = historySize;
  this[kKillRing] = [];
  this[kKillRingCursor] = 0;
  this.removeHistoryDuplicates = !!removeHistoryDuplicates;
  this.crlfDelay = crlfDelay ? Math.max(kMincrlfDelay, crlfDelay) : kMincrlfDelay;
  this.completer = completer;
  this.setPrompt(prompt);
  this.terminal = !!terminal;
  function onerror(err) {
    self.emit("error", err);
  }
  function ondata(data) {
    self[kNormalWrite](data);
  }
  function onend() {
    if (typeof self[kLine_buffer] === "string" && self[kLine_buffer].length > 0) self.emit("line", self[kLine_buffer]);
    self.close();
  }
  function ontermend() {
    if (typeof self.line === "string" && self.line.length > 0) self.emit("line", self.line);
    self.close();
  }
  function onkeypress(s, key) {
    self[kTtyWrite](s, key);
    if (key?.sequence) {
      const ch = key.sequence.codePointAt(0);
      if (ch >= 0xd800 && ch <= 0xdfff) self[kRefreshLine]();
    }
  }
  function onresize() {
    self[kRefreshLine]();
  }
  this[kLineObjectStream] = undefined;
  input.on("error", onerror);
  if (!this.terminal) {
    input.on("data", ondata);
    input.on("end", onend);
    self.once("close", () => {
      input.removeListener("data", ondata);
      input.removeListener("error", onerror);
      input.removeListener("end", onend);
    });
    this[kDecoder] = createDecoder();
  } else {
    emitKeypressEvents(input, this);
    input.on("keypress", onkeypress);
    input.on("end", ontermend);
    this[kSetRawMode](true);
    this.terminal = true;
    this.cursor = 0;
    this.historyIndex = -1;
    if (output !== null && output !== undefined) output.on("resize", onresize);
    self.once("close", () => {
      input.removeListener("keypress", onkeypress);
      input.removeListener("error", onerror);
      input.removeListener("end", ontermend);
      if (output !== null && output !== undefined) output.removeListener("resize", onresize);
    });
  }
  if (signal) {
    const onAborted = () => self.close();
    if (signal.aborted) process.nextTick(onAborted);
    else {
      const disposable = EventEmitter.addAbortListener(signal, onAborted);
      self.once("close", disposable[Symbol.dispose || Symbol.for("Symbol.dispose")]);
    }
  }
  this.line = "";
  input.resume();
}
Object.setPrototypeOf(InterfaceConstructor.prototype, EventEmitter.prototype);
Object.setPrototypeOf(InterfaceConstructor, EventEmitter);

class Interface extends InterfaceConstructor {
  get columns() {
    if (this.output?.columns) return this.output.columns;
    return Infinity;
  }
  setPrompt(prompt) {
    this[kPrompt] = prompt;
  }
  getPrompt() {
    return this[kPrompt];
  }
  [kSetRawMode](mode) {
    const wasInRawMode = this.input.isRaw;
    if (typeof this.input.setRawMode === "function") this.input.setRawMode(mode);
    return wasInRawMode;
  }
  prompt(preserveCursor) {
    if (this.paused) this.resume();
    if (this.terminal && process.env.TERM !== "dumb") {
      if (!preserveCursor) this.cursor = 0;
      this[kRefreshLine]();
    } else {
      this[kWriteToOutput](this[kPrompt]);
    }
  }
  [kQuestion](query, cb) {
    if (this.closed) throw codeError(Error, "ERR_USE_AFTER_CLOSE", "readline was closed");
    if (this[kQuestionCallback]) {
      this.prompt();
    } else {
      this[kOldPrompt] = this[kPrompt];
      this.setPrompt(query);
      this[kQuestionCallback] = cb;
      this.prompt();
    }
  }
  [kOnLine](line) {
    if (this[kQuestionCallback]) {
      const cb = this[kQuestionCallback];
      this[kQuestionCallback] = null;
      this.setPrompt(this[kOldPrompt]);
      cb(line);
    } else {
      this.emit("line", line);
    }
  }
  [kBeforeEdit](oldText, oldCursor) {
    this[kPushToUndoStack](oldText, oldCursor);
  }
  [kQuestionCancel]() {
    if (this[kQuestionCallback]) {
      this[kQuestionCallback] = null;
      this.setPrompt(this[kOldPrompt]);
      this.clearLine();
    }
  }
  [kWriteToOutput](stringToWrite) {
    if (typeof stringToWrite !== "string") throw invalidArgType("stringToWrite", "of type string", stringToWrite);
    if (this.output !== null && this.output !== undefined) this.output.write(stringToWrite);
  }
  [kAddHistory]() {
    if (this.line.length === 0) return "";
    if (this.historySize === 0) return this.line;
    if (this.line.trim().length === 0) return this.line;
    if (this.history.length === 0 || this.history[0] !== this.line) {
      if (this.removeHistoryDuplicates) {
        const dupIndex = this.history.indexOf(this.line);
        if (dupIndex !== -1) this.history.splice(dupIndex, 1);
      }
      this.history.unshift(this.line);
      if (this.history.length > this.historySize) this.history.pop();
    }
    this.historyIndex = -1;
    const line = this.history[0];
    this.emit("history", this.history);
    return line;
  }
  close() {
    if (this.closed) return;
    this.pause();
    if (this.terminal) this[kSetRawMode](false);
    this.closed = true;
    this.emit("close");
  }
  pause() {
    if (this.paused) return;
    this.input.pause();
    this.paused = true;
    this.emit("pause");
    return this;
  }
  resume() {
    if (!this.paused) return;
    this.input.resume();
    this.paused = false;
    this.emit("resume");
    return this;
  }
  write(d, key) {
    if (this.paused) this.resume();
    if (this.terminal) this[kTtyWrite](d, key);
    else this[kNormalWrite](d);
  }
  [kNormalWrite](b) {
    if (b === undefined) return;
    let string = this[kDecoder].write(b);
    if (this[kSawReturnAt] && Date.now() - this[kSawReturnAt] <= this.crlfDelay) {
      if (string.codePointAt(0) === 10) string = string.slice(1);
      this[kSawReturnAt] = 0;
    }
    let newPartContainsEnding = lineEnding.exec(string);
    if (newPartContainsEnding !== null) {
      if (this[kLine_buffer]) {
        string = this[kLine_buffer] + string;
        this[kLine_buffer] = null;
        lineEnding.lastIndex = 0;
        newPartContainsEnding = lineEnding.exec(string);
      }
      this[kSawReturnAt] = string.endsWith("\r") ? Date.now() : 0;
      const indexes = [0, newPartContainsEnding.index, lineEnding.lastIndex];
      let nextMatch;
      while ((nextMatch = lineEnding.exec(string)) !== null) indexes.push(nextMatch.index, lineEnding.lastIndex);
      const lastIndex = indexes.length - 1;
      this[kLine_buffer] = string.slice(indexes[lastIndex]);
      for (let i = 1; i < lastIndex; i += 2) this[kOnLine](string.slice(indexes[i - 1], indexes[i]));
    } else if (string) {
      if (this[kLine_buffer]) this[kLine_buffer] += string;
      else this[kLine_buffer] = string;
    }
  }
  [Symbol.asyncIterator]() {
    if (this[kLineObjectStream] === undefined) this[kLineObjectStream] = lineIterator(this, 1024);
    return this[kLineObjectStream];
  }
}
Interface.prototype[Symbol.dispose || Symbol.for("Symbol.dispose")] = function () {
  this.close();
};
editor.install(Interface, symbols);

const AsyncIteratorPrototype = Object.getPrototypeOf(Object.getPrototypeOf(async function* () {}).prototype);
const kWatermarkData = Symbol.for("nodejs.watermarkData");

// Node's events.on(rl, 'line', { close: ['close'], highWaterMark }) for the async iterator.
function lineIterator(emitter, highWaterMark) {
  const events = [];
  const waiting = [];
  let error = null;
  let finished = false;
  let paused = false;
  const done = () => ({ value: undefined, done: true });
  const closeHandler = () => {
    emitter.removeListener("line", onLine);
    emitter.removeListener("error", onError);
    emitter.removeListener("close", closeHandler);
    finished = true;
    for (const next of waiting.splice(0)) next.resolve(done());
    return Promise.resolve(done());
  };
  function onLine(value) {
    if (waiting.length === 0) {
      if (!paused && events.length + 1 > highWaterMark) {
        paused = true;
        emitter.pause();
      }
      events.push(value);
    } else {
      waiting.shift().resolve({ value, done: false });
    }
  }
  function onError(err) {
    if (waiting.length > 0) waiting.shift().reject(err);
    else error = err;
    closeHandler();
  }
  emitter.on("line", onLine);
  emitter.on("error", onError);
  emitter.on("close", closeHandler);
  return Object.setPrototypeOf({
    next() {
      if (events.length) {
        const value = events.shift();
        if (paused && events.length < 1) {
          emitter.resume();
          paused = false;
        }
        return Promise.resolve({ value, done: false });
      }
      if (error) {
        const pending = Promise.reject(error);
        error = null;
        return pending;
      }
      if (finished) return closeHandler();
      return new Promise((resolve, reject) => waiting.push({ resolve, reject }));
    },
    return: closeHandler,
    throw(err) {
      if (!err || !(err instanceof Error)) throw invalidArgType("EventEmitter.AsyncIterator", "an instance of Error", err);
      onError(err);
    },
    [Symbol.asyncIterator]() {
      return this;
    },
    [kWatermarkData]: {
      get size() {
        return events.length;
      },
      get low() {
        return 1;
      },
      get high() {
        return highWaterMark;
      },
      get isPaused() {
        return paused;
      },
    },
  }, AsyncIteratorPrototype);
}

module.exports = { Interface, InterfaceConstructor, ...symbols };
