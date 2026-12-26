//! Host entry points and attributed imports after module.register.
use crate::common::{run_cjs_within, runtime, tempdir, write};
use serde_json::json;
use std::time::Duration;

#[tokio::test]
async fn inline_modules_use_registered_hooks() {
    let (_dir, root) = tempdir();
    write(
        &root,
        "hook.mjs",
        r#"
export function resolve(name, context, next) {
  if (name === "hook:x") return { url: name, shortCircuit: true };
  return next(name, context);
}
export async function load(url, context, next) {
  if (url !== "hook:x") return next(url, context);
  await new Promise(resolve => setImmediate(resolve));
  return { format: "module", source: "export default 42", shortCircuit: true };
}
"#,
    );
    let (runtime, _capture) = runtime(&root);
    runtime.eval_module("warm.mjs", "export default 17;").await.unwrap();
    run_cjs_within(
        &runtime,
        &root,
        r#"
require("fs").appendFileSync(require("path").join(__dirname, "stage"), "register\\n");
require("module").register("./hook.mjs", require("url").pathToFileURL(__filename));
return null;
"#,
        20,
    )
    .await;
    write(&root, "stage", "warm entry");
    let warm = tokio::time::timeout(Duration::from_secs(20), runtime.import("./warm.mjs"))
        .await
        .expect("warm entry timed out")
        .unwrap();
    assert_eq!(warm.get("default").await.unwrap().into_json(), json!(17));
    write(&root, "stage", "inline entry");
    let module = tokio::time::timeout(
        Duration::from_secs(20),
        runtime.eval_module("inline.mjs", "import x from 'hook:x'; export default x;"),
    )
    .await
    .expect("inline entry timed out")
    .unwrap();
    assert_eq!(module.get("default").await.unwrap().into_json(), json!(42));
}

#[tokio::test]
async fn inline_evaluation_prepares_only_the_dependencies() {
    let (_dir, root) = tempdir();
    write(
        &root,
        "hooks.mjs",
        r#"
export async function resolve(specifier, {parentURL}) {
  if (!parentURL.endsWith("/[eval1]") || specifier !== "entry:child") throw new Error(specifier);
  return {url: specifier, shortCircuit: true};
}
export async function load(url) {
  if (url !== "entry:child") throw new Error(url);
  return {format: "module", source: "export default 42", shortCircuit: true};
}
"#,
    );
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const path = require("path");
const stage = step => require("fs").appendFileSync(path.join(__dirname, "stage"), step + "\n");
stage("register");
require("module").register("./hooks.mjs", require("url").pathToFileURL(__filename));
stage("evaluate");
const entry = path.join(__dirname, "[eval1]");
return __pi_internal.evaluateWithHooks(entry, "import 'entry:child'", () => {
  stage("prepared");
  return __pi_internal.hookLoad("entry:child").source;
});
"#,
        20,
    )
    .await;
    assert_eq!(actual, json!("export default 42"));
}

#[tokio::test]
async fn meta_resolves_missing_files_but_import_still_fails() {
    let (_dir, root) = tempdir();
    write(&root, "dir/x.mjs", "export default 1;");
    write(
        &root,
        "resolve.mjs",
        r#"
export function resolve(name) {
  try { return import.meta.resolve(name) } catch (error) { return error.code }
}
"#,
    );
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const stage = step => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("resolve");
const {resolve} = await import("./resolve.mjs");
const check = () => [resolve("./missing.mjs?q#part").endsWith("/missing.mjs?q#part"),
  resolve("data:text/javascript,x"), resolve("missing-test-package"), resolve("node:missing"),
  resolve("./dir/x").endsWith("/dir/x"), resolve("./dir%2Fx.mjs"), resolve("./dir%5cx.mjs"),
  resolve("./x?q=%2F").endsWith("/x?q=%2F")];
const plain = check();
stage("import");
const missing = await import("./missing.mjs").catch(e => e.code);
stage("register");
require("module").register("data:text/javascript,export%20{}");
return [plain, missing, check()];
"#,
        20,
    )
    .await;
    let expected = json!([
        true,
        "data:text/javascript,x",
        "ERR_MODULE_NOT_FOUND",
        "node:missing",
        true,
        "ERR_INVALID_MODULE_SPECIFIER",
        "ERR_INVALID_MODULE_SPECIFIER",
        true
    ]);
    assert_eq!(actual, json!([expected, "ERR_MODULE_NOT_FOUND", expected]));
}

