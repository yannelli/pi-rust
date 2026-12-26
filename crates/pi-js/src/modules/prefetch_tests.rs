use std::time::{Duration, Instant};

use super::*;
use crate::runtime::{JsRuntime, JsRuntimeOptions};

#[path = "prefetch_cache_tests.rs"]
mod cache;

fn write(root: &Path, files: &[(&str, &str)]) {
    for (name, source) in files {
        std::fs::write(root.join(name), source).unwrap();
    }
}

fn key(root: &Path, name: &str) -> String {
    canonical(&root.join(name)).display().to_string()
}

fn limit() -> usize {
    std::thread::available_parallelism().map_or(1, |cores| cores.get()).saturating_sub(1).min(MAX_WORKERS)
}

/// Visit `roots` and all they request on this thread.
fn prefetch_here(shared: &Shared, root: &Path, roots: &[&str]) {
    {
        let mut state = shared.prefetch.lock();
        state.add(roots.iter().map(|name| key(root, name)).collect());
        state.workers += 1;
    }
    shared.prefetch.run(shared);
}

fn wait_until_idle(shared: &Shared) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while shared.prefetch.lock().workers > 0 {
        assert!(Instant::now() < deadline, "the workers end");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Import `name` and return the JSON of `globalThis.result`.
fn import(runtime: &JsRuntime, root: &Path, name: &str) -> String {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    tokio.block_on(async {
        runtime.import(key(root, name)).await.unwrap();
        runtime.eval("JSON.stringify(globalThis.result)").await.unwrap().as_str().unwrap().to_string()
    })
}

#[test]
fn follows_imports_and_requires_to_the_files_the_loader_transpiles() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let entry = "import type { T } from \"./types\";\nimport { b } from \"./b\";\nimport { readFileSync } from \"node:fs\";\n\
                 import data from \"./data.json\";\nexport const a: T = b + require(\"./c.cjs\") + data.n + readFileSync.length;\n";
    write(
        root,
        &[
            ("a.ts", entry),
            ("b.ts", "export const b = 1;\n"),
            ("c.cjs", "module.exports = require(\"./d.js\");\nexports.later = () => require(\"./e.js\");\n"),
            ("d.js", "module.exports = 2;\n"),
            ("e.js", "module.exports = 3;\n"),
            ("types.ts", "export type T = number;\n"),
            ("data.json", "{\"n\": 1}"),
        ],
    );
    let runtime = JsRuntime::new(JsRuntimeOptions::new(root)).unwrap();
    let shared = runtime.handle().shared().clone();
    let before = shared.transpiler.len();
    prefetch_here(&shared, root, &["a.ts"]);
    let state = shared.prefetch.lock();
    let mut seen: Vec<_> = state.seen.iter().map(|key| Path::new(key).file_name().unwrap().to_owned()).collect();
    seen.sort();
    assert_eq!(seen, ["a.ts", "b.ts", "c.cjs", "d.js"]);
    assert_eq!((state.active, state.workers), (0, 0));
    assert_eq!(shared.transpiler.len(), before + 4);
    assert_eq!(shared.prefetch.compiled.ready(), 2, "ES modules compile, CommonJS files only transpile");
}

/// `a` and `b` import each other. `a` has an import after `b`, which QuickJS has not read yet when
/// it loads `b`.
const CYCLE: [(&str, &str); 5] = [
    (
        "a.ts",
        "import { b } from \"./b.ts\";\nimport { d } from \"./d.ts\";\nexport const a = (): string => d + b();\nexport const own: number = 1;\n",
    ),
    ("b.ts", "import { own } from \"./a.ts\";\nimport { c } from \"./c.ts\";\nexport const b = () => `b${own}${c}`;\n"),
    ("c.ts", "export const c: string = \"c\";\n"),
    ("d.ts", "export const d: string = \"d\";\n"),
    ("main.ts", "import { a } from \"./a.ts\";\n(globalThis as any).result = [a(), a.toString()];\n"),
];

