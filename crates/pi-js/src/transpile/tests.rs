use std::path::Path;
use std::sync::Arc;

use super::*;

fn run(path: &str, source: &str) -> Transpiled {
    transpile(Path::new(path), source, &TranspileOptions::default()).unwrap()
}

#[test]
fn strips_types_and_keeps_runtime_constructs() {
    let source = r#"
import type { Foo } from "./types";
import { used, onlyType } from "./mod";
interface Shape { size: number }
type Alias = string | number;
enum Color { Red, Green = 5 }
namespace NS { export const x = 1; }
class Point { constructor(private x: number, public readonly y: number) {} }
export function area<T extends Shape>(shape: T, extra?: onlyType): number {
    return (shape.size as number) satisfies number;
}
export default used(Color.Green, NS.x, new Point(1, 2));
"#;
    let out = run("/ext/index.ts", source);
    assert_eq!(out.format, ModuleFormat::Esm);
    assert!(!out.code.contains("interface"));
    assert!(!out.code.contains("onlyType"), "type-only import is elided: {}", out.code);
    assert!(!out.code.contains("./types"));
    assert!(out.code.contains("Color[Color[\"Red\"] = 0] = \"Red\""), "{}", out.code);
    assert!(out.code.contains("this.x = x"));
    assert!(out.map.is_some());
}

#[test]
fn lowers_legacy_decorators_to_external_helpers() {
    let source = "function dec(t: any, k: string) {}\nexport class A { @dec method(): void {} }\n";
    let out = run("/ext/a.ts", source);
    assert!(out.code.contains("babelHelpers.decorate"), "{}", out.code);
}

#[test]
fn compiles_tsx_with_the_classic_runtime() {
    let out = run("/ext/view.tsx", "export const view = (n: number) => <Box size={n}><>hi</></Box>;\n");
    assert!(out.code.contains("React.createElement(Box"), "{}", out.code);
    assert!(out.code.contains("React.Fragment"));
    let options = TranspileOptions { jsx_pragma: "h".into(), jsx_fragment: "Fragment".into() };
    let custom = transpile(Path::new("/ext/v.jsx"), "export default <a/>;", &options).unwrap();
    assert!(custom.code.contains("h(\"a\""), "{}", custom.code);
}

#[test]
fn detects_module_formats() {
    assert_eq!(run("/a.js", "module.exports = 1;").format, ModuleFormat::CommonJs);
    assert_eq!(run("/a.js", "export const a = 1;").format, ModuleFormat::Esm);
    assert_eq!(run("/a.js", "const x = import.meta.url;").format, ModuleFormat::Esm);
    assert_eq!(run("/a.js", "await Promise.resolve(1);").format, ModuleFormat::Esm);
    assert_eq!(run("/a.cjs", "if (true) return; exports.a = 1;").format, ModuleFormat::CommonJs);
    assert_eq!(run("/a.mts", "const a: number = 1;").format, ModuleFormat::Esm);
    assert_eq!(run("/a.ts", "const fs = require('fs');").format, ModuleFormat::CommonJs);
    let js = run("/a.js", "exports.a = 1;");
    assert_eq!(js.code, "exports.a = 1;");
    assert!(js.map.is_none());
}

#[test]
fn reports_cjs_globals_used_by_es_modules() {
    let used = run("/a.ts", "export const here: string = __dirname + require('x');");
    assert_eq!(used.free_globals, FreeGlobals { require: true, dirname: true, filename: false });
    let declared = run("/a.js", "const __dirname = '.'; export default __dirname;");
    assert_eq!(declared.free_globals, FreeGlobals::default());
}

#[test]
fn lists_the_modules_a_file_requests_in_source_order() {
    let source = r#"
import type { T } from "./types";
export { b } from "./b";
import { a } from "./a";
import "./a";
const c = require("./c.cjs"), dynamic = require(name), two = require("x", "y");
function later() { return require("./later"); }
const lazy = () => require("./lazy-cjs");
if (process.platform === "win32") require("./windows");
const native = process.env.NATIVE ? require("./native") : null, optional = globalThis.x || require("./fallback");
export const value: T = a + c + (await import("./lazy"));
"#;
    let requests = run("/ext/index.ts", source).requests;
    assert_eq!(requests.imports, ["./b", "./a"]);
    assert_eq!(requests.requires, ["./c.cjs"], "calls inside functions and conditions may not run");
    assert_eq!(run("/ext/plain.js", "export default 1;").requests, ModuleRequests::default());
}

