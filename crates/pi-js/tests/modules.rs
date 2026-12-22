use crate::common;

use common::*;
use pi_js::{HostValue, VirtualModule};
use serde_json::json;

#[tokio::test]
async fn runs_typescript_modules_with_imports() {
    let (_dir, root) = tempdir();
    write(
        &root,
        "ext/util.ts",
        "export enum Mode { A = 'a', B = 'b' }\nexport function double(n: number): number { return n * 2; }\n",
    );
    write(
        &root,
        "ext/index.ts",
        "import { double, Mode } from './util.js';\nimport type { Foo } from './types';\ninterface Shape { size: number }\nexport default function (shape: Shape): string { return `${double(shape.size)}:${Mode.B}`; }\n",
    );
    let (runtime, _capture) = runtime(&root);
    let factory = runtime.import_default(root.join("ext/index.ts").display().to_string()).await.unwrap();
    let result = factory.call(vec![HostValue::Json(json!({ "size": 21 }))]).await.unwrap();
    assert_eq!(result.into_json(), json!("42:b"));
}

#[tokio::test]
async fn interoperates_between_commonjs_and_es_modules() {
    let (_dir, root) = tempdir();
    write(&root, "cjs.js", "exports.name = 'cjs'; exports.add = (a, b) => a + b; module.exports.self = __filename;");
    write(
        &root,
        "babel.cjs",
        "Object.defineProperty(exports, '__esModule', { value: true }); exports.default = 'dflt'; exports.extra = 1;",
    );
    write(&root, "replaced.js", "module.exports = function main() { return 'called'; }; module.exports.flag = true;");
    write(&root, "esm.mjs", "export default 'esm-default'; export const named = 'esm-named';");
    write(&root, "data.json", "{\"answer\": 42, \"list\": [1, 2]}");
    write(
        &root,
        "main.ts",
        r#"
import cjs, { name, add } from "./cjs.js";
import babel, { extra } from "./babel.cjs";
import replaced from "./replaced";
import data from "./data.json";
const required = require("./esm.mjs");
const viaRequire = require("./cjs");
const json = require("./data.json");
export const result = {
  name, sum: add(2, 3), sameObject: cjs === viaRequire, babel, extra,
  replaced: replaced(), flag: replaced.flag, answer: data.answer, jsonSame: json.answer,
  esmDefault: required.default, esmNamed: required.named, esModule: required.__esModule,
  dirname: __dirname.length > 0, file: import.meta.filename.endsWith("main.ts"),
};
"#,
    );
    let (runtime, _capture) = runtime(&root);
    let namespace = runtime.import("./main.ts").await.unwrap();
    let result = namespace.get("result").await.unwrap().into_json();
    assert_eq!(
        result,
        json!({
            "name": "cjs", "sum": 5, "sameObject": true, "babel": "dflt", "extra": 1,
            "replaced": "called", "flag": true, "answer": 42, "jsonSame": 42,
            "esmDefault": "esm-default", "esmNamed": "esm-named", "esModule": true,
            "dirname": true, "file": true
        })
    );
}

