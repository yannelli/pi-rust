// internal/readline_tty: the terminal line editor of readline's Interface (cursor movement,
// deletion, words, kill ring, undo and redo, history, tab completion, and the key bindings),
// ported from Node 22's lib/internal/readline/interface.js.
const { inspect, stripVTControlCharacters } = require("util");
const { charLengthAt, charLengthLeft, commonPrefix, getStringWidth } = require("internal/readline_keys");
const { ttyWrite } = require("internal/readline_bindings");

const kMaxUndoRedoStackSize = 2048;
const kMaxLengthOfKillRing = 32;

function pushEdit(stack, text, cursor) {
  if (stack.push({ text, cursor }) > kMaxUndoRedoStackSize) stack.shift();
}

function callbacks() {
  return require("readline");
}

function install(Interface, k) {
  const { cursorTo, moveCursor, clearScreenDown } = {
    cursorTo: (...args) => callbacks().cursorTo(...args),
    moveCursor: (...args) => callbacks().moveCursor(...args),
    clearScreenDown: (...args) => callbacks().clearScreenDown(...args),
  };
  const methods = {
    [k.kRefreshLine]() {
      const line = this[k.kPrompt] + this.line;
      const dispPos = this[k.kGetDisplayPos](line);
      const lineCols = dispPos.cols;
      const lineRows = dispPos.rows;
      const cursorPos = this.getCursorPos();
      const prevRows = this.prevRows || 0;
      if (prevRows > 0) moveCursor(this.output, 0, -prevRows);
      cursorTo(this.output, 0);
      clearScreenDown(this.output);
      this[k.kWriteToOutput](line);
      if (lineCols === 0) this[k.kWriteToOutput](" ");
      cursorTo(this.output, cursorPos.cols);
      const diff = lineRows - cursorPos.rows;
      if (diff > 0) moveCursor(this.output, 0, -diff);
      this.prevRows = cursorPos.rows;
    },
    [k.kInsertString](c) {
      this[k.kBeforeEdit](this.line, this.cursor);
      if (!this.isCompletionEnabled) {
        if (this.cursor < this.line.length) {
          this.line = this.line.slice(0, this.cursor) + c + this.line.slice(this.cursor, this.line.length);
        } else {
          this.line += c;
        }
        this.cursor += c.length;
        this[k.kWriteToOutput](c);
        return;
      }
      if (this.cursor < this.line.length) {
        this.line = this.line.slice(0, this.cursor) + c + this.line.slice(this.cursor, this.line.length);
        this.cursor += c.length;
        this[k.kRefreshLine]();
      } else {
        const oldPos = this.getCursorPos();
        this.line += c;
        this.cursor += c.length;
        const newPos = this.getCursorPos();
        if (oldPos.rows < newPos.rows) this[k.kRefreshLine]();
        else this[k.kWriteToOutput](c);
      }
    },
    async [k.kTabComplete](lastKeypressWasTab) {
      this.pause();
      const string = this.line.slice(0, this.cursor);
      let value;
      try {
        value = await this.completer(string);
      } catch (err) {
        this[k.kWriteToOutput](`Tab completion error: ${inspect(err)}`);
        return;
      } finally {
        if (!this.closed) this.resume();
      }
      if (!this.closed) this[k.kTabCompleter](lastKeypressWasTab, value);
    },
    [k.kTabCompleter](lastKeypressWasTab, { 0: completions, 1: completeOn }) {
      if (!completions || completions.length === 0) return;
      const prefix = commonPrefix(completions.filter((e) => e !== ""));
      if (prefix.startsWith(completeOn) && prefix.length > completeOn.length) {
        this[k.kInsertString](prefix.slice(completeOn.length));
        return;
      } else if (!completeOn.startsWith(prefix)) {
        this.line = this.line.slice(0, this.cursor - completeOn.length) + prefix +
          this.line.slice(this.cursor, this.line.length);
        this.cursor = this.cursor - completeOn.length + prefix.length;
        this[k.kRefreshLine]();
        return;
      }
      if (!lastKeypressWasTab) return;
      this[k.kBeforeEdit](this.line, this.cursor);
      const completionsWidth = completions.map(getStringWidth);
      const width = Math.max(...completionsWidth) + 2;
      let maxColumns = Math.floor(this.columns / width) || 1;
      if (maxColumns === Infinity) maxColumns = 1;
      let output = "\r\n";
      let lineIndex = 0;
      let whitespace = 0;
      for (let i = 0; i < completions.length; i++) {
        const completion = completions[i];
        if (completion === "" || lineIndex === maxColumns) {
          output += "\r\n";
          lineIndex = 0;
          whitespace = 0;
        } else {
          output += " ".repeat(whitespace);
        }
        if (completion !== "") {
          output += completion;
          whitespace = width - completionsWidth[i];
          lineIndex++;
        } else {
          output += "\r\n";
        }
      }
      if (lineIndex !== 0) output += "\r\n\r\n";
      this[k.kWriteToOutput](output);
      this[k.kRefreshLine]();
    },
    [k.kWordLeft]() {
      if (this.cursor > 0) {
        const leading = this.line.slice(0, this.cursor);
        const reversed = Array.from(leading).reverse().join("");
        const match = /^\s*(?:[^\w\s]+|\w+)?/.exec(reversed);
        this[k.kMoveCursor](-match[0].length);
      }
    },
    [k.kWordRight]() {
      if (this.cursor < this.line.length) {
        const trailing = this.line.slice(this.cursor);
        const match = /^(?:\s+|[^\w\s]+|\w+)\s*/.exec(trailing);
        this[k.kMoveCursor](match[0].length);
      }
    },
    [k.kDeleteLeft]() {
      if (this.cursor > 0 && this.line.length > 0) {
        this[k.kBeforeEdit](this.line, this.cursor);
        const charSize = charLengthLeft(this.line, this.cursor);
        this.line = this.line.slice(0, this.cursor - charSize) + this.line.slice(this.cursor, this.line.length);
        this.cursor -= charSize;
        this[k.kRefreshLine]();
      }
    },
    [k.kDeleteRight]() {
      if (this.cursor < this.line.length) {
        this[k.kBeforeEdit](this.line, this.cursor);
        const charSize = charLengthAt(this.line, this.cursor);
        this.line = this.line.slice(0, this.cursor) + this.line.slice(this.cursor + charSize, this.line.length);
        this[k.kRefreshLine]();
      }
    },
    [k.kDeleteWordLeft]() {
      if (this.cursor > 0) {
        this[k.kBeforeEdit](this.line, this.cursor);
        let leading = this.line.slice(0, this.cursor);
        const reversed = Array.from(leading).reverse().join("");
        const match = /^\s*(?:[^\w\s]+|\w+)?/.exec(reversed);
        leading = leading.slice(0, leading.length - match[0].length);
        this.line = leading + this.line.slice(this.cursor, this.line.length);
        this.cursor = leading.length;
        this[k.kRefreshLine]();
      }
    },
    [k.kDeleteWordRight]() {
      if (this.cursor < this.line.length) {
        this[k.kBeforeEdit](this.line, this.cursor);
        const trailing = this.line.slice(this.cursor);
        const match = /^(?:\s+|\W+|\w+)\s*/.exec(trailing);
        this.line = this.line.slice(0, this.cursor) + trailing.slice(match[0].length);
        this[k.kRefreshLine]();
      }
    },
    [k.kDeleteLineLeft]() {
      this[k.kBeforeEdit](this.line, this.cursor);
      const del = this.line.slice(0, this.cursor);
      this.line = this.line.slice(this.cursor);
      this.cursor = 0;
      this[k.kPushToKillRing](del);
      this[k.kRefreshLine]();
    },
    [k.kDeleteLineRight]() {
      this[k.kBeforeEdit](this.line, this.cursor);
      const del = this.line.slice(this.cursor);
      this.line = this.line.slice(0, this.cursor);
      this[k.kPushToKillRing](del);
      this[k.kRefreshLine]();
    },
    [k.kPushToKillRing](del) {
      if (!del || del === this[k.kKillRing][0]) return;
      this[k.kKillRing].unshift(del);
      this[k.kKillRingCursor] = 0;
      while (this[k.kKillRing].length > kMaxLengthOfKillRing) this[k.kKillRing].pop();
    },
    [k.kYank]() {
      if (this[k.kKillRing].length > 0) {
        this[k.kYanking] = true;
        this[k.kInsertString](this[k.kKillRing][this[k.kKillRingCursor]]);
      }
    },
    [k.kYankPop]() {
      if (!this[k.kYanking]) return;
      if (this[k.kKillRing].length > 1) {
        const lastYank = this[k.kKillRing][this[k.kKillRingCursor]];
        this[k.kKillRingCursor]++;
        if (this[k.kKillRingCursor] >= this[k.kKillRing].length) this[k.kKillRingCursor] = 0;
        const currentYank = this[k.kKillRing][this[k.kKillRingCursor]];
        const head = this.line.slice(0, this.cursor - lastYank.length);
        const tail = this.line.slice(this.cursor);
        this.line = head + currentYank + tail;
        this.cursor = head.length + currentYank.length;
        this[k.kRefreshLine]();
      }
    },
    clearLine() {
      this[k.kMoveCursor](+Infinity);
      this[k.kWriteToOutput]("\r\n");
      this.line = "";
      this.cursor = 0;
      this.prevRows = 0;
    },
    [k.kLine]() {
      const line = this[k.kAddHistory]();
      this[k.kUndoStack] = [];
      this[k.kRedoStack] = [];
      this.clearLine();
      this[k.kOnLine](line);
    },
    [k.kPushToUndoStack](text, cursor) {
      pushEdit(this[k.kUndoStack], text, cursor);
    },
    [k.kUndo]() {
      if (this[k.kUndoStack].length <= 0) return;
      pushEdit(this[k.kRedoStack], this.line, this.cursor);
      const entry = this[k.kUndoStack].pop();
      this.line = entry.text;
      this.cursor = entry.cursor;
      this[k.kRefreshLine]();
    },
    [k.kRedo]() {
      if (this[k.kRedoStack].length <= 0) return;
      pushEdit(this[k.kUndoStack], this.line, this.cursor);
      const entry = this[k.kRedoStack].pop();
      this.line = entry.text;
      this.cursor = entry.cursor;
      this[k.kRefreshLine]();
    },
    [k.kHistoryNext]() {
      if (this.historyIndex >= 0) {
        this[k.kBeforeEdit](this.line, this.cursor);
        const search = this[k.kSubstringSearch] || "";
        let index = this.historyIndex - 1;
        while (index >= 0 && (!this.history[index].startsWith(search) || this.line === this.history[index])) index--;
        this.line = index === -1 ? search : this.history[index];
        this.historyIndex = index;
        this.cursor = this.line.length;
        this[k.kRefreshLine]();
      }
    },
    [k.kHistoryPrev]() {
      if (this.historyIndex < this.history.length && this.history.length) {
        this[k.kBeforeEdit](this.line, this.cursor);
        const search = this[k.kSubstringSearch] || "";
        let index = this.historyIndex + 1;
        while (index < this.history.length &&
          (!this.history[index].startsWith(search) || this.line === this.history[index])) index++;
        this.line = index === this.history.length ? search : this.history[index];
        this.historyIndex = index;
        this.cursor = this.line.length;
        this[k.kRefreshLine]();
      }
    },
    [k.kGetDisplayPos](str) {
      const columns = this.columns;
      const text = stripVTControlCharacters(str).toWellFormed();
      return native.io.displayPosition(text, +columns, +this.tabSize);
    },
    getCursorPos() {
      return this[k.kGetDisplayPos](this[k.kPrompt] + this.line.slice(0, this.cursor));
    },
    [k.kMoveCursor](dx) {
      if (dx === 0) return;
      const oldPos = this.getCursorPos();
      this.cursor += dx;
      if (this.cursor < 0) this.cursor = 0;
      else if (this.cursor > this.line.length) this.cursor = this.line.length;
      const newPos = this.getCursorPos();
      if (oldPos.rows === newPos.rows) moveCursor(this.output, newPos.cols - oldPos.cols, 0);
      else this[k.kRefreshLine]();
    },
    [k.kTtyWrite](s, key) {
      ttyWrite.call(this, k, s, key);
    },
  };
  for (const key of Reflect.ownKeys(methods)) {
    const descriptor = Object.getOwnPropertyDescriptor(methods, key);
    Object.defineProperty(Interface.prototype, key, { ...descriptor, enumerable: false });
  }
}

module.exports = { install };
