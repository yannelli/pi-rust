//! The require() window between dynamic import resolution and instantiation.

use crate::common::{run_cjs_within, runtime, tempdir, write};
use serde_json::json;

mod graphs;
mod hooks;
mod loader;
mod loader_host;
mod loader_interop;
mod loader_results;
mod register_hooks;
mod register_hooks_lifecycle;

#[tokio::test]
async fn require_sees_only_an_already_started_import() {
    let (_dir, root) = tempdir();
    write(&root, "sync.mjs", "events.push('sync'); export const value = 1;");
    write(&root, "before.mjs", "events.push('before'); export const value = 2;");
    write(&root, "cold.mjs", "events.push('cold'); export const value = 3;");
    write(&root, "async.mjs", "events.push('async'); export const value = await 4;");
    write(&root, "lib.cjs", "events.push('cjs'); exports.value = 5;");
    write(&root, "other.mjs", "events.push('other'); export const value = 6;");
    write(&root, "wrapper.mjs", "export { value } from './other.mjs';");
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const stage = step => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
const events = globalThis.events = [];
const attempt = (name) => {
  try { return require(name).value; }
  catch (e) {
    if (e.code !== "ERR_INTERNAL_ASSERTION") return e.code ?? String(e);
    const expected = "Unexpected module status 0. Cannot require() ES Module " + require.resolve(name) +
      " because it is not yet fully loaded. This may be caused by a race condition if the module is simultaneously dynamically " +
      "import()-ed via Promise.all(). Try await-ing the import() sequentially in a loop instead. (from " + __filename + ")\n" +
      "This is caused by either a bug in Node.js or incorrect usage of Node.js internals.\n" +
      "Please open an issue with this stack trace at https://github.com/nodejs/node/issues\n";
    return e.name === "Error" && e.message === expected ? "race" : [e.name, e.code, e.message];
  }
};
stage("same stack");
const immediate = import("./sync.mjs");
events.push(attempt("./sync.mjs"));
await immediate;
stage("before and after import");
queueMicrotask(() => events.push(attempt("./before.mjs")));
const before = import("./before.mjs");
const cold = import("./cold.mjs");
const twice = import("./cold.mjs");
queueMicrotask(() => events.push(attempt("./cold.mjs")));
await Promise.resolve();
events.push(attempt("./cold.mjs"));
await Promise.resolve();
events.push(attempt("./cold.mjs"));
const [a, b] = await Promise.all([cold, twice, before]);
events.push(a === b, a.value);
stage("cached");
const cached = import("./cold.mjs");
await Promise.resolve();
events.push(attempt("./cold.mjs"), a === await cached);
stage("top-level await");
const async = import("./async.mjs");
await Promise.resolve();
events.push(attempt("./async.mjs"));
events.push((await async).value, attempt("./async.mjs"));
stage("commonjs");
const cjs = import("./lib.cjs");
await Promise.resolve();
events.push("after yield");
events.push(attempt("./lib.cjs"), (await cjs).default.value);
stage("linked indirectly");
const pending = import("./other.mjs");
await Promise.resolve();
events.push(attempt("./wrapper.mjs"), (await pending).value);
return events;
"#,
        20,
    ).await;
    // Node 22.22.2.
    assert_eq!(
        actual,
        json!([
            "sync",
            1,
            "before",
            2,
            "race",
            "race",
            "race",
            "cold",
            true,
            3,
            3,
            true,
            "race",
            "async",
            4,
            "ERR_REQUIRE_ASYNC_MODULE",
            "after yield",
            "cjs",
            5,
            5,
            "other",
            6,
            6
        ])
    );
}

#[tokio::test]
async fn overlapping_jobs_share_the_first_instantiation() {
    let (_dir, root) = tempdir();
    write(&root, "a.mjs", "import './b.mjs'; mark('a.mjs');");
    write(&root, "b.mjs", "import './a.mjs'; mark('b.mjs');");
    write(&root, "dep.mjs", "mark('dep');");
    write(&root, "leaf.mjs", "import './dep.mjs';");
    write(&root, "tree.mjs", "import './leaf.mjs';");
    write(&root, "via.mjs", "import './tree.mjs';");
    write(&root, "root.mjs", "import './via.mjs'; import './tree.mjs';");
    write(&root, "late.mjs", "mark('late');");
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const results = {};
for (const [name, target, at] of [
  ["cycle", "./a.mjs", 3],
  ["shared", "./root.mjs", 3],
  ["late", "./late.mjs", 6],
]) {
  require("fs").appendFileSync(require("path").join(__dirname, "stage"), name + "\n");
  let turn = 0;
  const trace = results[name] = [];
  globalThis.mark = value => trace.push([turn, value]);
  const first = import(target).then(() => mark("a"));
  let second;
  while (turn < 32) {
    await 0;
    turn++;
    if (turn === at) second = import(target).then(() => mark("b"));
    if (name === "shared" && turn === 7) {
      try { require("./dep.mjs"); } catch (e) { mark(e.code); }
    }
  }
  await Promise.all([first, second]);
}
return results;
"#,
        20,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(
        actual,
        json!({
            "cycle": [[16,"b.mjs"],[16,"a.mjs"],[22,"a"],[22,"b"]],
            "shared": [[7,"ERR_INTERNAL_ASSERTION"],[23,"dep"],[29,"a"],[29,"b"]],
            "late": [[7,"late"],[13,"a"],[14,"b"]]
        })
    );
}