#[test]
fn modules_from_bytecode_and_from_source_link_in_import_cycles() {
    for from_source in [&[][..], &["a.ts"], &["b.ts"], &["c.ts"], &["main.ts"], &["a.ts", "b.ts"]] {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &CYCLE);
        let runtime = JsRuntime::new(JsRuntimeOptions::new(dir.path())).unwrap();
        let shared = runtime.handle().shared().clone();
        prefetch_here(&shared, dir.path(), &["main.ts"]);
        assert_eq!(shared.prefetch.compiled.ready(), 5);
        for name in from_source {
            // Loaded under another transpile result: the loader must not use the bytecode.
            let other = Arc::new(transpile(Path::new(name), "", shared.transpiler.options()).unwrap());
            assert!(shared.prefetch.compiled.take(&key(dir.path(), name), &other).is_none());
        }
        let result = import(&runtime, dir.path(), "main.ts");
        assert_eq!(result, r#"["db1c","() => d + b()"]"#, "from source: {from_source:?}");
        assert_eq!(shared.prefetch.compiled.ready(), 0);
    }
}

#[test]
fn a_failed_import_keeps_modules_loaded_from_bytecode() {
    let dir = tempfile::tempdir().unwrap();
    let main = "import { a } from \"./a.ts\";\nconst failed = await import(\"./broken.ts\").then(() => false, () => true);\n\
                const again = await import(\"./a.ts\");\n(globalThis as any).result = [failed, a(), again.a === a];\n";
    write(dir.path(), &CYCLE);
    write(dir.path(), &[("main.ts", main), ("broken.ts", "import \"./c.ts\";\nimport \"./missing.ts\";\n")]);
    let runtime = JsRuntime::new(JsRuntimeOptions::new(dir.path())).unwrap();
    prefetch_here(runtime.handle().shared(), dir.path(), &["main.ts", "broken.ts"]);
    assert_eq!(import(&runtime, dir.path(), "main.ts"), r#"[true,"db1c",true]"#);
}

#[test]
fn errors_from_bytecode_carry_the_positions_of_the_source() {
    let dir = tempfile::tempdir().unwrap();
    let boom = "interface Shape { size: number }\n\nexport function boom(shape: Shape): never {\n  throw new Error(`${shape.size}`);\n}\n";
    write(dir.path(), &[("boom.ts", boom), ("main.ts", "import { boom } from \"./boom.ts\";\n\nboom({ size: 1 });\n")]);
    let stack = |compiled: bool| {
        let runtime = JsRuntime::new(JsRuntimeOptions::new(dir.path())).unwrap();
        if compiled {
            prefetch_here(runtime.handle().shared(), dir.path(), &["main.ts"]);
            assert_eq!(runtime.handle().shared().prefetch.compiled.ready(), 2);
        }
        let tokio = tokio::runtime::Runtime::new().unwrap();
        tokio.block_on(runtime.import(key(dir.path(), "main.ts"))).unwrap_err().display_with_stack()
    };
    let from_bytecode = stack(true);
    assert!(from_bytecode.contains("boom.ts:4:") && from_bytecode.contains("main.ts:3:"), "{from_bytecode}");
    assert_eq!(from_bytecode, stack(false));
}

#[tokio::test]
async fn prefetched_parent_keeps_the_type_from_its_importer() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        &[
            ("parent.mjs", "export { default } from 'child-alias';"),
            (
                "hook.mjs",
                r#"
export async function resolve(name, context, next) {
  if (name === "child-alias") return { url: "test:real", shortCircuit: true };
  return next(name, context);
}
export async function load(url, context, next) {
  if (url === "test:real") return { format: "module", source: "export default 42", shortCircuit: true };
  if (url.endsWith("/parent.mjs")) return next(url, { ...context, importAttributes: {} });
  return next(url, context);
}
"#,
            ),
        ],
    );
    let runtime = JsRuntime::new(JsRuntimeOptions::new(root)).unwrap();
    let shared = runtime.handle().shared().clone();
    prefetch_here(&shared, root, &["parent.mjs"]);
    assert_eq!(shared.prefetch.compiled.ready(), 1);
    let source = r#"
import { register } from "node:module";
import { writeFileSync } from "node:fs";
const stage = step => writeFileSync(new URL("./stage", import.meta.url), step);
stage("register");
register("./hook.mjs", import.meta.url);
stage("prefetched parent");
export default (await import("./parent.mjs", { with: { type: "variant" } })).default;
"#;
    let module = tokio::time::timeout(Duration::from_secs(20), runtime.eval_module("main.mjs", source))
        .await
        .unwrap_or_else(|_| panic!("timeout at {:?}", std::fs::read_to_string(root.join("stage"))))
        .unwrap();
    assert_eq!(module.get("default").await.unwrap().into_json(), 42);
    assert_eq!(shared.prefetch.compiled.ready(), 0);
}