#[tokio::test]
async fn missing_package_files_keep_the_resolved_url() {
    let (_dir, root) = tempdir();
    write(&root, "node_modules/plain/package.json", "{}");
    write(&root, "node_modules/mapped/package.json", r#"{"exports":{"./x":"./missing.js"}}"#);
    write(&root, "node_modules/bare/other.js", "");
    write(&root, "entry.mjs", "export const resolve = import.meta.resolve; export const load = name => import(name);");
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const path = require("path");
const {pathToFileURL} = require("url");
const stage = step => require("fs").appendFileSync(path.join(__dirname, "stage"), step + "\n");
stage("entry");
const {resolve, load} = await import("./entry.mjs");
const results = [];
for (const mode of ["plain", "registered"]) {
  stage(mode);
  if (mode === "registered") require("module").register("data:text/javascript,export%20{}");
  for (const [request, target] of [["plain/missing.mjs","plain/missing.mjs"],["mapped/x","mapped/missing.js"],["bare/x","bare/x"]]) {
    stage(request);
    const file = path.join(__dirname, "node_modules", target);
    const expected = pathToFileURL(file).href;
    const parent = path.join(__dirname, "entry.mjs");
    const error = await load(request).catch(e => e);
    results.push([resolve(request) === expected, error.url === expected, error.code,
      error.message === "Cannot find module '" + file + "' imported from " + parent]);
  }
}
return results;
"#,
        20,
    )
    .await;
    assert_eq!(actual, json!(vec![json!([true, true, "ERR_MODULE_NOT_FOUND", true]); 6]));
}

#[tokio::test]
async fn shutdown_releases_blocked_registration() {
    let (_dir, root) = tempdir();
    write(
        &root,
        "wait.mjs",
        r#"
import { writeFileSync } from "node:fs";
export async function initialize() {
  writeFileSync(new URL("./stage", import.meta.url), "blocked");
  await new Promise(() => {});
}
"#,
    );
    let (runtime, _capture) = runtime(&root);
    let handle = runtime.handle();
    let registration = tokio::spawn(async move {
        handle
            .eval_module(
                "register.mjs",
                r#"import { register } from "node:module"; register("./wait.mjs", import.meta.url);"#,
            )
            .await
    });
    let ready = tokio::time::timeout(Duration::from_secs(10), async {
        while !registration.is_finished()
            && std::fs::read_to_string(root.join("stage")).unwrap_or_default() != "blocked"
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    let handle = runtime.handle();
    let (done, wait) = std::sync::mpsc::channel();
    let blocked = !registration.is_finished();
    let thread = std::thread::spawn(move || {
        drop(runtime);
        let _ = done.send(());
    });
    let result = wait.recv_timeout(Duration::from_secs(3));
    if result.is_err() {
        handle.interrupt();
    }
    thread.join().unwrap();
    ready.expect("initializer did not write the stage marker");
    assert!(blocked, "registration ended before shutdown: {:?}", registration.await);
    result.expect("runtime drop hung during module.register");
}

#[tokio::test]
async fn dynamic_import_reuses_a_static_json_dependency() {
    let (_dir, root) = tempdir();
    write(&root, "wrap.mjs", "import value from './v.json' with { type: 'json' }; export default value;");
    write(&root, "v.json", "{}");
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const stage = step => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("register");
require("module").register("data:text/javascript,export%20{}");
stage("static");
const a = await import("./wrap.mjs");
stage("dynamic");
const b = await import("./v.json", { with: { type: "json" } });
return a.default === b.default;
"#,
        20,
    )
    .await;
    assert_eq!(actual, json!(true));
}

#[tokio::test]
async fn static_edges_use_resolved_import_types() {
    let (_dir, root) = tempdir();
    write(
        &root,
        "attrs.mjs",
        r#"
export function resolve(name, context, next) {
  if (name === "test:data") return { url: name, importAttributes: { type: "json" }, shortCircuit: true };
  if (name === "test:typed" || name === "test:json") return { url: name, shortCircuit: true };
  return next(name, context);
}
export function load(url, context, next) {
  if (url === "test:data") return { format: "json", source: "{}", shortCircuit: true };
  const { type } = context.importAttributes;
  if (url === "test:json") return { format: "json", source: JSON.stringify({ type }), shortCircuit: true };
  if (url === "test:typed") {
    const source = `export { default } from "test:json" with { type: "${type}" };
      export const meta = import.meta, nested = () => import.meta;`;
    return { format: "module", source, shortCircuit: true };
  }
  return next(url, context);
}
"#,
    );
    write(
        &root,
        "wrap.mjs",
        r#"
import value from 'test:data';
import a from 'test:typed' with {type:'a'};
import b from 'test:typed' with {type:'b'};
export {a,b}; export default value;
"#,
    );
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const stage = step => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("register");
require("module").register("./attrs.mjs", require("url").pathToFileURL(__filename));
stage("static");
const a = await import("./wrap.mjs");
stage("dynamic");
const b = await import("test:data");
const x = await import("test:typed", { with: { type: "a" } });
const y = await import("test:typed", { with: { type: "b" } });
return [a.default === b.default, a.a.type, a.b.type, a.a === a.b,
  x.meta === y.meta, x.nested() === x.meta, y.nested() === y.meta];
"#,
        20,
    )
    .await;
    assert_eq!(actual, json!([true, "a", "b", false, false, true, true]));
}
