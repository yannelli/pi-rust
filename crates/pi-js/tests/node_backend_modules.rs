//! The Node backend's module hooks: pi's resolver, virtual modules, registered sources, and
//! TypeScript through pi-js's transpiler, plus Node APIs QuickJS lacks.

use crate::common;
use crate::node_common;

use common::*;
use node_common::*;
use pi_js::VirtualModule;
use serde_json::json;

#[tokio::test]
async fn imports_esm_cjs_and_typescript_files() {
    let (_dir, root) = tempdir();
    write(&root, "lib/math.ts", "export const twice = (n: number): number => n * 2;\ninterface Unused { a: string }\n");
    write(&root, "lib/legacy.cjs", "module.exports = { name: 'legacy', dir: __dirname.endsWith('lib') };\n");
    write(&root, "lib/data.json", "{ \"answer\": 42 }\n");
    write(
        &root,
        "main.ts",
        r#"import { twice } from "./lib/math";
import legacy from "./lib/legacy.cjs";
import data from "./lib/data.json" with { type: "json" };
import { createRequire } from "node:module";
const viaRequire = require("./lib/legacy.cjs");
enum Color { Red = 1 }
export default { twice: twice(Color.Red), legacy, answer: data.answer, same: viaRequire === legacy, kind: typeof createRequire };
"#,
    );
    write(&root, "tsx/view.tsx", "const React = { createElement: (t: string) => t };\nexport default <div />;\n");
    let Some((runtime, capture)) = node_runtime(&root) else { return };
    let main = runtime.import_default("./main.ts").await.unwrap();
    assert_eq!(
        main.to_json().await.unwrap(),
        json!({ "twice": 2, "legacy": { "name": "legacy", "dir": true }, "answer": 42, "same": true, "kind": "function" })
    );
    let view = runtime.import_default(root.join("tsx/view.tsx").display().to_string()).await.unwrap();
    assert_eq!(view.to_json().await.unwrap(), json!("div"));
    assert_eq!(capture.stderr(), "");
}

#[tokio::test]
async fn imports_json_without_an_import_attribute() {
    let (_dir, root) = tempdir();
    write(&root, "lib/table.json", "{ \"anchors\": [\"a\", \"b\"] }\n");
    write(&root, "pkg/node_modules/dep/data.json", "{ \"dep\": true }\n");
    write(&root, "pkg/node_modules/dep/package.json", "{ \"name\": \"dep\", \"version\": \"1.0.0\" }\n");
    write(
        &root,
        "pkg/main.ts",
        r#"import table from "../lib/table.json";
import typed from "../lib/table.json" with { type: "json" };
import dep from "dep/data.json";
const dynamic = await import("../lib/table.json");
const required = require("../lib/table.json");
export default { anchors: table.anchors, same: table === typed && dynamic.default === table, dep, required: required.anchors };
"#,
    );
    let Some((runtime, capture)) = node_runtime(&root) else { return };
    let main = runtime.import_default("./pkg/main.ts").await.unwrap();
    assert_eq!(
        main.to_json().await.unwrap(),
        json!({ "anchors": ["a", "b"], "same": true, "dep": { "dep": true }, "required": ["a", "b"] })
    );
    assert_eq!(capture.stderr(), "");
}

#[tokio::test]
async fn virtual_modules_and_registered_sources() {
    let (_dir, root) = tempdir();
    let Some((runtime, _capture)) = node_runtime(&root) else { return };
    let vendor = root.join("vendor-not-on-disk");
    runtime.register_source_files([
        (
            vendor.join("lib/index.ts"),
            format!(
                "export {{ greet }} from {};\nexport const kind: string = 'vendor';\nglobalThis.vendorLoads = (globalThis.vendorLoads ?? 0) + 1;\n",
                json!(vendor.join("lib/greet.ts"))
            ),
        ),
        (vendor.join("lib/greet.ts"), "export const greet = (name: string) => `hi ${name}`;\n".into()),
    ]);
    runtime.register_virtual_module(
        "@earendil-works/pi-coding-agent",
        VirtualModule::Source(format!("export * from {};\n", json!(vendor.join("lib/index.ts")))),
    );
    runtime
        .register_virtual_module("@earendil-works/pi-agent-core", VirtualModule::Json(json!({ "a": 1, "delete": 2 })));
    write(
        &root,
        "ext.mjs",
        r#"import { greet, kind } from "@mariozechner/pi-coding-agent";
import * as direct from "@earendil-works/pi-coding-agent";
import core, { a } from "@earendil-works/pi-agent-core";
export default { greeting: greet("pi"), kind, same: direct.greet === greet, core, a };
"#,
    );
    write(
        &root,
        "ext.cjs",
        "const agent = require('@earendil-works/pi-coding-agent');\nmodule.exports = { greeting: agent.greet('cjs'), same: agent === require('@mariozechner/pi-coding-agent'), loads: globalThis.vendorLoads };\n",
    );
    let ext = runtime.import_default("./ext.mjs").await.unwrap();
    assert_eq!(
        ext.to_json().await.unwrap(),
        json!({ "greeting": "hi pi", "kind": "vendor", "same": true, "core": { "a": 1, "delete": 2 }, "a": 1 })
    );
    let version = runtime.eval("process.versions.node").await.unwrap().into_json();
    let version = pi_js::node_backend::NodeVersion::parse(version.as_str().unwrap()).unwrap();
    if version.has_register_hooks() {
        let cjs = runtime.import_default("./ext.cjs").await.unwrap();
        assert_eq!(cjs.to_json().await.unwrap(), json!({ "greeting": "hi cjs", "same": true, "loads": 1 }));
    } else {
        let error = runtime.import_default("./ext.cjs").await.unwrap_err();
        assert!(error.message.contains("22.15"), "{error:?}");
    }
}