#[tokio::test]
async fn resolves_node_modules_with_exports_maps() {
    let (_dir, root) = tempdir();
    write(
        &root,
        "node_modules/dual/package.json",
        r#"{"name":"dual","exports":{".":{"import":"./esm.mjs","require":"./cjs.cjs"},"./feature":"./feature.js"}}"#,
    );
    write(&root, "node_modules/dual/esm.mjs", "export const kind = 'esm';");
    write(&root, "node_modules/dual/cjs.cjs", "exports.kind = 'cjs';");
    write(&root, "node_modules/dual/feature.js", "module.exports = { feature: true };");
    write(&root, "node_modules/ms/package.json", r#"{"name":"ms","main":"./index"}"#);
    write(&root, "node_modules/ms/index.js", "module.exports = (text) => parseInt(text, 10) * 1000;");
    write(
        &root,
        "src/deep/entry.ts",
        "import { kind } from 'dual';\nimport { feature } from 'dual/feature';\nimport ms from 'ms';\nconst viaRequire = require('dual');\nexport default { kind, feature, cjs: viaRequire.kind, ms: ms('2s') };\n",
    );
    let (runtime, _capture) = runtime(&root);
    let value = runtime.import_default("./src/deep/entry.ts").await.unwrap();
    assert_eq!(value.to_json().await.unwrap(), json!({ "kind": "esm", "feature": true, "cjs": "cjs", "ms": 2000 }));
    let error = runtime.import("./src/missing.ts").await.unwrap_err();
    assert_eq!(error.code.as_deref(), Some("ERR_MODULE_NOT_FOUND"));
    let hidden = runtime.import("dual/esm.mjs").await.unwrap_err();
    assert_eq!(hidden.code.as_deref(), Some("ERR_PACKAGE_PATH_NOT_EXPORTED"));
}

#[tokio::test]
async fn supports_dynamic_import_and_top_level_await() {
    let (_dir, root) = tempdir();
    write(&root, "lazy.ts", "export const value: number = 7;");
    write(&root, "main.js", "const mod = await import('./lazy.ts');\nexport const value = mod.value * 6;\n");
    write(&root, "script.cjs", "module.exports = () => import('./lazy.ts').then((m) => m.value);");
    let (runtime, _capture) = runtime(&root);
    let namespace = runtime.import("./main.js").await.unwrap();
    assert_eq!(namespace.get("value").await.unwrap().into_json(), json!(42));
    let lazy = runtime.import_default("./script.cjs").await.unwrap();
    assert_eq!(lazy.call(vec![]).await.unwrap().into_json(), json!(7));
}

#[tokio::test]
async fn loads_files_with_a_hashbang_or_raw_nul_characters() {
    let (_dir, root) = tempdir();
    write(&root, "cjs.js", "#!/usr/bin/env node\nexports.kind = 'cjs';\n");
    write(&root, "esm.mjs", "#!/usr/bin/env node\nexport const kind = 'esm';\n");
    write(&root, "typed.ts", "#!/usr/bin/env node\nexport const kind: string = 'ts';\n");
    write(&root, "line.mjs", "#!/usr/bin/env node\nexport const stack = new Error('x').stack;\n");
    write(
        &root,
        "nul.mjs",
        "export const s = \"a\0b\";\nexport const t = `x\0y`;\nexport const e = \"\\\0\";\nexport const r = /\0/.test(String.fromCharCode(0));\n",
    );
    write(
        &root,
        "main.mjs",
        r#"
import { createRequire } from "node:module";
import { kind } from "./esm.mjs";
import { kind as ts } from "./typed.ts";
import * as nul from "./nul.mjs";
import { stack } from "./line.mjs";
const require = createRequire(import.meta.url);
export const result = {
  cjs: require("./cjs.js").kind, esm: kind, ts, s: [nul.s.length, nul.s.charCodeAt(1)],
  t: [nul.t.length, nul.t.charCodeAt(1)], e: [nul.e.length, nul.e.charCodeAt(0)], r: nul.r,
  line: /line\.mjs:2:/.test(stack),
};
"#,
    );
    let (runtime, _capture) = runtime(&root);
    let namespace = runtime.import("./main.mjs").await.unwrap();
    // Node 22.23.5 prints the same object.
    assert_eq!(
        namespace.get("result").await.unwrap().into_json(),
        json!({ "cjs": "cjs", "esm": "esm", "ts": "ts", "s": [3, 0], "t": [3, 0], "e": [1, 0], "r": true, "line": true })
    );
}

#[tokio::test]
async fn loads_virtual_modules_and_aliases() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    runtime.register_virtual_module(
        "@earendil-works/pi-tui",
        VirtualModule::Source("export class Text { constructor(t) { this.t = t; } }\nexport default 'tui';".into()),
    );
    runtime.register_virtual_module("typebox", VirtualModule::Json(json!({ "Kind": "kind-symbol" })));
    runtime.register_virtual_module(
        "@earendil-works/pi-coding-agent",
        VirtualModule::native(|scope| {
            let object = pi_js::rquickjs::Object::new(scope.ctx().clone()).map_err(|error| scope.caught(error))?;
            object.set("VERSION", "1.2.3").map_err(|error| scope.caught(error))?;
            Ok(object)
        }),
    );
    write(
        &root,
        "ext.ts",
        r#"
import { Text } from "@mariozechner/pi-tui";
import tui from "@earendil-works/pi-tui";
import { Kind } from "@sinclair/typebox";
import { VERSION } from "@mariozechner/pi-coding-agent";
const again = require("@earendil-works/pi-coding-agent");
const tuiRequired = require("@earendil-works/pi-tui");
export default { text: new Text("x").t, tui, kind: Kind, version: VERSION, same: again.VERSION, required: tuiRequired.default };
"#,
    );
    let value = runtime.import_default("./ext.ts").await.unwrap();
    assert_eq!(
        value.to_json().await.unwrap(),
        json!({ "text": "x", "tui": "tui", "kind": "kind-symbol", "version": "1.2.3", "same": "1.2.3", "required": "tui" })
    );
}

