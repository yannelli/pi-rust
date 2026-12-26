// Node's ReportFatalException (src/node_errors.cc) for the `node` command line (runner.rs): what
// it prints on stderr for an error that ends the process.
const kUnderlineBufsize = 1020;

module.exports = function setup(process, evalSources) {
  // ReportFatalException: the source line and caret above an Error, or printed at once for any
  // other value, then the inspected error or the value as a string, then the version.
  function report(error, site) {
    if (site === null) site = creationSite(error);
    const header = typeof site === "string" ? site : site === undefined ? undefined : exceptionLine(site);
    const isObject = error !== null && (typeof error === "object" || typeof error === "function");
    let arrow;
    if (header !== undefined) {
      if (isObject && Error.isError(error)) arrow = header;
      else write(`\n${header}`);
    }
    let trace;
    if (isObject) {
      try {
        trace = error.stack;
      } catch {}
      trace = afterInspector(error, trace);
      // QuickJS places frames in the code the loader ran, which it may have wrapped or transpiled.
      if (typeof trace === "string") {
        if (evalSources.size && trace.startsWith("SyntaxError: ")) arrow = syntaxLine(trace) ?? arrow;
        trace = native.process.remapStack(trace);
      }
    }
    let text;
    if (trace !== undefined && String(trace).length > 0) {
      text = arrow === undefined ? `${trace}\n` : `${arrow}\n${trace}\n`;
    } else {
      let message;
      let name;
      if (isObject) {
        try {
          message = error.message;
          name = error.name;
        } catch {}
      }
      if (message === undefined || name === undefined) {
        text = `${valueText(error)}\n`;
      } else {
        text = arrow === undefined ? `${name}: ${message}\n` : `${arrow}\n${name}: ${message}\n`;
      }
      const argv0 = require("path").parse(process.argv0 || "node").name || "node";
      text += `(Use \`${argv0} --trace-uncaught ...\` to show where the exception was thrown)\n`;
    }
    write(`${text}\nNode.js ${process.version}\n`);
  }

  function afterInspector(error, originalStack) {
    let useColors = true;
    if (process.platform === "win32") {
      const version = require("os").release().split(".", 3).map(Number);
      if (version[0] !== 10 || version[2] < 14393) useColors = false;
    }
    const { inspect } = require("util");
    const colors = useColors && (shouldColorize(process.stderr) || inspect.defaultOptions.colors);
    try {
      return inspect(error, { colors, customInspect: false, depth: Math.max(inspect.defaultOptions.depth, 5) });
    } catch {
      return originalStack;
    }
  }

  // A compile error has a bare source location rather than a frame that threw.
  function syntaxLine(trace) {
    const match = /^SyntaxError: (.+)\n    at (.+):(\d+):(\d+)(?:\n|$)/.exec(trace);
    if (!match || !evalSources.has(match[2])) return;
    const [, message, file] = match;
    const site = native.process.sourcePosition(file, Number(match[3]), Number(match[4]));
    if (!site) return;
    const source = evalSources.get(file).split("\n")[site[1] - 1];
    if (source === undefined) return;
    const bytes = Buffer.from(source);
    if (message === "Missing initializer in const declaration") {
      const name = /[$\p{ID_Continue}]+$/u.exec(bytes.subarray(0, site[2] - 1).toString())?.[0];
      if (name) {
        site[2] -= Buffer.byteLength(name);
        return exceptionLine(site, name.length);
      }
    }
    if (message === "Unexpected reserved word") {
      const word = /^\w+/.exec(bytes.subarray(site[2] - 1).toString())?.[0];
      if (word) return exceptionLine(site, word.length);
    }
    return exceptionLine(site, message === "Unexpected end of input" ? 0 : 1, true);
  }

  // GetErrorSource: `file:line`, the line, and a caret under the column.
  function exceptionLine([file, line, column], width = 1, syntax = false) {
    const source = sourceText(file);
    let sourceLine = source?.split("\n")[line - 1];
    if (sourceLine === undefined) return undefined;
    if (sourceLine.endsWith("\r")) sourceLine = sourceLine.slice(0, -1);
    if (sourceLine.includes("node-do-not-add-exception-line")) return undefined;
    const header = `${displayName(file, source, syntax)}:${line}\n${sourceLine}\n`;
    // V8 counts the column in UTF-16 units and Node walks that many bytes of the UTF-8 line;
    // QuickJS counts bytes.
    const bytes = Buffer.from(sourceLine, "utf8");
    const start = bytes.subarray(0, column - 1).toString("utf8").length;
    const end = start + width;
    if (end > bytes.length) return header;
    let underline = "";
    for (let i = 0; i < start && bytes[i] !== 0 && underline.length < kUnderlineBufsize; i++) {
      underline += bytes[i] === 0x09 ? "\t" : " ";
    }
    for (let i = start; i < end && bytes[i] !== 0 && underline.length < kUnderlineBufsize; i++) underline += "^";
    return `${header}${underline}\n`;
  }

  function sourceText(file) {
    if (evalSources.has(file)) return evalSources.get(file);
    if (file.startsWith("node:")) return native.builtins.source(file.slice(5), true) ?? undefined;
    try {
      const text = require("fs").readFileSync(file, "utf8");
      return text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
    } catch {
      return undefined;
    }
  }

  // V8 names an ES module by its URL.
  function displayName(file, source, syntax = false) {
    if (evalSources.has(file)) {
      if (internal.commandLine?.stripped != null && !syntax) return "[eval]";
      return file.endsWith("[eval1]") ? require("url").pathToFileURL(file).href : file;
    }
    if (file.startsWith("node:")) return file;
    try {
      if (native.modules.detectFormat(file, source) === "module") return require("url").pathToFileURL(file).href;
    } catch {}
    return file;
  }

  // V8's message location for an error passed on later: the top frame of the stack captured when
  // the error was made; for any other value, the code that passed it on.
  function creationSite(error) {
    let stack;
    try {
      if (Error.isError(error)) stack = error.stack;
    } catch {}
    return frameSite(stack, 0) ?? frameSite(new Error().stack, 1);
  }

  function frameSite(stack, skip) {
    if (typeof stack !== "string") return undefined;
    for (const line of stack.split("\n")) {
      const match = /^\s*at (?:.*? \()?(.+?):(\d+):(\d+)\)?$/.exec(line);
      if (!match || skip-- > 0) continue;
      return native.process.sourcePosition(match[1], Number(match[2]), Number(match[3])) ?? undefined;
    }
    return undefined;
  }

  report.unsettled = (file, offset) => {
    const before = Buffer.from(evalSources.get(file)).subarray(0, offset);
    const line = before.toString().split("\n").length;
    const column = offset - before.lastIndexOf(10);
    write(`Warning: Detected unsettled top-level await at ${exceptionLine([file, line, column])}\n\n\n`);
  };
  return report;
};

// lib/internal/util/colors.js shouldColorize with internal/tty.js getColorDepth for FORCE_COLOR.
function shouldColorize(stream) {
  const force = process.env.FORCE_COLOR;
  if (force !== undefined) return ["", "1", "true", "2", "3"].includes(force);
  return !!stream?.isTTY && (typeof stream.getColorDepth === "function" ? stream.getColorDepth() > 2 : true);
}

// node::Utf8Value of a value that is not an object: its string, or nothing for a symbol.
function valueText(value) {
  try {
    return typeof value === "symbol" ? "" : String(value);
  } catch {
    return "";
  }
}

function write(text) {
  native.io.writeText("stderr", text);
}
