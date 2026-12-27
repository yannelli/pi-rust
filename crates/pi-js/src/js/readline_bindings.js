// internal/readline_bindings: the key bindings of readline's terminal mode (Interface
// [kTtyWrite]), ported from Node 22's lib/internal/readline/interface.js.
const { charLengthAt, charLengthLeft } = require("internal/readline_keys");

const lineEnding = /\r?\n|\r(?!\n)/g;

function callbacks() {
  return require("readline");
}

function closeQuestion(rl, k, message) {
  rl.close();
  const reject = rl[k.kQuestionReject];
  if (!reject) return;
  rl[k.kQuestionReject] = null;
  rl[k.kQuestionCallback] = null;
  reject(Object.assign(new Error(message), { name: "AbortError", code: "ABORT_ERR" }));
}

const kEmptyObject = Object.freeze({ __proto__: null });

function ttyWrite(k, s, key) {
  const previousKey = this[k.kPreviousKey];
  key ||= kEmptyObject;
  this[k.kPreviousKey] = key;
  if (!key.meta || key.name !== "y") this[k.kYanking] = false;
  if ((key.name === "up" || key.name === "down") && !key.ctrl && !key.meta && !key.shift) {
    if (this[k.kSubstringSearch] === null) this[k.kSubstringSearch] = this.line.slice(0, this.cursor);
  } else if (this[k.kSubstringSearch] !== null) {
    this[k.kSubstringSearch] = null;
    if (this.history.length === this.historyIndex) this.historyIndex = -1;
  }
  if (typeof key.sequence === "string") {
    switch (key.sequence.codePointAt(0)) {
      case 0x1f:
        this[k.kUndo]();
        return;
      case 0x1e:
        this[k.kRedo]();
        return;
      default:
        break;
    }
  }
  if (key.name === "escape") return;
  if (key.ctrl && key.shift) {
    if (key.name === "backspace") this[k.kDeleteLineLeft]();
    else if (key.name === "delete") this[k.kDeleteLineRight]();
  } else if (key.ctrl) {
    ctrlKey.call(this, k, key);
  } else if (key.meta) {
    switch (key.name) {
      case "b":
        this[k.kWordLeft]();
        break;
      case "f":
        this[k.kWordRight]();
        break;
      case "d":
      case "delete":
        this[k.kDeleteWordRight]();
        break;
      case "backspace":
        this[k.kDeleteWordLeft]();
        break;
      case "y":
        this[k.kYankPop]();
        break;
    }
  } else {
    plainKey.call(this, k, s, key, previousKey);
  }
}

function ctrlKey(k, key) {
  switch (key.name) {
    case "c":
      if (this.listenerCount("SIGINT") > 0) {
        this.emit("SIGINT");
      } else {
        closeQuestion(this, k, "Aborted with Ctrl+C");
      }
      break;
    case "h":
      this[k.kDeleteLeft]();
      break;
    case "d":
      if (this.cursor === 0 && this.line.length === 0) {
        closeQuestion(this, k, "Aborted with Ctrl+D");
      } else if (this.cursor < this.line.length) {
        this[k.kDeleteRight]();
      }
      break;
    case "u":
      this[k.kDeleteLineLeft]();
      break;
    case "k":
      this[k.kDeleteLineRight]();
      break;
    case "a":
      this[k.kMoveCursor](-Infinity);
      break;
    case "e":
      this[k.kMoveCursor](+Infinity);
      break;
    case "b":
      this[k.kMoveCursor](-charLengthLeft(this.line, this.cursor));
      break;
    case "f":
      this[k.kMoveCursor](+charLengthAt(this.line, this.cursor));
      break;
    case "l":
      callbacks().cursorTo(this.output, 0, 0);
      callbacks().clearScreenDown(this.output);
      this[k.kRefreshLine]();
      break;
    case "n":
      this[k.kHistoryNext]();
      break;
    case "p":
      this[k.kHistoryPrev]();
      break;
    case "y":
      this[k.kYank]();
      break;
    case "z":
      // The embedded runtime cannot suspend its host or restore raw mode on SIGCONT.
      if (process.platform !== "win32") this.emit("SIGTSTP");
      break;
    case "w":
    case "backspace":
      this[k.kDeleteWordLeft]();
      break;
    case "delete":
      this[k.kDeleteWordRight]();
      break;
    case "left":
      this[k.kWordLeft]();
      break;
    case "right":
      this[k.kWordRight]();
      break;
  }
}

function plainKey(k, s, key, previousKey) {
  if (this[k.kSawReturnAt] && key.name !== "enter") this[k.kSawReturnAt] = 0;
  switch (key.name) {
    case "return":
      this[k.kSawReturnAt] = Date.now();
      this[k.kLine]();
      return;
    case "enter":
      if (this[k.kSawReturnAt] === 0 || Date.now() - this[k.kSawReturnAt] > this.crlfDelay) this[k.kLine]();
      this[k.kSawReturnAt] = 0;
      return;
    case "backspace":
      this[k.kDeleteLeft]();
      return;
    case "delete":
      this[k.kDeleteRight]();
      return;
    case "left":
      this[k.kMoveCursor](-charLengthLeft(this.line, this.cursor));
      return;
    case "right":
      this[k.kMoveCursor](+charLengthAt(this.line, this.cursor));
      return;
    case "home":
      this[k.kMoveCursor](-Infinity);
      return;
    case "end":
      this[k.kMoveCursor](+Infinity);
      return;
    case "up":
      this[k.kHistoryPrev]();
      return;
    case "down":
      this[k.kHistoryNext]();
      return;
    case "tab":
      if (typeof this.completer === "function" && this.isCompletionEnabled) {
        const lastKeypressWasTab = previousKey && previousKey.name === "tab";
        this[k.kTabComplete](lastKeypressWasTab);
        return;
      }
  }
  if (typeof s === "string" && s) {
    lineEnding.lastIndex = 0;
    let nextMatch;
    let lastIndex = 0;
    while ((nextMatch = lineEnding.exec(s)) !== null) {
      this[k.kInsertString](s.slice(lastIndex, nextMatch.index));
      ({ lastIndex } = lineEnding);
      this[k.kLine]();
      lineEnding.lastIndex = lastIndex;
    }
    this[k.kInsertString](s.slice(lastIndex));
  }
}

module.exports = { ttyWrite };