#[tokio::test]
async fn errors_carry_typescript_positions() {
    let (_dir, root) = tempdir();
    write(
        &root,
        "boom.ts",
        "interface A {\n  a: number;\n}\ntype B = A;\n\nexport function boom(): never {\n  throw new TypeError('bad thing');\n}\n",
    );
    write(&root, "bad.ts", "const x: = 1;\n");
    let (runtime, _capture) = runtime(&root);
    let boom = runtime.import("./boom.ts").await.unwrap();
    let error = boom.call_method("boom", vec![]).await.unwrap_err();
    assert_eq!(error.name, "TypeError");
    assert_eq!(error.message, "bad thing");
    let stack = error.stack.unwrap();
    assert!(stack.contains("boom.ts:7:"), "{stack}");
    let syntax = runtime.import("./bad.ts").await.unwrap_err();
    assert_eq!(syntax.name, "SyntaxError");
    assert!(syntax.message.contains("bad.ts:1:"), "{}", syntax.message);
}

#[tokio::test]
async fn evaluates_inline_modules() {
    let (_dir, root) = tempdir();
    write(&root, "helper.ts", "export const twice = (n: number) => n * 2;");
    let (runtime, _capture) = runtime(&root);
    let module = runtime
        .eval_module("inline.ts", "import { twice } from './helper.ts';\nexport const out: number = twice(21);")
        .await
        .unwrap();
    assert_eq!(module.get("out").await.unwrap().into_json(), json!(42));
}

#[tokio::test]
async fn registered_source_files_load_with_relative_imports() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let base = std::env::temp_dir().join("pi-source-files-test").join("pkg");
    runtime.register_source_files([
        (base.join("index.mjs"), "export * from './lib/math.mjs';\nexport default 'pkg';\n".to_string()),
        (base.join("lib/math.mjs"), "export const triple = (n) => n * 3;\n".to_string()),
        (base.join("cjs/index.js"), "exports.inc = require('./helper').inc;\n".to_string()),
        (base.join("cjs/helper.js"), "\"use strict\";\nexports.inc = (n) => n + 1;\n".to_string()),
    ]);
    let entry = serde_json::to_string(&base.join("index.mjs").display().to_string()).unwrap();
    runtime.register_virtual_module(
        "virtual-pkg",
        VirtualModule::Source(format!("export * from {entry};\nexport {{ default }} from {entry};\n")),
    );
    write(&root, "use.ts", "import name, { triple } from 'virtual-pkg';\nexport const out = `${name}:${triple(4)}`;\n");
    let namespace = runtime.import("./use.ts").await.unwrap();
    assert_eq!(namespace.get("out").await.unwrap().into_json(), json!("pkg:12"));
    let required = run_cjs(&runtime, &root, &format!("return require({entry}).triple(2);")).await;
    assert_eq!(required, json!(6));
    let cjs_dir = serde_json::to_string(&base.join("cjs").display().to_string()).unwrap();
    let imported =
        run_cjs(&runtime, &root, &format!("const m = await import({cjs_dir} + '/index.js'); return m.inc(1);")).await;
    assert_eq!(imported, json!(2));
}