#[test]
fn files_with_import_attributes_compile_from_source() {
    let dir = tempfile::tempdir().unwrap();
    let main = "import data from \"./data.json\" with { type: \"json\" };\nimport { n } from \"./n.ts\";\n\
                const again = await import(\"./data.json\", { with: { type: \"json\" } });\n\
                (globalThis as any).result = [data.n + n, again.default === data];\n";
    write(dir.path(), &[("main.ts", main), ("n.ts", "export const n = 1;\n"), ("data.json", "{\"n\": 1}")]);
    let runtime = JsRuntime::new(JsRuntimeOptions::new(dir.path())).unwrap();
    let shared = runtime.handle().shared().clone();
    prefetch_here(&shared, dir.path(), &["main.ts"]);
    assert_eq!(shared.prefetch.compiled.ready(), 1);
    assert_eq!(import(&runtime, dir.path(), "main.ts"), "[2,true]");
}

#[test]
fn a_file_changed_after_the_prefetch_loads_its_new_text() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &[("main.ts", "(globalThis as any).result = \"old\";\nexport {};\n")]);
    let runtime = JsRuntime::new(JsRuntimeOptions::new(dir.path())).unwrap();
    prefetch_here(runtime.handle().shared(), dir.path(), &["main.ts"]);
    write(dir.path(), &[("main.ts", "(globalThis as any).result = \"new\";\nexport {};\n")]);
    assert_eq!(import(&runtime, dir.path(), "main.ts"), r#""new""#);
}

#[test]
fn ending_a_prefetch_drops_unused_bytecode_and_the_queue() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &CYCLE);
    let runtime = JsRuntime::new(JsRuntimeOptions::new(dir.path())).unwrap();
    let shared = runtime.handle().shared().clone();
    prefetch_here(&shared, dir.path(), &["main.ts"]);
    let claim = shared.prefetch.compiled.claim("late.ts", 0).unwrap();
    shared.prefetch.lock().add(vec!["queued.ts".into()]);
    shared.prefetch.end();
    assert_eq!(shared.prefetch.compiled.ready(), 0);
    drop(claim);
    shared.prefetch.queue(vec!["after.ts".into()], 0);
    assert!(shared.prefetch.compiled.claim("after.ts", 0).is_none(), "a visit of an ended round adds nothing");
    let state = shared.prefetch.lock();
    assert!(state.queue.is_empty() && !state.seen.contains("queued.ts"));
    assert_eq!((state.files, state.bytes), (0, 0), "the next round has a new budget");
}

#[test]
fn workers_stay_in_the_file_and_byte_budgets() {
    // The files and bytes already used, and the modules that still compile: `main.ts` alone fits.
    let main = CYCLE[4].1.len();
    for (files, bytes, compiled) in [(MAX_FILES, 0, 0), (MAX_FILES - 1, 0, 1), (0, MAX_SOURCE_BYTES - main, 1)] {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &CYCLE);
        let runtime = JsRuntime::new(JsRuntimeOptions::new(dir.path())).unwrap();
        let shared = runtime.handle().shared().clone();
        {
            let mut state = shared.prefetch.lock();
            (state.files, state.bytes) = (files, bytes);
        }
        prefetch_here(&shared, dir.path(), &["main.ts"]);
        assert_eq!((shared.prefetch.lock().workers, shared.prefetch.compiled.ready()), (0, compiled));
        assert!(shared.prefetch.lock().bytes <= MAX_SOURCE_BYTES);
        assert_eq!(import(&runtime, dir.path(), "main.ts"), r#"["db1c","() => d + b()"]"#);
    }
}

#[test]
fn a_later_prefetch_compiles_what_an_earlier_one_dropped() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &CYCLE);
    write(dir.path(), &[("first.ts", "import { c } from \"./c.ts\";\n(globalThis as any).result = c;\n")]);
    let runtime = JsRuntime::new(JsRuntimeOptions::new(dir.path())).unwrap();
    let shared = runtime.handle().shared().clone();
    prefetch_here(&shared, dir.path(), &["first.ts", "main.ts"]);
    assert_eq!(import(&runtime, dir.path(), "first.ts"), r#""c""#);
    shared.prefetch.end();
    prefetch_here(&shared, dir.path(), &["main.ts"]);
    assert_eq!(shared.prefetch.compiled.ready(), 4, "every module but the loaded ones");
    assert_eq!(import(&runtime, dir.path(), "main.ts"), r#"["db1c","() => d + b()"]"#);
}

#[test]
fn a_panicking_worker_frees_its_slot_and_its_module() {
    let prefetch = Prefetch::default();
    {
        let mut state = prefetch.lock();
        (state.workers, state.active) = (1, 1);
    }
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _worker = Worker { prefetch: &prefetch, retired: false };
        let _visit = Visit(&prefetch);
        let _claim = prefetch.compiled.claim("a.ts", 0).unwrap();
        panic!("a worker panics while it compiles");
    }));
    assert!(panicked.is_err());
    let state = prefetch.lock();
    assert_eq!((state.workers, state.active), (0, 0));
    assert!(prefetch.compiled.claim("a.ts", 0).is_some(), "nothing waits for the module");
}

