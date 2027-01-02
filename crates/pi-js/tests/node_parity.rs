//! Expected values come from running each CommonJS function body on Node 22.22.2.

use crate::common::{assert_same_keys, run_cjs_within, runtime, tempdir};

mod assertions;
mod blob;
mod buffer;
mod console;
mod diagnostics;
mod events;
mod headers;
mod inspect;
mod paths;
mod performance;
mod query;
mod readable;
mod readline;
mod requests;
mod timers;
mod url;
mod util;
mod web;
mod webstreams;
mod writable;

async fn check(script: &str, expected: serde_json::Value) {
    let (_dir, root) = tempdir();
    let (runtime, capture) = runtime(&root);
    let actual = run_cjs_within(&runtime, &root, script, 20).await;
    assert_same_keys(&actual, &expected);
    let uncaught = capture.uncaught.lock().unwrap();
    assert!(uncaught.is_empty(), "unexpected script errors: {uncaught:?}");
}