// `mid.mjs` waits only for its top-level-await dependency. Once it has run, a dynamic import of a
// module that imports it settles (vendored QuickJS patch, see `[patch.crates-io]`).
#[tokio::test]
async fn a_module_that_waited_for_top_level_await_can_be_imported_again() {
    let (_dir, root) = tempdir();
    write(&root, "leaf.mjs", "export const leaf = 1;\n");
    write(&root, "tla.mjs", "const mod = await import('./leaf.mjs');\nexport const value = mod.leaf;\n");
    write(&root, "mid.mjs", "import { value } from './tla.mjs';\nexport const mid = value;\n");
    write(&root, "three.mjs", "import { mid } from './mid.mjs';\nexport const three = mid + 2;\n");
    write(
        &root,
        "main.mjs",
        "const { mid } = await import('./mid.mjs');\nconst { three } = await import('./three.mjs');\nexport const out = [mid, three];\n",
    );
    let (runtime, _capture) = runtime(&root);
    let import = runtime.import("./main.mjs");
    let namespace =
        tokio::time::timeout(std::time::Duration::from_secs(20), import).await.expect("import settles").unwrap();
    assert_eq!(namespace.get("out").await.unwrap().into_json(), json!([1, 3]));
}

#[tokio::test]
async fn a_failed_import_in_a_cycle_can_be_imported_again() {
    let (_dir, root) = tempdir();
    let files = [
        ("a.ts", "import { b } from './b';\nimport { m } from './missing';\nexport const a = () => b() + m;\n"),
        ("b.ts", "import { a } from './a';\nimport './c';\nexport const b = () => typeof a;\n"),
        ("c.ts", "import './b';\nexport const c = 1;\n"),
        (
            "main.ts",
            r#"import { writeFileSync } from "node:fs";
const attempt = (file: string) => import(file).then(() => "loaded", (error) => error.code);
const failed = [];
for (const file of ["./a", "./b", "./c", "./a"]) failed.push(await attempt(file));
writeFileSync(new URL("./missing.ts", import.meta.url), "export const m = '!';");
export const result = [failed, await attempt("./c"), (await import("./a")).a()];
"#,
        ),
    ];
    for (name, source) in files {
        write(&root, name, source);
    }
    let (runtime, _capture) = runtime(&root);
    let module = runtime.import(root.join("main.ts").display().to_string()).await.unwrap();
    let missing = "ERR_MODULE_NOT_FOUND";
    let expected = json!([[missing, missing, missing, missing], "loaded", "function!"]);
    assert_eq!(module.get("result").await.unwrap().into_json(), expected);
}

#[tokio::test]
async fn require_of_an_es_module_that_is_loading_or_running_throws() {
    let (_dir, root) = tempdir();
    let probe = "try { module.exports = Object.keys(require(TARGET)); } catch (error) { module.exports = error.code; }";
    let attempt = "const attempt = (file) => { try { return Object.keys(require(file)); } catch (error) { return error.code ?? error.message; } };\n";
    let files = [
        // Required while its importer loads: directly, and through another module.
        (
            "loading.mjs",
            "import code from './loading.cjs';\nimport { z } from './z.mjs';\nexport const result = [code, z];\n",
        ),
        ("loading.cjs", &probe.replace("TARGET", "'./loading.mjs'")),
        ("far.mjs", "import code from './far.cjs';\nimport { z } from './z.mjs';\nexport const result = [code, z];\n"),
        ("far.cjs", &probe.replace("TARGET", "'./between.mjs'")),
        ("between.mjs", "import { result } from './far.mjs';\nexport const between = () => result;\n"),
        // Required while it runs: itself, and by a module that `require` loads.
        (
            "running.mjs",
            &format!("{attempt}export const z = 2;\nexport const result = [attempt('./running.mjs'), z];\n"),
        ),
        ("start.mjs", &format!("{attempt}export const z = 2;\nexport const result = [attempt('./back.mjs'), z];\n")),
        ("back.mjs", "import { z } from './start.mjs';\nexport const back = () => z;\n"),
        // The cycle fails before a later import of the module loads.
        (
            "ordered.mjs",
            &format!("{attempt}export const z = 2;\nexport const result = [attempt('./ordered-back.mjs'), z];\n"),
        ),
        ("ordered-back.mjs", "import { z } from './ordered.mjs';\nimport './missing.mjs';\nexport const back = z;\n"),
        ("z.mjs", "export const z = 2;\n"),
    ];
    for (name, source) in files {
        write(&root, name, source);
    }
    let (runtime, capture) = runtime(&root);
    for name in ["loading.mjs", "far.mjs", "running.mjs", "start.mjs", "ordered.mjs"] {
        let module = runtime.import(root.join(name).display().to_string()).await.unwrap();
        assert_eq!(module.get("result").await.unwrap().into_json(), json!(["ERR_REQUIRE_CYCLE_MODULE", 2]), "{name}");
    }
    for (name, call) in [("between.mjs", "between"), ("back.mjs", "back")] {
        let module = runtime.import(root.join(name).display().to_string()).await.unwrap();
        assert!(!module.call_method(call, Vec::new()).await.unwrap().is_undefined(), "{name} loads afterwards");
    }
    runtime.idle().await.unwrap();
    assert!(capture.uncaught.lock().unwrap().is_empty(), "{:?}", capture.uncaught.lock().unwrap());
}