#[test]
fn threads_wait_for_a_source_another_thread_transpiles() {
    let cache = TranspileCache::new(TranspileOptions::default(), None);
    let start = std::sync::Barrier::new(4);
    let lookup = || {
        start.wait();
        cache.get_or_transpile(Path::new("/a.ts"), "export const a: number = 1;").unwrap()
    };
    let results: Vec<Arc<Transpiled>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4).map(|_| scope.spawn(lookup)).collect();
        workers.into_iter().map(|worker| worker.join().unwrap()).collect()
    });
    assert!(results.iter().all(|result| Arc::ptr_eq(result, &results[0])));
    assert_eq!(cache.len(), 1);
    assert!(cache.get_or_transpile(Path::new("/bad.ts"), "const = ;").is_err());
    assert!(cache.get_or_transpile(Path::new("/bad.ts"), "const = ;").is_err(), "a failure leaves no pending entry");
}

#[test]
fn syntax_errors_point_at_the_original_source() {
    let error =
        transpile(Path::new("/ext/bad.ts"), "const a = 1;\nconst b: = 2;\n", &TranspileOptions::default()).unwrap_err();
    assert_eq!(error.name, "SyntaxError");
    assert!(error.message.contains("/ext/bad.ts:2:"), "{}", error.message);
    assert_eq!(error.data.as_ref().unwrap()["line"], 2);
}

#[test]
fn source_maps_lead_back_to_typescript_lines() {
    let source =
        "interface A {\n  a: number;\n}\n\ntype B = A;\nexport function boom(): never {\n  throw new Error('x');\n}\n";
    let out = run("/ext/boom.ts", source);
    let line = out.code.lines().position(|line| line.contains("throw new Error")).unwrap() as u32 + 1;
    let column = out.code.lines().nth(line as usize - 1).unwrap().find("throw").unwrap() as u32 + 1;
    let original = out.map.unwrap().original(line, column).unwrap();
    assert_eq!(original.line, 7);
}

#[test]
fn binary_entries_preserve_source_maps_and_reject_damage() {
    let mut ts = run("/ext/a.ts", "import { n } from './b'; export const text: string = `你好\n${n}`;");
    ts.map.as_mut().unwrap().tokens.push([65534, 65535, 65536, 100_000]);
    let cjs = run("/ext/a.cjs", "exports.a = require('./b');");
    for value in [ts, cjs] {
        let mut bytes = binary::encode("key", &value).unwrap();
        assert_eq!(binary::decode("key", &bytes), Some(value));
        assert_eq!(binary::decode("other", &bytes), None);
        assert_eq!(binary::decode("key", &bytes[..bytes.len() - 1]), None);
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        assert_eq!(binary::decode("key", &bytes), None);
    }
}

#[test]
fn declaration_files_do_not_share_a_cache_entry_with_scripts() {
    let cache = TranspileCache::default();
    let source = "export const a = 1;";
    let script = cache.get_or_transpile(Path::new("/a.ts"), source).unwrap();
    let declaration = cache.get_or_transpile(Path::new("/a.d.ts"), source).unwrap();
    assert!(!Arc::ptr_eq(&script, &declaration));
}

#[test]
fn cache_reuses_entries_by_content() {
    let dir = tempfile::tempdir().unwrap();
    let cache = TranspileCache::new(TranspileOptions::default(), Some(dir.path().to_path_buf()));
    let a = cache.get_or_transpile(Path::new("/a.ts"), "export const a: number = 1;").unwrap();
    let b = cache.get_or_transpile(Path::new("/b.ts"), "export const a: number = 1;").unwrap();
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(cache.len(), 1);
    let fresh = TranspileCache::new(TranspileOptions::default(), Some(dir.path().to_path_buf()));
    let c = fresh.get_or_transpile(Path::new("/c.ts"), "export const a: number = 1;").unwrap();
    assert_eq!(*a, *c);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn in_memory_lookups_neither_write_nor_read_the_disk() {
    let dir = tempfile::tempdir().unwrap();
    let cache = TranspileCache::new(TranspileOptions::default(), Some(dir.path().to_path_buf()));
    let built_in = cache.get_or_transpile_in_memory(Path::new("/host.ts"), "export const b: number = 2;").unwrap();
    assert!(Arc::ptr_eq(
        &built_in,
        &cache.get_or_transpile_in_memory(Path::new("/host.ts"), "export const b: number = 2;").unwrap()
    ));
    assert_eq!(std::fs::read_dir(dir.path()).map(Iterator::count).unwrap_or(0), 0);
    let disk = TranspileCache::new(TranspileOptions::default(), Some(dir.path().to_path_buf()));
    disk.get_or_transpile(Path::new("/user.ts"), "export const c: number = 3;").unwrap();
    let entry = std::fs::read_dir(dir.path()).unwrap().next().unwrap().unwrap().path();
    std::fs::write(&entry, "not json").unwrap();
    let fresh = TranspileCache::new(TranspileOptions::default(), Some(dir.path().to_path_buf()));
    let again = fresh.get_or_transpile_in_memory(Path::new("/user.ts"), "export const c: number = 3;").unwrap();
    assert!(again.code.contains("const c = 3"), "{}", again.code);
}
