//! CommonJS files imported by ES modules: they run in import order, as in Node, and export the
//! names a scan of the file finds plus the names the file sets.

use crate::common;

use common::*;
use serde_json::json;

async fn import_result(files: &[(&str, &str)]) -> serde_json::Value {
    let (_dir, root) = tempdir();
    for (name, source) in files {
        write(&root, name, source);
    }
    let (runtime, _capture) = runtime(&root);
    let module = runtime.import(root.join("main.mjs").display().to_string()).await.unwrap();
    module.get("result").await.unwrap().into_json()
}

#[tokio::test]
async fn an_imported_commonjs_file_runs_in_import_order() {
    let result = import_result(&[
        ("a.mjs", "(globalThis.order ??= []).push('a');\nglobalThis.seen = 1;\n"),
        ("b.cjs", "order.push('b');\nexports.seen = globalThis.seen ?? 'unset';\n"),
        ("c.mjs", "order.push('c');\n"),
        ("main.mjs", "import './a.mjs';\nimport { seen } from './b.cjs';\nimport './c.mjs';\nexport const result = { seen, order };\n"),
    ])
    .await;
    assert_eq!(result, json!({ "seen": 1, "order": ["a", "b", "c"] }));
}

#[tokio::test]
async fn commonjs_exports_are_the_scanned_names_and_the_names_the_file_sets() {
    let result = import_result(&[
        (
            "b.cjs",
            "exports.scanned = 1;\nObject.assign(exports, { missed: 2 });\n\
             Object.defineProperty(exports, '__esModule', { value: true });\nexports.default = 'dflt';\n",
        ),
        ("reexport.cjs", "module.exports = require('./b.cjs');\n"),
        ("star.mjs", "export * from './b.cjs';\n"),
        (
            "main.mjs",
            "import * as ns from './b.cjs';\nimport dflt, { missed } from './b.cjs';\nimport * as star from './star.mjs';\n\
             import * as again from './reexport.cjs';\n\
             export const result = { ns: Object.keys(ns), dflt, missed, star: Object.keys(star), again: Object.keys(again), \
             same: ns['module.exports'] === again['module.exports'] };\n",
        ),
    ])
    .await;
    assert_eq!(
        result,
        json!({
            // Node's names, sorted, then the name the scan missed, added once the file ran.
            "ns": ["__esModule", "default", "module.exports", "scanned", "missed"],
            "dflt": "dflt",
            "missed": 2,
            // `export *` links before the file runs, so it has the scanned names only.
            "star": ["__esModule", "module.exports", "scanned"],
            // The names of the file it re-exports.
            "again": ["__esModule", "default", "module.exports", "scanned", "missed"],
            "same": true,
        })
    );
}

#[tokio::test]
async fn an_import_of_a_name_a_commonjs_file_lacks_throws_nodes_error() {
    let message = "Named export 'nope' not found. The requested module './b.cjs' is a CommonJS module, which may \
                   not support all module.exports as named exports.\nCommonJS modules can always be imported via the \
                   default export, for example using:\n\nimport pkg from './b.cjs';\nconst { nope } = pkg;\n";
    let result = import_result(&[
        ("b.cjs", "exports.yes = 1;\n"),
        ("bad.mjs", "import { nope } from './b.cjs';\n"),
        (
            "main.mjs",
            "const errors = [];\nfor (let i = 0; i < 2; i++) {\n  try { await import('./bad.mjs'); } catch (e) { errors.push([e.name, e.message]); }\n}\n\
             export const result = errors;\n",
        ),
    ])
    .await;
    // Before the file runs, then after it ran.
    assert_eq!(result, json!([["SyntaxError", message], ["SyntaxError", message]]));
}

#[tokio::test]
async fn require_of_an_es_module_that_imports_a_running_commonjs_file_throws() {
    let result = import_result(&[
        (
            "a.cjs",
            "try { require('./b.mjs'); exports.code = 'none'; } catch (e) { exports.code = e.code; }\nexports.done = true;\n",
        ),
        ("b.mjs", "import './a.cjs';\n"),
        ("main.mjs", "import { code, done } from './a.cjs';\nexport const result = [code, done];\n"),
    ])
    .await;
    assert_eq!(result, json!(["ERR_REQUIRE_CYCLE_MODULE", true]));
}

#[tokio::test]
async fn a_load_hook_can_supply_commonjs_source() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    write(
        &root,
        "hooks.mjs",
        "export async function load(url, context, next) {\n\
         if (url.endsWith('hooked.cjs')) return { format: 'commonjs', source: 'exports.hooked = 1;', shortCircuit: true };\n\
         return next(url, context);\n}\n",
    );
    write(&root, "hooked.cjs", "exports.original = 1;\n");
    let actual = run_cjs(
        &runtime,
        &root,
        r#"
const Module = require("module");
const { pathToFileURL } = require("url");
Module.register("./hooks.mjs", pathToFileURL(__filename));
const ns = await import("./hooked.cjs");
return Object.keys(ns);
"#,
    )
    .await;
    assert_eq!(actual, json!(["default", "hooked", "module.exports"]));
}

#[tokio::test]
async fn a_commonjs_file_exports_the_names_of_the_files_it_reexports() {
    let result = import_result(&[
        ("inner.cjs", "exports.inner = 1;\n"),
        ("middle.js", "exports.middle = 2;\nmodule.exports = require('./inner.cjs');\n"),
        ("outer.cjs", "__exportStar(require('./middle.js'), exports);\nfunction __exportStar(m, e) { Object.assign(e, m); }\n"),
        ("main.mjs", "import { inner } from './outer.cjs';\nimport * as ns from './outer.cjs';\nexport const result = [inner, Object.keys(ns)];\n"),
    ])
    .await;
    assert_eq!(result, json!([1, ["default", "inner", "middle", "module.exports"]]));
}
