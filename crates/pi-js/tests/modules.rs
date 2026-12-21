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
async fn require_of_an_es_module_that_is_loading_throws_as_node_does() {
    let probe = "try { module.exports = Object.keys(require(TARGET)); } catch (error) { module.exports = error.code; }";
    let (_dir, root) = tempdir();
    let files = [
        (
            "direct.mjs",
            "import code from './direct.cjs';\nimport { z } from './z.mjs';\nexport const result = [code, z];\n",
        ),
        ("direct.cjs", &probe.replace("TARGET", "'./direct.mjs'")),
        ("far.mjs", "import code from './far.cjs';\nimport { z } from './z.mjs';\nexport const result = [code, z];\n"),
        ("far.cjs", &probe.replace("TARGET", "'./between.mjs'")),
        ("between.mjs", "import { result } from './far.mjs';\nexport const between = () => result;\n"),
        ("z.mjs", "export const z = 2;\n"),
    ];
    for (name, source) in files {
        write(&root, name, source);
    }
    let (runtime, _capture) = runtime(&root);
    for name in ["direct.mjs", "far.mjs"] {
        let module = runtime.import(root.join(name).display().to_string()).await.unwrap();
        assert_eq!(module.get("result").await.unwrap().into_json(), json!(["ERR_REQUIRE_CYCLE_MODULE", 2]), "{name}");
    }
    let between = runtime.import(root.join("between.mjs").display().to_string()).await.unwrap();
    assert_eq!(
        between.call_method("between", Vec::new()).await.unwrap().into_json(),
        json!(["ERR_REQUIRE_CYCLE_MODULE", 2])
    );
}