#[test]
fn workers_share_one_pool_and_stop_with_the_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for index in 0..40 {
        let import = if index < 39 { format!("import \"./m{}\";\n", index + 1) } else { String::new() };
        write(root, &[(&format!("m{index}.ts"), &format!("{import}export const n{index}: number = {index};\n"))]);
    }
    let runtime = JsRuntime::new(JsRuntimeOptions::new(root)).unwrap();
    let shared = runtime.handle().shared().clone();
    let before = shared.transpiler.len();
    for _ in 0..3 {
        start(&shared, [root.join("m0.ts"), root.join("m20.ts")]);
        assert!(shared.prefetch.lock().workers <= limit());
    }
    wait_until_idle(&shared);
    write(root, &[("next.ts", "export const next = 1;\n")]);
    start(&shared, [root.join("next.ts")]);
    wait_until_idle(&shared);
    let done = if limit() > 0 { 41 } else { 0 };
    assert_eq!(shared.transpiler.len(), before + done, "a start after the workers ended runs again");
    for index in 40..240 {
        write(root, &[(&format!("m{index}.ts"), &format!("import \"./m{}\";\nexport const n = 1;\n", index + 1))]);
    }
    start(&shared, [root.join("m40.ts")]);
    drop(runtime);
    wait_until_idle(&shared);
    write(root, &[("late.ts", "export const late = 1;\n")]);
    let stopped = shared.transpiler.len();
    start(&shared, [root.join("late.ts")]);
    wait_until_idle(&shared);
    assert_eq!(shared.transpiler.len(), stopped, "nothing runs after shutdown");
}

/// The result of `main.ts` compiled from source, and from bytecode.
fn both(files: &[(&str, &str)]) -> [String; 2] {
    [false, true].map(|compiled| {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), files);
        let runtime = JsRuntime::new(JsRuntimeOptions::new(dir.path())).unwrap();
        if compiled {
            let roots: Vec<&str> = files.iter().map(|(name, _)| *name).collect();
            prefetch_here(runtime.handle().shared(), dir.path(), &roots);
            assert!(runtime.handle().shared().prefetch.compiled.ready() > 0);
        }
        import(&runtime, dir.path(), "main.ts")
    })
}