#[tokio::test]
async fn require_of_a_linked_module_runs_it_while_its_imports_run() {
    let (_dir, root) = tempdir();
    let attempt = "const attempt = (file) => { try { return Object.keys(require(file)); } catch (error) { return error.code ?? error.message; } };\n";
    let first = |name: &str, target: &str| {
        (format!("{name}-first.mjs"), format!("{attempt}export const code = attempt('./{target}');\n"))
    };
    let top = |name: &str| {
        let source = format!(
            "import {{ code }} from './{name}-first.mjs';\nimport {{ s }} from './{name}-second.mjs';\nexport const top = 1;\nexport const result = [code, s];\n"
        );
        (format!("{name}.mjs"), source)
    };
    let back = "import * as top from './NAME.mjs';\nexport const s = 2;\nexport const later = () => top;\n";
    let mut files = vec![
        // `second.mjs` was linked with `top.mjs`, which is still running, and imports it.
        top("direct"),
        first("direct", "direct-second.mjs"),
        ("direct-second.mjs".into(), back.replace("NAME", "direct")),
        // The same through a third module.
        top("far"),
        first("far", "far-second.mjs"),
        (
            "far-second.mjs".into(),
            "import { t } from './far-third.mjs';\nexport const s = 2;\nexport const third = () => t;\n".into(),
        ),
        (
            "far-third.mjs".into(),
            "import * as top from './far.mjs';\nexport const t = 3;\nexport const later = () => top;\n".into(),
        ),
        // A module that `require` loads may import such a linked module.
        top("fresh"),
        first("fresh", "fresh-new.mjs"),
        ("fresh-new.mjs".into(), "import { s } from './fresh-second.mjs';\nexport const fresh = s;\n".into()),
        ("fresh-second.mjs".into(), back.replace("NAME", "fresh")),
        // What the module throws reaches `require` and the import of `top.mjs`.
        top("throws"),
        first("throws", "throws-second.mjs"),
        (
            "throws-second.mjs".into(),
            "import * as top from './throws.mjs';\nthrow new Error('second failed');\nexport const s = 2;\n".into(),
        ),
    ];
    files.sort();
    for (name, source) in &files {
        write(&root, name, source);
    }
    let (runtime, capture) = runtime(&root);
    let expected = [
        ("direct.mjs", json!([["later", "s"], 2])),
        ("far.mjs", json!([["s", "third"], 2])),
        ("fresh.mjs", json!([["fresh"], 2])),
    ];
    for (name, expected) in expected {
        let module = runtime.import(root.join(name).display().to_string()).await.unwrap();
        assert_eq!(module.get("result").await.unwrap().into_json(), expected, "{name}");
    }
    let error = runtime.import(root.join("throws.mjs").display().to_string()).await.unwrap_err();
    assert!(error.to_string().contains("second failed"), "{error}");
    runtime.idle().await.unwrap();
    assert!(capture.uncaught.lock().unwrap().is_empty(), "{:?}", capture.uncaught.lock().unwrap());
}