#[tokio::test]
async fn import_failures_are_shared_only_after_translation() {
    let (_dir, root) = tempdir();
    write(&root, "invalid.mjs", "export export");
    write(&root, "child.mjs", "import './missing.mjs';");
    write(&root, "nested.mjs", "import './other.mjs';");
    write(&root, "other.mjs", "import './absent.mjs';");
    write(&root, "parse.mjs", "import './broken.mjs';");
    write(&root, "broken.mjs", "export export");
    write(&root, "link.mjs", "import { absent } from './empty.mjs';");
    write(&root, "empty.mjs", "export {};");
    write(&root, "run.mjs", "throw new Error('module body');");
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const results = {};
for (const name of ["missing", "invalid", "child", "nested", "parse", "link", "run"]) {
  require("fs").appendFileSync(require("path").join(__dirname, "stage"), name + "\n");
  const trace = results[name] = [];
  let turn = 0;
  let previous;
  const load = () => import("./" + name + ".mjs").catch(error => {
    trace.push([turn, error.code ?? error.name, previous === error]);
    previous = error;
  });
  const a = load();
  let b;
  for (; turn < 24;) {
    await 0;
    if (++turn === 3) b = load();
  }
  await Promise.all([a, b]);
}
return results;
"#,
        20,
    )
    .await;
    // Node 22.22.2: [microtask, code or name, same error as the first import].
    assert_eq!(
        actual,
        json!({
            "missing": [[4,"ERR_MODULE_NOT_FOUND",false],[7,"ERR_MODULE_NOT_FOUND",false]],
            "invalid": [[5,"SyntaxError",false],[8,"SyntaxError",false]],
            "child": [[12,"ERR_MODULE_NOT_FOUND",false],[12,"ERR_MODULE_NOT_FOUND",true]],
            "nested": [[18,"ERR_MODULE_NOT_FOUND",false],[18,"ERR_MODULE_NOT_FOUND",true]],
            "parse": [[13,"SyntaxError",false],[13,"SyntaxError",true]],
            "link": [[22,"SyntaxError",false],[22,"SyntaxError",true]],
            "run": [[13,"Error",false],[13,"Error",true]]
        })
    );
}

#[tokio::test]
async fn linking_finishes_before_evaluation_and_namespace_delivery() {
    let (_dir, root) = tempdir();
    write(&root, "leaf.mjs", "mark('leaf'); export const value = 1;");
    write(&root, "nested.mjs", "mark('nested'); export const value = 2;");
    write(&root, "parent.mjs", "import './nested.mjs'; mark('parent');");
    write(&root, "tla.mjs", "mark('async'); export const value = await 3;");
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const results = {};
for (const [name, file, target] of [
  ["leaf", "./leaf.mjs", "./leaf.mjs"],
  ["parent", "./parent.mjs", "./nested.mjs"],
  ["tla", "./tla.mjs", "./tla.mjs"],
]) {
  require("fs").appendFileSync(require("path").join(__dirname, "stage"), name + "\n");
  let turn = 0;
  const events = results[name] = [];
  globalThis.mark = (message) => events.push([turn, message]);
  const p = import(file).then(() => mark("done"));
  for (; turn < 22;) {
    await 0;
    turn++;
    if (![1, 2, 3, 6, 7, 15, 16].includes(turn) || (name === "parent" && turn < 3)) continue;
    try { mark(require(target).value); }
    catch (e) { mark(e.code); }
  }
  await p;
}
return results;
"#,
        20,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(
        actual,
        json!({
            "leaf": [[1,"ERR_INTERNAL_ASSERTION"],[2,"ERR_INTERNAL_ASSERTION"],[3,"ERR_INTERNAL_ASSERTION"],
                     [6,"ERR_INTERNAL_ASSERTION"],[7,"leaf"],[7,1],[13,"done"],[15,1],[16,1]],
            "parent": [[3,"ERR_INTERNAL_ASSERTION"],[6,"ERR_INTERNAL_ASSERTION"],[7,"ERR_INTERNAL_ASSERTION"],
                       [15,"nested"],[15,2],[15,"parent"],[16,2],[21,"done"]],
            "tla": [[1,"ERR_INTERNAL_ASSERTION"],[2,"ERR_INTERNAL_ASSERTION"],[3,"ERR_INTERNAL_ASSERTION"],
                    [6,"ERR_INTERNAL_ASSERTION"],[7,"ERR_REQUIRE_ASYNC_MODULE"],[7,"async"],
                    [15,"ERR_REQUIRE_ASYNC_MODULE"],[15,"done"],[16,"ERR_REQUIRE_ASYNC_MODULE"]]
        })
    );
}