#[test]
fn constants_from_bytecode_behave_as_from_source() {
    let main = r#"const tag = (strings: TemplateStringsArray, ..._values: unknown[]) => strings;
const make = () => tag`a\n${1}b`;
class Counter { #n = 1; static #s = 2n ** 70n; bump() { return ++this.#n; } static s() { return String(Counter.#s); } }
const strings = make();
const flags = (value: object) => Object.values(Object.getOwnPropertyDescriptors(value)).map((d) => [d.writable, d.enumerable]);
(globalThis as any).result = [
    Object.isFrozen(strings), Object.isFrozen(strings.raw), strings.raw, make() === strings, flags(strings), flags(strings.raw),
    new Counter().bump(), Counter.s(), "\u{1F600}é".match(/\p{Emoji}/u)?.index, /(?<y>\d+)/.exec("in 2026")?.groups?.y,
    make.toString(), Counter.name, (function () { return this === undefined; })(), 0.1 + 0.2, -0 === 0, 1e400,
];
export {};
"#;
    let [source, bytecode] = both(&[("main.ts", main)]);
    assert_eq!(bytecode, source);
    assert!(source.starts_with("[true,true,"), "{source}");
}

#[test]
fn failed_and_circular_loads_from_bytecode_fail_as_from_source() {
    let main = r#"const attempt = (file: string) => import(file).then((m) => Object.keys(m), (error) => error.code);
const result = [];
for (const file of ["./a.ts", "./b.ts", "./c.ts", "./a.ts", "./loading.mjs"]) result.push(await attempt(file));
(globalThis as any).result = result;
export {};
"#;
    let [source, bytecode] = both(&[
        ("main.ts", main),
        ("a.ts", "import { b } from './b.ts';\nimport './missing.ts';\nexport const a = () => b;\n"),
        ("b.ts", "import { a } from './a.ts';\nimport './c.ts';\nexport const b = () => a;\n"),
        ("c.ts", "import './b.ts';\nexport const c = 1;\n"),
        (
            "loading.mjs",
            "import code from './loading.cjs';\nimport { z } from './z.mjs';\nexport const loading = [code, z];\n",
        ),
        ("loading.cjs", "try { require('./loading.mjs'); } catch (error) { module.exports = error.code; }\n"),
        ("z.mjs", "export const z = 2;\n"),
    ]);
    assert_eq!(bytecode, source);
    let missing = "\"ERR_MODULE_NOT_FOUND\"";
    assert_eq!(source, format!("[{missing},{missing},{missing},{missing},[\"loading\"]]"));
}

#[test]
fn star_exports_from_bytecode_are_as_ambiguous_as_from_source() {
    let main = r#"const names = async (file: string) => Object.keys(await import(file));
const named = await import("./named.ts").then(() => "resolved", (error) => error.name);
(globalThis as any).result = [await names("./barrel.ts"), await names("./same.ts"), named];
export {};
"#;
    let files = [
        ("main.ts", main),
        ("leaf.ts", "export const a = 1, b = 2;\n"),
        ("left.ts", "export { a as item, b as other } from './leaf.ts';\n"),
        ("right.ts", "export { b as item } from './leaf.ts';\n"),
        ("again.ts", "export { a as item } from './leaf.ts';\n"),
        ("barrel.ts", "export * from './left.ts';\nexport * from './right.ts';\n"),
        ("same.ts", "export * from './left.ts';\nexport * from './again.ts';\n"),
        ("named.ts", "import { item } from './barrel.ts';\nexport const value = item;\n"),
    ];
    let expected = r#"[["other"],["item","other"],"SyntaxError"]"#;
    assert_eq!(both(&files), [expected, expected]);
    for from_source in ["leaf.ts", "left.ts", "right.ts", "barrel.ts"] {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &files);
        let runtime = JsRuntime::new(JsRuntimeOptions::new(dir.path())).unwrap();
        let shared = runtime.handle().shared().clone();
        let roots: Vec<&str> = files.iter().map(|(name, _)| *name).filter(|name| *name != from_source).collect();
        prefetch_here(&shared, dir.path(), &roots);
        let other = Arc::new(transpile(Path::new(from_source), "", shared.transpiler.options()).unwrap());
        assert!(shared.prefetch.compiled.take(&key(dir.path(), from_source), &other).is_none());
        assert_eq!(import(&runtime, dir.path(), "main.ts"), expected, "{from_source} from source");
    }
}

#[test]
fn workers_compile_with_the_stack_limit_of_the_runtime() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &[("deep.js", &format!("export default {}1{};\n", "(".repeat(180), ")".repeat(180)))]);
    for (limit, compiled) in [(128 * 1024, 0), (8 * 1024 * 1024, 1)] {
        let mut options = JsRuntimeOptions::new(dir.path());
        options.max_stack_size = limit;
        let runtime = JsRuntime::new(options).unwrap();
        prefetch_here(runtime.handle().shared(), dir.path(), &["deep.js"]);
        assert_eq!(runtime.handle().shared().prefetch.compiled.ready(), compiled, "{limit}");
    }
}

#[test]
fn a_required_module_from_bytecode_fails_on_a_running_import_before_a_missing_one() {
    let dir = tempfile::tempdir().unwrap();
    let ordered = "let code;\ntry { require(\"./back.mjs\"); } catch (error) { code = error.code; }\nexport const z = 2;\n\
                   globalThis.result = code;\n";
    write(
        dir.path(),
        &[
            ("main.mjs", "import \"./ordered.mjs\";\n"),
            ("ordered.mjs", ordered),
            ("back.mjs", "import { z } from \"./ordered.mjs\";\nimport \"./missing.mjs\";\nexport const back = z;\n"),
        ],
    );
    let runtime = JsRuntime::new(JsRuntimeOptions::new(dir.path())).unwrap();
    let shared = runtime.handle().shared().clone();
    prefetch_here(&shared, dir.path(), &["main.mjs"]);
    assert_eq!(shared.prefetch.compiled.ready(), 3, "the required module is bytecode too");
    assert_eq!(import(&runtime, dir.path(), "main.mjs"), r#""ERR_REQUIRE_CYCLE_MODULE""#);
}
