use crate::common::*;

const EDITING_SCRIPT: &str = r#"
process.env.TERM = "xterm-256color";
const { PassThrough } = require("stream");
const { once } = require("events");
const { writeFileSync } = require("fs");
const stage = name => writeFileSync("stage", name);
const options = () => ({ input: new PassThrough(), output: new PassThrough(), terminal: true, prompt: "" });
const results = [];
stage("callback completion");
const rl = require("readline").createInterface({
  ...options(), history: ["beta", "alphabet", "alpha"],
  completer: (line, done) => done(null, [["alpine", "alpha"], line]),
});
const key = (name, flags = {}) => rl.write(null, { name, ...flags });
const save = () => results.push([rl.line, rl.cursor]);
rl.write("al");
key("tab");
save();
key("up");
save();
key("down");
save();
stage("kill ring");
key("u", { ctrl: true });
rl.write("new");
key("u", { ctrl: true });
key("y", { ctrl: true });
save();
key("y", { meta: true });
save();
rl.write("!");
key("_", { sequence: "\x1f" });
save();
key("^", { sequence: "\x1e" });
save();
rl.clearLine();
rl.write("a\u05b0\u{1fae8}漢");
results.push(rl.getCursorPos());
rl.output.columns = 5;
for (const text of ["abcd漢", "abcd\u{1d160}", "a\t漢\nabc\u{1d15e}", "abcd\ud800"]) {
  rl.line = text;
  rl.cursor = text.length;
  results.push(rl.getCursorPos());
}
rl.close();
stage("promise completion");
const asyncRl = require("readline/promises").createInterface({
  ...options(), completer: async line => [["other"], line],
});
asyncRl.write("ot");
const resumed = once(asyncRl, "resume");
asyncRl.write(null, { name: "tab" });
await resumed;
results.push([asyncRl.line, asyncRl.cursor]);
asyncRl.close();
stage("split UTF-8");
const pipe = require("readline").createInterface({ ...options(), terminal: false });
const tty = require("readline").createInterface(options());
const lines = Promise.all([once(pipe, "line"), once(tty, "line")]);
const a = Buffer.from("漢\n"), b = Buffer.from("🌙\n");
pipe.input.write(a.subarray(0, 1));
tty.input.write(b.subarray(0, 2));
pipe.input.write(a.subarray(1));
tty.input.write(b.subarray(2));
results.push(await lines);
pipe.close();
tty.close();
return results;
"#;

#[tokio::test]
async fn completion_history_kill_ring_and_undo_match_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(&runtime, &root, EDITING_SCRIPT, 20).await;
    assert_eq!(
        actual,
        serde_json::json!([
            ["alp", 3], ["alphabet", 8], ["alp", 3], ["new", 3], ["alp", 3],
            ["alp", 3], ["alp!", 4], {"cols": 5, "rows": 0}, {"cols": 2, "rows": 1},
            {"cols": 2, "rows": 1}, {"cols": 0, "rows": 3}, {"cols": 0, "rows": 1}, ["other", 5],
            [["漢"], ["🌙"]]
        ])
    );
}

#[tokio::test]
async fn readline_captures_the_decoder_at_import() {
    const SCRIPT: &str = r#"
const { PassThrough } = require("stream");
const decoder = require("string_decoder");
let calls = 0;
decoder.StringDecoder = class extends decoder.StringDecoder {
  constructor(...args) { super(...args); calls++; }
};
const { createInterface } = require("readline");
for (const terminal of [false, true]) {
  createInterface({ input: new PassThrough(), output: new PassThrough(), terminal }).close();
}
return calls;
"#;
    for (preload, calls) in [("", 2), ("require('readline');", 0)] {
        let (_dir, root) = tempdir();
        let (runtime, _capture) = runtime(&root);
        assert_eq!(run_cjs(&runtime, &root, &format!("{preload}{SCRIPT}")).await, calls);
    }
}

#[tokio::test]
async fn terminal_signals_and_question_errors_match_node() {
    const SCRIPT: &str = r#"
const { createInterface } = require("readline/promises");
const { PassThrough } = require("stream");
const results = [];
for (const name of ["c", "d", "z"]) {
  const rl = createInterface({ input: new PassThrough(), output: new PassThrough(), terminal: true });
  for (const event of ["close", "SIGTSTP", "SIGCONT"]) rl.on(event, () => results.push(event));
  const answer = rl.question("?").catch(e => [e.name, e.code, e.message]);
  rl.write(null, { name, ctrl: true });
  if (name === "z") rl.write("yes\n");
  results.push(await answer);
  rl.close();
}
return results;
"#;
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(&runtime, &root, SCRIPT, 10).await;
    let mut expected = serde_json::json!([
        "close",
        ["AbortError", "ABORT_ERR", "Aborted with Ctrl+C"],
        "close",
        ["AbortError", "ABORT_ERR", "Aborted with Ctrl+D"]
    ]);
    let events = expected.as_array_mut().unwrap();
    if !cfg!(windows) {
        events.push("SIGTSTP".into());
    }
    events.extend([serde_json::json!("yes"), serde_json::json!("close")]);
    assert_eq!(actual, expected);
}

#[tokio::test]
async fn closed_interfaces_ignore_pending_completions() {
    const SCRIPT: &str = r#"
process.env.TERM = "xterm";
const { PassThrough } = require("stream");
const results = [];
for (const promises of [false, true]) {
  let finish;
  const completer = promises ? () => new Promise(resolve => finish = resolve)
    : (line, cb) => finish = value => cb(null, value);
  const rl = require(promises ? "readline/promises" : "readline").createInterface({
    input: new PassThrough(), output: new PassThrough(), terminal: true, completer
  });
  rl.write(null, { name: "tab" });
  rl.close();
  finish([["late"], ""]);
  await Promise.resolve();
  results.push([rl.paused, rl.line]);
}
return results;
"#;
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    assert_eq!(run_cjs(&runtime, &root, SCRIPT).await, serde_json::json!([[true, ""], [true, ""]]));
}

#[tokio::test]
async fn redo_history_is_bounded_across_repeated_edits() {
    const SCRIPT: &str = r#"
const { PassThrough } = require("stream");
const rl = require("readline/promises").createInterface({ input: new PassThrough(), terminal: true });
for (let i = 0; i <= 2048; i++) {
  rl.write(String(i));
  rl.write(null, { sequence: "\x1f" });
}
for (let i = 0; i <= 2048; i++) rl.write(null, { sequence: "\x1e" });
rl.close();
return rl.line;
"#;
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    assert_eq!(run_cjs_within(&runtime, &root, SCRIPT, 20).await, "1");
}