#[tokio::test]
async fn require_of_a_module_graph_with_top_level_await_throws() {
    let (_dir, root) = tempdir();
    let attempt = "const attempt = (file) => { try { return Object.keys(require(file)); } catch (error) { return error.code; } };\n";
    let main = format!(
        "{attempt}const result = [attempt('./main.mjs'), attempt('./late.mjs'), globalThis.lateRan ?? false];\nawait import('./late.mjs');\n\
         result.push(attempt('./late.mjs'), attempt('./then.mjs'), attempt('./imports-late.mjs'), attempt('./plain.mjs'));\n\
         export {{ result }};\n"
    );
    let files = [
        ("main.mjs", main.as_str()),
        ("late.mjs", "globalThis.lateRan = true;\nexport const late = await Promise.resolve(1);\n"),
        (
            "then.mjs",
            "export const x = await Promise.resolve(2);\nexport function then(resolve) { resolve('unwrapped'); }\n",
        ),
        ("imports-late.mjs", "import './late.mjs';\nexport const d = 1;\n"),
        ("plain.mjs", "export const plain = 1;\n"),
    ];
    for (name, source) in files {
        write(&root, name, source);
    }
    let (runtime, capture) = runtime(&root);
    let module = runtime.import(root.join("main.mjs").display().to_string()).await.unwrap();
    let refused = "ERR_REQUIRE_ASYNC_MODULE";
    // `main.mjs` is running, but top-level await fails first.
    let expected = json!([refused, refused, false, refused, refused, refused, ["plain"]]);
    assert_eq!(module.get("result").await.unwrap().into_json(), expected, "refused before it runs, and after");
    runtime.idle().await.unwrap();
    assert!(capture.uncaught.lock().unwrap().is_empty(), "{:?}", capture.uncaught.lock().unwrap());
}

#[tokio::test]
async fn require_of_an_es_module_returns_what_node_returns() {
    let (_dir, root) = tempdir();
    let files = [
        ("default.mjs", "export default 1;\nexport const a = 2;\n"),
        (
            "named.mjs",
            "const custom = { custom: 1 };\nexport { custom as 'module.exports' };\nexport const other = 3;\n",
        ),
        ("own.mjs", "export default 1;\nexport const __esModule = false;\n"),
        ("plain.mjs", "export const b = 1;\n"),
        ("tla.mjs", "export const late = await Promise.resolve(1);\n"),
        ("requires-tla.mjs", "export const inner = require('./tla.mjs');\n"),
        (
            "main.mjs",
            "const d = require('./default.mjs');\nlet nested;\n\
             try { require('./requires-tla.mjs'); } catch (error) { nested = [error.code, error.message.endsWith('tla.mjs')]; }\n\
             export const result = [Object.keys(d), d.__esModule, d.default, Object.getPrototypeOf(d), \
             Object.prototype.toString.call(d), require('./named.mjs'), Object.keys(require('./own.mjs')), \
             require('./own.mjs').__esModule, Object.keys(require('./plain.mjs')), nested];\n",
        ),
    ];
    for (name, source) in files {
        write(&root, name, source);
    }
    let (runtime, _capture) = runtime(&root);
    let module = runtime.import(root.join("main.mjs").display().to_string()).await.unwrap();
    let expected = json!([
        ["__esModule", "a", "default"],
        true,
        1,
        null,
        "[object Module]",
        {"custom": 1},
        ["__esModule", "default"],
        false,
        ["b"],
        // The error of the nested `require` names the module with top-level await.
        ["ERR_REQUIRE_ASYNC_MODULE", true]
    ]);
    assert_eq!(module.get("result").await.unwrap().into_json(), expected);
}

