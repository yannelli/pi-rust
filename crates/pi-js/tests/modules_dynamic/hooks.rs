//! Imports re-entered while module.register hooks settle.

use crate::common::{run_cjs_within, runtime, tempdir, write};
use serde_json::json;

#[tokio::test]
async fn nested_imports_join_static_dependencies() {
    let (_dir, root) = tempdir();
    write(
        &root,
        "hooks.mjs",
        r#"
export function resolve(specifier, context, next) {
  if (specifier !== "./end.mjs" && specifier !== "./absent.mjs") return next(specifier, context);
  return (async () => { await 0; return next(specifier, context); })();
}

export function load(url, context, next) {
  if (!url.endsWith("/delayed.mjs")) return next(url, context);
  return (async () => { await 0; return next(url, context); })();
}
"#,
    );
    write(&root, "parent.mjs", "export { token } from './child.mjs';");
    write(&root, "child.mjs", "import './end.mjs'; export const token = {};");
    write(&root, "end.mjs", "export {};");
    write(&root, "top.mjs", "export { token } from './delayed.mjs';");
    write(&root, "delayed.mjs", "globalThis.runs = (globalThis.runs || 0) + 1; export const token = {};");
    write(&root, "failed.mjs", "import './shared.mjs';");
    write(&root, "sibling.mjs", "import './shared.mjs';");
    write(&root, "shared.mjs", "import './absent.mjs';");
    write(&root, "link.mjs", "import { absent } from './empty.mjs';");
    write(&root, "empty.mjs", "export {};");
    write(&root, "warm.mjs", "import './required.mjs';");
    write(&root, "required.mjs", "export const value=1;");
    let (runtime, capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const stage = name => require("fs").appendFileSync(require("path").join(__dirname, "stage"), name + "\n");
const out = [];
stage("require graph");
require("./warm.mjs");
let turn = 0;
const warm = import("./required.mjs").then(() => out.push(turn));
for (; turn < 10;) { await 0; turn++; }
await warm;
stage("link error");
const load = file => import(file).catch(error => error);
const err = await load("./link.mjs");
out.push(err.name, err === await load("./link.mjs"));
stage("register");
require("module").register("./hooks.mjs", require("url").pathToFileURL(__filename));
stage("resolve");
const [parent, child] = await Promise.all([import("./parent.mjs"), import("./child.mjs")]);
out.push(parent.token === child.token);
stage("load");
const [top, delayed] = await Promise.all([import("./top.mjs"), import("./delayed.mjs")]);
out.push(top.token === delayed.token, globalThis.runs);
stage("dependency failure");
const [a, b] = await Promise.all([load("./failed.mjs"), load("./shared.mjs")]);
out.push(a.code, b.code, a === b, a === await load("./sibling.mjs"), a === await load("./failed.mjs"));
return out;
"#,
        20,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(
        actual,
        json!([
            6,
            "SyntaxError",
            true,
            true,
            true,
            1,
            "ERR_MODULE_NOT_FOUND",
            "ERR_MODULE_NOT_FOUND",
            true,
            true,
            true
        ])
    );
    runtime.idle().await.unwrap();
    assert!(capture.uncaught.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_hook_failure_reaches_both_importers_once() {
    let (_dir, root) = tempdir();
    write(
        &root,
        "hooks.mjs",
        r#"
export function resolve(name, context, next) {
  if (name === "./missing.mjs") return (async () => {
    await 0;
    return next(name, context);
  })();
  return next(name, context);
}
"#,
    );
    write(&root, "source.mjs", "import './missing.mjs'; export default 1;");
    let (runtime, capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
require("fs").appendFileSync(require("path").join(__dirname, "stage"), "register\n");
require("module").register("./hooks.mjs", require("url").pathToFileURL(__filename));
require("fs").appendFileSync(require("path").join(__dirname, "stage"), "import\n");
const load = () => import("./source.mjs").catch(error => error);
const [a, b] = await Promise.all([load(), load()]);
return [a.code, b.code, a === b];
"#,
        20,
    )
    .await;
    assert_eq!(actual, json!(["ERR_MODULE_NOT_FOUND", "ERR_MODULE_NOT_FOUND", true]));
    runtime.idle().await.unwrap();
    assert!(capture.uncaught.lock().unwrap().is_empty());
}

#[tokio::test]
async fn caught_require_does_not_change_the_outer_hook_failure() {
    let (_dir, root) = tempdir();
    write(&root, "bad.mjs", "import './missing.mjs';");
    write(&root, "normal.mjs", "export {};");
    write(&root, "outer.mjs", "export {};");
    write(
        &root,
        "hooks.mjs",
        r#"
import { createRequire } from "node:module";
const load = createRequire(import.meta.url);
export function loadModule(url, context, next) {
  if (url.endsWith("/outer.mjs")) {
    try { load("./bad.mjs"); } catch {}
  }
  if (url.endsWith("/normal.mjs") || url.endsWith("/outer.mjs")) throw new Error("outer load");
  return next(url, context);
}
export { loadModule as load };
"#,
    );
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const stage = file => require("fs").appendFileSync(require("path").join(__dirname, "stage"), file + "\n");
stage("register");
require("module").register("./hooks.mjs", require("url").pathToFileURL(__filename));
async function rejection(file) {
  stage(file);
  let turn = 0;
  const p = import(file).catch(error => [turn, error.message]);
  while (turn < 24) { await 0; turn++; }
  return p;
}
const a = await rejection("./normal.mjs");
const b = await rejection("./outer.mjs");
return [a[0] === b[0], a[1], b[1]];
"#,
        20,
    )
    .await;
    assert_eq!(actual, json!([true, "outer load", "outer load"]));
}
