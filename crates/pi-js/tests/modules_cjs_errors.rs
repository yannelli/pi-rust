//! The errors of CommonJS files that ES modules import, and of require() cycles, as Node gives
//! them.

use crate::modules_cjs::import_result;
use serde_json::json;

fn missing(name: &str, specifier: &str) -> String {
    format!(
        "Named export '{name}' not found. The requested module '{specifier}' is a CommonJS module, which may not \
         support all module.exports as named exports.\nCommonJS modules can always be imported via the default \
         export, for example using:\n\nimport pkg from '{specifier}';\nconst {{ {name} }} = pkg;\n"
    )
}

#[tokio::test]
async fn an_import_of_a_name_a_commonjs_file_lacks_throws_nodes_error() {
    let message = missing("nope", "./b.cjs");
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
async fn a_missing_name_fails_only_the_modules_that_import_it() {
    let result = import_result(&[
        ("b.cjs", "exports.yes = 1;\n"),
        ("bad.mjs", "import { nope } from './b.cjs';\n"),
        ("good.mjs", "export { yes } from './b.cjs';\n"),
        ("far.mjs", "export { nope } from './b.cjs';\n"),
        (
            "main.mjs",
            "const out = [];\nconst attempt = async (file) => { try { return await import(file); } catch (e) { out.push(e.message); } };\n\
             await attempt('./bad.mjs');\nout.push((await attempt('./good.mjs')).yes, Object.keys(await attempt('./b.cjs')));\n\
             await attempt('./far.mjs');\nexport const result = out;\n",
        ),
    ])
    .await;
    let message = missing("nope", "./b.cjs");
    assert_eq!(result, json!([message, 1, ["default", "module.exports", "yes"], message]));
}

#[tokio::test]
async fn a_name_a_commonjs_file_that_threw_lacks_is_missing() {
    let result = import_result(&[
        ("b.cjs", "exports.a = 1;\nthrow new Error('boom');\n"),
        ("first.mjs", "import { a } from './b.cjs';\n"),
        ("second.mjs", "import { nope } from './b.cjs';\n"),
        (
            "main.mjs",
            "const out = [];\nfor (const file of ['./first.mjs', './second.mjs']) {\n\
             try { await import(file); } catch (e) { out.push(e.message); }\n}\nexport const result = out;\n",
        ),
    ])
    .await;
    assert_eq!(result, json!(["boom", missing("nope", "./b.cjs")]));
}

#[tokio::test]
async fn an_async_module_that_imports_a_missing_name_rejects() {
    let result = import_result(&[
        ("b.cjs", "exports.yes = 1;\n"),
        ("bad.mjs", "import { nope } from './b.cjs';\nawait 0;\n"),
        ("main.mjs", "let result;\ntry { await import('./bad.mjs'); } catch (e) { result = [e.name, e.message]; }\nexport { result };\n"),
    ])
    .await;
    assert_eq!(result, json!(["SyntaxError", missing("nope", "./b.cjs")]));
}

#[tokio::test]
async fn require_cycles_throw_nodes_errors() {
    let require = "import { createRequire } from 'node:module';\nconst require = createRequire(import.meta.url);\n";
    // Paths in the messages use the platform's separator, as in Node.
    let catch = |call: &str, set: &str| {
        format!(
            "try {{ {call}; }} catch (e) {{ {set} = [e.code, e.message.replaceAll(__dirname, 'R').replaceAll('\\\\', '/')]; }}\n"
        )
    };
    let result = import_result(&[
        // require() of a module that is running.
        ("loading.mjs", "import code from './loading.cjs';\nexport const result = code;\n"),
        ("loading.cjs", &catch("require('./loading.mjs')", "module.exports")),
        // A module that require() loads imports one that is running.
        ("far.mjs", "import code from './far.cjs';\nexport const result = code;\n"),
        ("far.cjs", &catch("require('./between.mjs')", "module.exports")),
        ("between.mjs", "import './far.mjs';\n"),
        ("facade.mjs", "import { code } from './facade.cjs';\nexport const result = code;\n"),
        ("facade.cjs", &catch("require('./facade-back.mjs')", "exports.code")),
        ("facade-back.mjs", "import './facade.cjs';\n"),
        // ... imports a CommonJS file that require() is running.
        ("required.mjs", &format!("{require}export const result = require('./required.cjs');\n")),
        ("required.cjs", &catch("require('./required-back.mjs')", "module.exports")),
        ("required-back.mjs", "import './required.cjs';\n"),
        (
            "main.mjs",
            "const out = [];\nfor (const name of ['loading', 'far', 'facade', 'required']) out.push((await import(`./${name}.mjs`)).result);\n\
             export const result = out;\n",
        ),
    ])
    .await;
    let code = "ERR_REQUIRE_CYCLE_MODULE";
    assert_eq!(
        result,
        json!([
            [
                code,
                "Cannot require() ES Module R/loading.mjs in a cycle. (from R/loading.cjs) A cycle involving \
                 require(esm) is not allowed to maintain invariants mandated by the ECMAScript specification. Try \
                 making at least part of the dependency in the graph lazily loaded."
            ],
            [code, "Cannot import Module ./far.mjs in a cycle. (from R/between.mjs)"],
            [code, "Cannot import Module ./facade.cjs in a cycle. (from R/facade-back.mjs)"],
            [code, "Cannot import CommonJS Module ./required.cjs in a cycle. (from R/required-back.mjs)"],
        ])
    );
}
