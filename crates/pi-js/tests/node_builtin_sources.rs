//! Built-in modules load from bytecode compiled at build time and keep their source text:
//! function text and stack positions come from the files in `src/js`.

use crate::common;

use common::*;

async fn run(body: &str) -> serde_json::Value {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    run_cjs(&runtime, &root, body).await
}

#[tokio::test]
async fn builtin_functions_print_their_source() {
    let actual = run(r#"
const path = require("path").posix;
const { EventEmitter } = require("events");
const { inspect } = require("util");
let frame;
try { path.join(1); } catch (error) { frame = error.stack.split("\n").find((line) => line.includes("at join ")); }
return {
  bootstrap: queueMicrotask.toString(),
  join: path.join.toString(),
  once: EventEmitter.prototype.once.toString(),
  inspect: inspect.toString(),
  frame,
};
"#)
    .await;
    for (key, file) in [
        ("bootstrap", include_str!("../src/js/bootstrap.js")),
        ("join", include_str!("../src/js/path.js")),
        ("once", include_str!("../src/js/events.js")),
        ("inspect", include_str!("../src/js/inspect.js")),
    ] {
        let text = actual[key].as_str().unwrap_or_else(|| panic!("{key}: {}", actual[key]));
        assert!(text.len() > 40 && file.contains(text), "{key} prints text that is not in its file: {text}");
    }
    let frame = actual["frame"].as_str().expect("a join frame");
    let position = frame.strip_prefix("    at join (node:path:").and_then(|rest| rest.strip_suffix(')'));
    let line = position.and_then(|position| position.split_once(':')).and_then(|(line, _)| line.parse::<usize>().ok());
    let text = line.and_then(|line| include_str!("../src/js/path.js").lines().nth(line - 1));
    assert!(text.is_some_and(|text| text.contains("validateString(arg")), "{frame} points at {text:?}");
}
