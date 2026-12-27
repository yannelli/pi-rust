//! Hook diagnostics and module identity compared with Node 22.22.2.
use crate::common::{run_cjs_within, runtime, tempdir, write};
use serde_json::json;

#[tokio::test]
async fn loader_errors_name_the_hook_and_validate_attributes() {
    let (_dir, root) = tempdir();
    write(
        &root,
        "validate.mjs",
        r#"
export function resolve(name, context, next) {
  if (name === "test:undefined") return;
  if (name === "test:invalid") return { url: "relative", shortCircuit: true };
  if (name === "test:incomplete") return { url: name };
  if (name.startsWith("test:")) return { url: name, shortCircuit: true };
  return next(name, context);
}
export function load(url, context, next) {
  if (url === "test:source") return { format: "module", source: [], shortCircuit: true };
  if (url === "test:format") return { format: "bogus", source: "", shortCircuit: true };
  return next(url, context);
}
"#,
    );
    write(
        &root,
        "hello.json",
        r#"
{"value":68}
"#,
    );
    write(
        &root,
        "json.mjs",
        r#"
import json from './hello.json' with {type:'json'};export default json.value
"#,
    );
    let (runtime, capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const stage = step => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
const base = require("url").pathToFileURL(__filename);
stage("register");
require("module").register("./validate.mjs", base);
const out = [];
async function check(name, attributes = {}) {
  stage(name);
  try {
    const value = await import(name, { with: attributes });
    out.push(value.default);
  } catch (error) {
    const message = error.message.replace(new URL("./", base).href, "").replace(__filename, "entry");
    out.push([error.name, error.code, message]);
  }
}
for (const name of ["undefined", "invalid", "incomplete", "source", "format", "scheme"]) await check("test:" + name);
await check("./hello.json");
await check("./hello.json", { type: "bad" });
await check("./json.mjs", { type: "json" });
await check("./json.mjs");
await check("missing-pkg-123/foo");
return out;
"#,
        20,
    )
    .await;
    assert_eq!(
        actual,
        json!([
            [
                "TypeError",
                "ERR_INVALID_RETURN_VALUE",
                "Expected an object to be returned from the \"./validate.mjs 'resolve' hook's nextResolve()\" function but got undefined."
            ],
            [
                "TypeError",
                "ERR_INVALID_RETURN_PROPERTY_VALUE",
                "Expected a URL string to be returned for the \"url\" from the \"./validate.mjs 'resolve'\" hook but got type string ('relative')."
            ],
            [
                "Error",
                "ERR_LOADER_CHAIN_INCOMPLETE",
                "\"./validate.mjs 'resolve'\" did not call the next hook in its chain and did not explicitly signal a short circuit. If this is intentional, include `shortCircuit: true` in the hook's return."
            ],
            [
                "TypeError",
                "ERR_INVALID_RETURN_PROPERTY_VALUE",
                "Expected a string, an ArrayBuffer, or a TypedArray to be returned for the \"source\" from the \"./validate.mjs 'load'\" hook but got an instance of Array."
            ],
            ["RangeError", "ERR_UNKNOWN_MODULE_FORMAT", "Unknown module format: bogus for URL test:format"],
            [
                "Error",
                "ERR_UNSUPPORTED_ESM_URL_SCHEME",
                "Only URLs with a scheme in: file, data, and node are supported by the default ESM loader. Received protocol 'test:'"
            ],
            [
                "TypeError",
                "ERR_IMPORT_ATTRIBUTE_MISSING",
                "Module \"hello.json\" needs an import attribute of \"type: json\""
            ],
            [
                "TypeError",
                "ERR_IMPORT_ATTRIBUTE_UNSUPPORTED",
                "Import attribute \"type\" with value \"bad\" is not supported in hello.json"
            ],
            ["TypeError", "ERR_IMPORT_ATTRIBUTE_TYPE_INCOMPATIBLE", "Module \"json.mjs\" is not of type \"json\""],
            68,
            ["Error", "ERR_MODULE_NOT_FOUND", "Cannot find package 'missing-pkg-123' imported from entry"]
        ])
    );
    assert!(capture.uncaught.lock().unwrap().is_empty());
}

