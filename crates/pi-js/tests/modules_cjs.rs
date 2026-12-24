//! CommonJS files imported by ES modules: they run in import order, as in Node, and export the
//! names a scan of the file finds plus the names the file sets.

use crate::common;

use common::*;
use serde_json::json;

pub(crate) async fn import_result(files: &[(&str, &str)]) -> serde_json::Value {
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

#[tokio::test]
async fn a_module_that_reexports_a_commonjs_import_in_a_cycle_links() {
    // c.mjs links to a.mjs's `x` before a.mjs's own import of `x` resolves.
    let result = import_result(&[
        ("a.mjs", "import { x } from './b.cjs';\nexport { x };\nimport './c.mjs';\n"),
        ("b.cjs", "Object.assign(exports, { x: 7 });\n"),
        ("c.mjs", "import { x } from './a.mjs';\nexport const y = () => x;\n"),
        ("main.mjs", "import { x } from './a.mjs';\nimport { y } from './c.mjs';\nexport const result = [x, y()];\n"),
    ])
    .await;
    assert_eq!(result, json!([7, 7]));
}

#[tokio::test]
async fn a_reexported_file_that_does_not_parse_adds_no_names() {
    // Node's lexer reads through the syntax error and finds `x` too.
    let result = import_result(&[
        ("broken.js", "exports.x = 1 +;\n"),
        ("b.cjs", "if (0) module.exports = require('./broken.js');\nexports.ok = 1;\n"),
        ("main.mjs", "import * as ns from './b.cjs';\nexport const result = Object.keys(ns);\n"),
    ])
    .await;
    assert_eq!(result, json!(["default", "module.exports", "ok"]));
}

#[tokio::test]
async fn export_star_leaves_out_names_the_scan_missed() {
    let result = import_result(&[
        ("b.cjs", "exports.scanned = 1;\nObject.assign(exports, { late: 2 });\n"),
        ("star.mjs", "export * from './b.cjs';\n"),
        ("late.mjs", "import { late } from './star.mjs';\n"),
        (
            "main.mjs",
            "import './b.cjs';\nconst star = await import('./star.mjs');\nlet late;\n\
             try { await import('./late.mjs'); late = 'linked'; } catch (e) { late = e.name; }\n\
             export const result = [Object.keys(star), late];\n",
        ),
    ])
    .await;
    assert_eq!(result, json!([["module.exports", "scanned"], "SyntaxError"]));
}

#[tokio::test]
async fn any_string_names_an_export_and_a_throwing_es_module_flag_is_unset() {
    let result = import_result(&[
        ("b.cjs", "exports['a\\0b'] = 1;\nexports.c = 2;\n"),
        (
            "flag.cjs",
            "Object.defineProperty(exports, '__esModule', { get() { throw new Error('x'); }, enumerable: true });\n\
             exports.v = 1;\n",
        ),
        (
            "main.mjs",
            "import * as ns from './b.cjs';\nimport flag from './flag.cjs';\n\
             export const result = [Object.keys(ns), flag.v];\n",
        ),
    ])
    .await;
    assert_eq!(result, json!([["a\u{0}b", "c", "default", "module.exports"], 1]));
}