#[tokio::test]
async fn registered_esm_absolute_imports_share_one_instance() {
    let (_dir, root) = tempdir();
    let Some((runtime, _capture)) = node_runtime(&root) else { return };
    let entry = root.join("vendor space/#entry.ts");
    let dependency = root.join("vendor space/#dependency.ts");
    let path = json!(dependency);
    let url = json!(url::Url::from_file_path(&dependency).unwrap().to_string());
    runtime.register_source_files([
        (
            dependency,
            "globalThis.dependencyLoads = (globalThis.dependencyLoads ?? 0) + 1;\nexport const value = {};\n".into(),
        ),
        (
            entry.clone(),
            format!(
                r#"import {{ value }} from {path};
import {{ value as viaUrl }} from {url};
export * from {path};
export async function check() {{
    const path = {path};
    const literal = await import({path});
    const computed = await import(path);
    const url = await import({url});
    return {{ same: [viaUrl, literal.value, computed.value, url.value].every(v => v === value), loads: globalThis.dependencyLoads }};
}}
"#
            ),
        ),
    ]);
    let version = runtime.eval("process.versions.node").await.unwrap().into_json();
    let version = pi_js::node_backend::NodeVersion::parse(version.as_str().unwrap()).unwrap();
    if version.has_register_hooks() {
        write(&root, "require-first.cjs", &format!("module.exports = require({}).check();\n", json!(entry)));
        let module = runtime.import("./require-first.cjs").await.unwrap();
        assert_eq!(module.get("default").await.unwrap().into_json(), json!({ "same": true, "loads": 1 }));
    }
    write(
        &root,
        "import-after.ts",
        &format!("import {{ check }} from {};\nexport default await check();\n", json!(entry)),
    );
    let result = runtime.import_default("./import-after.ts").await.unwrap();
    assert_eq!(result.to_json().await.unwrap(), json!({ "same": true, "loads": 1 }));
}

#[tokio::test]
async fn native_virtual_modules_fail_clearly() {
    let (_dir, root) = tempdir();
    let Some((runtime, _capture)) = node_runtime(&root) else { return };
    runtime.register_virtual_module(
        "native-thing",
        VirtualModule::native(|scope| {
            pi_js::rquickjs::Object::new(scope.ctx().clone()).map_err(|error| scope.caught(error))
        }),
    );
    let error = runtime.import("native-thing").await.unwrap_err();
    assert!(error.message.contains("Node backend"), "{error:?}");
}

#[tokio::test]
async fn child_process_fork_runs_on_real_node() {
    let (_dir, root) = tempdir();
    write(
        &root,
        "child.cjs",
        "process.on('message', (m) => { process.send({ echo: m, exec: process.execPath }); process.exit(0); });\n",
    );
    write(
        &root,
        "parent.cjs",
        r#"const { fork } = require("node:child_process");
module.exports = new Promise((resolve, reject) => {
  const child = fork(require("node:path").join(__dirname, "child.cjs"));
  child.on("message", (message) => resolve({ echo: message.echo, node: message.exec === process.execPath }));
  child.on("error", reject);
  child.send("ping");
});
"#,
    );
    let Some((runtime, _capture)) = node_runtime(&root) else { return };
    let module = runtime.import("./parent.cjs").await.unwrap();
    let outcome = module.get("default").await.unwrap().into_json();
    assert_eq!(outcome, json!({ "echo": "ping", "node": true }));
}

#[test]
fn require_rewrite_skips_strings_comments_and_regexes() {
    let Some(node) = node() else { return };
    let module = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/node_backend/js/require_rewrite.mjs");
    let cases = json!([
        ["const a = require(\"x\");", "const a = require.call(void 0, \"x\");"],
        [
            "s = \"require(\" + 'require(' + `require(${require(\"y\")})`;",
            "s = \"require(\" + 'require(' + `require(${require.call(void 0, \"y\")})`;"
        ],
        ["// require(a)\n/* require(b) */ x", "// require(a)\n/* require(b) */ x"],
        ["s.replace(/'/g, \"\\\\'\"); require ( 'z')", "s.replace(/'/g, \"\\\\'\"); require.call(void 0,  'z')"],
        ["a / b / require('w')", "a / b / require.call(void 0, 'w')"],
        [
            "obj.require('q'); o?.require(1); function require(n) {}",
            "obj.require('q'); o?.require(1); function require(n) {}"
        ],
        [
            "f(...require('s'), { k: require('t') })",
            "f(...require.call(void 0, 's'), { k: require.call(void 0, 't') })"
        ],
        ["#!/usr/bin/env node\nrequire('h')", "#!/usr/bin/env node\nrequire.call(void 0, 'h')"],
    ]);
    let script = format!(
        "import {{ hideRequireCalls }} from {url};\nconst cases = {cases};\nprocess.stdout.write(JSON.stringify(cases.map(([input]) => hideRequireCalls(input))));",
        url = json!(url::Url::from_file_path(&module).unwrap().to_string()),
    );
    let output = std::process::Command::new(node).args(["--input-type=module", "-e", &script]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let actual: Vec<String> = serde_json::from_slice(&output.stdout).unwrap();
    for (case, actual) in cases.as_array().unwrap().iter().zip(actual) {
        assert_eq!(actual, case[1].as_str().unwrap(), "input: {}", case[0]);
    }
}