#[tokio::test]
async fn registered_imports_keep_query_strings_and_share_failed_jobs() {
    let (_dir, root) = tempdir();
    write(
        &root,
        "edge.mjs",
        r#"
let calls = 0;
export function resolve(name, context, next) {
  if (name.startsWith("edge:")) return { url: name, shortCircuit: true };
  return next(name, context);
}
export function load(url, context, next) {
  if (!url.startsWith("edge:")) return next(url, context);
  const result = { format: "module", shortCircuit: true };
  if (url === "edge:invalid") return { ...result, source:"export const x = ;" };
  if (url === "edge:failed") return { ...result, source:"import './missing.mjs';" };
  if (url === "edge:link") return { ...result, source:"import {x} from 'edge:ok';" };
  if (url === "edge:runtime") return { ...result, source:"throw new Error('boom');" };
  return { ...result, source:'export default '+ ++calls };
}
"#,
    );
    write(
        &root,
        "query.mjs",
        r#"
export default [import.meta.url.split('/').pop(), import.meta.filename.split(/[\\/]/).pop(),import.meta.resolve('./invalid.mjs').endsWith('/invalid.mjs')];
"#,
    );
    let (runtime, capture) = runtime(&root);
    let actual = run_cjs_within(&runtime, &root, r#"
const stage = step => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("register");
require("module").register("./edge.mjs", require("url").pathToFileURL(__filename));
const out = [];
for (const key of ["edge:invalid", "edge:failed", "edge:link", "edge:runtime", "edge:ok", "./query.mjs?1", "./query.mjs?2#x", "./query.mjs"]) {
  stage(key);
  const get = () => import(key).catch(error => error);
  const [a, b] = await Promise.all([get(), get()]);
  const c = await get();
  out.push([a === b, a === c, a.code ?? a.name ?? a.default]);
}
return out;
"#, 20).await;
    assert_eq!(
        actual,
        json!([
            [true, true, "SyntaxError"],
            [true, true, "ERR_UNSUPPORTED_RESOLVE_REQUEST"],
            [true, true, "SyntaxError"],
            [true, true, "Error"],
            [true, true, 1],
            [true, true, ["query.mjs?1", "query.mjs", true]],
            [true, true, ["query.mjs?2#x", "query.mjs", true]],
            [true, true, ["query.mjs", "query.mjs", true]]
        ])
    );
    assert!(capture.uncaught.lock().unwrap().is_empty());
}

#[tokio::test]
async fn loader_uses_registered_sources_instead_of_stale_files() {
    let (_dir, root) = tempdir();
    let (runtime, capture) = runtime(&root);
    write(&root, "child.mjs", "throw Error('stale child');");
    runtime.register_source_files([(
        root.join("loader.mjs"),
        "export function load(url, ctx, next) { return next(url, ctx); }".into(),
    )]);
    run_cjs_within(
        &runtime,
        &root,
        r#"
require("fs").appendFileSync(require("path").join(__dirname, "stage"), "register\n");
require("module").register("./loader.mjs", require("url").pathToFileURL(__filename));
return null;
"#,
        20,
    )
    .await;
    runtime.register_source_files([
        (root.join("child.mjs"), "export const value = 42;".into()),
        (root.join("entry.mjs"), "export { value } from './child.mjs';".into()),
    ]);
    write(&root, "stage", "import registered entry");
    let module = tokio::time::timeout(std::time::Duration::from_secs(20), runtime.import("./entry.mjs"))
        .await
        .expect("import registered entry timed out")
        .unwrap();
    assert_eq!(module.get("value").await.unwrap().into_json(), json!(42));
    assert!(capture.uncaught.lock().unwrap().is_empty());
}
