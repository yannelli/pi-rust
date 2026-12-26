mod common;

/// Every statement of a generator was counted into each earlier yield* site one by one, so
/// 160,000 `yield*` statements took 11 s to compile.
#[tokio::test]
async fn many_yield_star_statements_compile_quickly() {
    const MAIN: &str = r#"Object.assign(globalThis, { b: 1, f: () => [], g: () => undefined });
const body = "yield* f();".repeat(160000) + "yield* g(); b; b";
const start = process.cpuUsage();
const gen = new Function(`return function* () { ${body} }`)();
const { user, system } = process.cpuUsage(start);
let message;
try { gen().next(); } catch (err) { message = `${err.constructor.name}: ${err.message}`; }
export const result = { micros: user + system, message };
"#;
    let (_dir, root) = common::tempdir();
    let (runtime, _capture) = common::runtime(&root);
    let module = runtime.eval_module("main.mjs", MAIN).await.unwrap();
    let result = module.get("result").await.unwrap().into_json();
    let micros = result["micros"].as_f64().unwrap();
    assert!((0.0..5_000_000.0).contains(&micros), "yield* compilation used {micros} µs of CPU time");
    let walk = "TypeError: yield* (intermediate value)(intermediate value)(intermediate value) is not iterable";
    assert_eq!(result["message"], walk);
}