#[tokio::test]
async fn require_of_an_es_module_runs_no_other_jobs() {
    let (_dir, root) = tempdir();
    let files = [
        // `waits.mjs` must not finish while `entry.mjs`, which waits for it, still runs `requires.mjs`.
        (
            "entry.mjs",
            "import { a } from './waits.mjs';\nimport { b } from './requires.mjs';\nexport const result = [a, b];\n",
        ),
        ("waits.mjs", "export const a = await Promise.resolve('waited');\n"),
        ("requires.mjs", "export const b = require('./one.mjs').x + require('./two.mjs').x;\n"),
        ("one.mjs", "export const x = 1;\n"),
        ("two.mjs", "export const x = 2;\n"),
        // `require` returns the module itself, also when it exports `then`, and throws what it threw.
        (
            "then.mjs",
            "import './waits-then.mjs';\nimport { r } from './requires-then.mjs';\nexport const result = r;\n",
        ),
        ("waits-then.mjs", "await Promise.resolve('waited');\n"),
        (
            "requires-then.mjs",
            "let thrown;\ntry { require('./throws.mjs'); } catch (error) { thrown = error.message; }\nexport const r = [Object.keys(require('./thenable.mjs')), thrown];\n",
        ),
        ("thenable.mjs", "export function then(resolve) { resolve('unwrapped'); }\nexport const x = 2;\n"),
        ("throws.mjs", "throw new Error('thrown');\n"),
        // An import of a running module settles after it, also when the module requires another one.
        (
            "itself.mjs",
            "const order = [];\nimport('./itself.mjs').then((self) => order.push(Object.keys(self)));\nrequire('./one.mjs');\norder.push('ran');\nexport const result = order;\n",
        ),
        // A module with top-level await fails, also while another one waits.
        (
            "async.mjs",
            "import './waits-too.mjs';\nimport { b } from './requires-async.mjs';\nexport const result = b;\n",
        ),
        (
            "requires-async.mjs",
            "let code;\ntry { require('./late.mjs'); } catch (error) { code = error.code; }\nexport const b = code;\n",
        ),
        ("late.mjs", "export const late = await Promise.resolve(1);\n"),
        ("waits-too.mjs", "await Promise.resolve('waited');\n"),
    ];
    for (name, source) in files {
        write(&root, name, source);
    }
    let (runtime, capture) = runtime(&root);
    let expected = [
        ("entry.mjs", json!(["waited", 3])),
        ("itself.mjs", json!(["ran", ["result"]])),
        ("async.mjs", json!("ERR_REQUIRE_ASYNC_MODULE")),
        ("then.mjs", json!([["then", "x"], "thrown"])),
    ];
    for (name, expected) in expected {
        let module = runtime.import(root.join(name).display().to_string()).await.unwrap();
        runtime.idle().await.unwrap();
        assert_eq!(module.get("result").await.unwrap().into_json(), expected, "{name}");
    }
    assert!(capture.uncaught.lock().unwrap().is_empty(), "{:?}", capture.uncaught.lock().unwrap());
}

#[tokio::test]
async fn a_caught_require_failure_is_not_an_unhandled_rejection() {
    let (_dir, root) = tempdir();
    write(&root, "throws.mjs", "throw new Error('cannot import a module that is still loading');\n");
    let main = "let seen;\ntry { require('./throws.mjs'); } catch (error) { seen = [error.message, error.code ?? null]; }\nexport const result = seen;\n";
    write(&root, "main.mjs", main);
    let (runtime, capture) = runtime(&root);
    let module = runtime.import(root.join("main.mjs").display().to_string()).await.unwrap();
    let expected = json!(["cannot import a module that is still loading", null]);
    assert_eq!(module.get("result").await.unwrap().into_json(), expected);
    runtime.idle().await.unwrap();
    assert!(capture.uncaught.lock().unwrap().is_empty(), "{:?}", capture.uncaught.lock().unwrap());
}

#[test]
fn importing_a_failed_cycle_again_keeps_modules_made_by_the_host() {
    use pi_js::rquickjs::loader::{BuiltinLoader, BuiltinResolver};
    use pi_js::rquickjs::module::{Declarations, Exports, ModuleDef};
    use pi_js::rquickjs::{Context, Ctx, Module, Object, Result, Runtime};

    struct Host;
    impl ModuleDef for Host {
        fn declare(declarations: &Declarations<'_>) -> Result<()> {
            declarations.declare("value").map(drop)
        }
        fn evaluate<'js>(_ctx: &Ctx<'js>, exports: &Exports<'js>) -> Result<()> {
            exports.export("value", 7).map(drop)
        }
    }

    let runtime = Runtime::new().unwrap();
    let resolver = ["a", "b", "host"].into_iter().fold(BuiltinResolver::default(), |all, name| all.with_module(name));
    let loader = BuiltinLoader::default()
        .with_module("a", "import './b'; import './missing'; export const a = 1;")
        .with_module("b", "import './a'; export const b = 1;");
    runtime.set_loader(resolver, loader);
    let context = Context::full(&runtime).unwrap();
    context.with(|ctx| {
        let (host, evaluated) = Module::evaluate_def::<Host, _>(ctx.clone(), "host").unwrap();
        evaluated.finish::<()>().unwrap();
        for name in ["a", "b", "a", "b"] {
            let failed = Module::import(&ctx, name).and_then(|promise| promise.finish::<Object>());
            assert!(failed.is_err(), "{name}");
            ctx.catch();
        }
        assert_eq!(host.get::<_, i32>("value").unwrap(), 7);
        let again: Object = Module::import(&ctx, "host").unwrap().finish().unwrap();
        assert_eq!(again.get::<_, i32>("value").unwrap(), 7);
    });
}
