//! Independent hook requests, cache hits and CommonJS entries.
use crate::common::{run_cjs_within, runtime, tempdir, write};
use serde_json::json;

#[tokio::test]
async fn sibling_load_can_release_a_pending_resolve() {
    let (_dir, root) = tempdir();
    write(&root, "a.mjs", "export const a = 40;");
    write(&root, "b.mjs", "export const b = 2;");
    write(&root, "ab.mjs", "import { a } from './a.mjs'; import { b } from './b.mjs'; export default a + b;");
    write(
        &root,
        "sibling.mjs",
        r#"
let release;
const ready = new Promise(resolve => release = resolve);
export async function resolve(name, context, next) {
  if (name === "./b.mjs") await ready;
  return next(name, context);
}
export function load(url, context, next) {
  if (url.endsWith("/a.mjs")) release();
  return next(url, context);
}
"#,
    );
    let (runtime, _capture) = runtime(&root);
    let value = run_cjs_within(
        &runtime,
        &root,
        r#"
const stage = step => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("register");
require("module").register("./sibling.mjs", require("url").pathToFileURL(__filename));
stage("siblings");
return (await import("./ab.mjs")).default;
"#,
        20,
    )
    .await;
    assert_eq!(value, json!(42));
}

#[tokio::test]
async fn require_cannot_replace_a_pending_load() {
    let (_dir, root) = tempdir();
    write(&root, "p-target.mjs", "export const x = 1;");
    write(
        &root,
        "p-gate.mjs",
        r#"
let port;
export function initialize(p) { port = p; }
export async function load(url, c, next) {
  if (!url.endsWith("/p-target.mjs")) return next(url, c);
  port.postMessage("waiting");
  await new Promise(resolve => port.once("message", resolve));
  return { format:"module", shortCircuit:true, source:"export const x=2" };
}
"#,
    );
    let (runtime, _capture) = runtime(&root);
    let value = run_cjs_within(&runtime, &root, r#"
const stage = step => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
const { port1, port2 } = new MessageChannel();
stage("register");
require("module").register("./p-gate.mjs", { parentURL: require("url").pathToFileURL(__filename), data: port2, transferList: [port2] });
stage("load");
const ready = new Promise(resolve => port1.once("message", resolve));
const loading = import("./p-target.mjs");
stage(await ready);
let error;
try { require("./p-target.mjs"); } catch (e) { error = [e.code, e.message.startsWith("Cannot require() ES Module ")]; }
port1.postMessage("continue");
port1.close();
return [error, (await loading).x];
"#, 20).await;
    assert_eq!(value, json!([["ERR_INTERNAL_ASSERTION", true], 2]));
}

#[tokio::test]
async fn late_registration_reuses_esm_and_loads_supplied_commonjs_dependencies() {
    let (_dir, root) = tempdir();
    write(&root, "a.mjs", "export const a = 40;");
    write(&root, "custom.cjs", "throw Error('disk');");
    write(&root, "actual.cjs", "module.exports = { answer: 5 };");
    write(&root, "plain.cjs", "module.exports = {};");
    write(
        &root,
        "warm-loader.mjs",
        r#"
export function load(url,ctx,next) {
 if(url.endsWith("/a.mjs")) throw Error('reloaded');
 if(url.endsWith("/custom.cjs")) return {shortCircuit:true,format:"commonjs",source:"module.exports=require('./actual.cjs')"};
 if(url.endsWith("/actual.cjs")) return {shortCircuit:true,format:"commonjs",source:"module.exports={answer:42}"};
 return next(url,ctx)
}
"#,
    );
    let (runtime, _capture) = runtime(&root);
    let value = run_cjs_within(
        &runtime,
        &root,
        r#"
const stage = step => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("preload");
const first = await import("./a.mjs");
stage("register");
require("module").register("./warm-loader.mjs", require("url").pathToFileURL(__filename));
const second = await import("./a.mjs");
stage("commonjs");
const { default: child } = await import("./custom.cjs");
const a = await import("./plain.cjs?one");
const b = await import("./plain.cjs?two");
return [first === second, child.answer, a === b, a.default === b.default];
"#,
        20,
    )
    .await;
    assert_eq!(value, json!([true, 42, false, true]));
}

#[tokio::test]
async fn supplied_commonjs_reuses_json_and_resolves_queried_children() {
    let (_dir, root) = tempdir();
    write(&root, "custom.cjs", "throw Error('disk')");
    write(&root, "sub.cjs", "module.exports = 42;");
    write(&root, "v.json", "{}");
    write(
        &root,
        "nested.mjs",
        r#"
export async function resolve(name, context, next) {
  const result = await next(name, context);
  if (result.url.endsWith("/sub.cjs")) result.url += "?v=1";
  if (result.url.endsWith("/v.json")) result.url = new URL("./generated.json?v=1", result.url).href;
  return result;
}
export function load(url, context, next) {
  if (url.endsWith("/custom.cjs")) {
    const source = `
      const a = require("./v.json");
      const b = require("./v.json");
      module.exports = [a === b, a.n, require("./sub.cjs"), require.resolve("./sub.cjs").endsWith("sub.cjs")];
    `;
    return { format: "commonjs", source, shortCircuit: true };
  }
  if (url.endsWith("/generated.json?v=1")) return { format: "json", source: '{"n":7}', shortCircuit: true };
  return next(url, context);
}
"#,
    );
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const stage = step => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("register");
require("module").register("./nested.mjs", require("url").pathToFileURL(__filename));
stage("nested");
return (await import("./custom.cjs")).default;
"#,
        20,
    )
    .await;
    assert_eq!(actual, json!([true, 7, 42, true]));
}
