//! A value that is not iterable, or a call or `new` V8 finds as one, is named as V8 names it:
//! for-of, spread, array patterns, yield* and for await. The expected messages are Node 22's.

use crate::common::assert_same_keys;
use crate::modules_cjs::import_result;
use serde_json::Value;

#[tokio::test]
async fn iteration_errors_name_values_like_v8() {
    let result = import_result(&[("main.mjs", CASES)]).await;
    let expected: Value = serde_json::from_str(NODE_22).expect("expected messages are JSON");
    assert_same_keys(&result, &expected);
}

#[tokio::test]
async fn constructors_close_iterators_only_after_a_successful_step() {
    let main = r##"
const results = {};
for (const mode of ["null", "get", "next", "done", "value", "bad", "add"]) {
  const trace = [];
  for (const consume of [
    it => Array.from(it, () => { throw 1; }), it => Uint8Array.from(it),
    it => new Set(it), it => new WeakSet(it), it => new Map(it), it => new WeakMap(it),
    it => Object.fromEntries(it),
  ]) {
    let reads = 0, closes = 0, i = 0;
    const it = {
      length: 0,
      get [Symbol.iterator]() { reads++; return mode === "null" ? null : () => it; },
      get next() {
        if (mode === "get") throw 1;
        return () => {
          if (mode === "next") throw 1;
          if (mode === "bad") return 1;
          return {
            get done() { if (mode === "done") throw 1; return i++ > 0; },
            get value() { if (mode === "value") throw 1; return 1; }
          };
        };
      },
      return() { closes++; return {}; }
    };
    let status = "ok";
    try { consume(it); } catch { status = "err"; }
    trace.push([reads, closes, status].join(""));
  }
  results[mode] = trace.join(" ");
}
export const result = results;
"##;
    let result = import_result(&[("main.mjs", main)]).await;
    // Node 22.22.2: iterator getter reads, return calls and completion status.
    let expected = serde_json::json!({
            "null": "10ok 10ok 10err 10err 10err 10err 10err",
            "get": "10err 10err 10err 10err 10err 10err 10err",
            "next": "10err 10err 10err 10err 10err 10err 11err",
            "done": "10err 10err 10err 10err 10err 10err 11err",
            "value": "10err 10err 10err 10err 10err 10err 11err",
            "bad": "10err 10err 10err 10err 10err 10err 11err",
            "add": "11err 10ok 10ok 11err 11err 11err 11err"
    });
    assert_same_keys(&result, &expected);
}

#[tokio::test]
async fn spread_gets_the_iterator_once_and_does_not_close_a_failed_step() {
    let main = r##"
const out = {};
const record = (key, run) => {
  try { run(); out[key] = "no error"; } catch (error) { out[key] = error.message; }
};
const it = { [Symbol.iterator]() { return { next: 1 }; } };
function f() {}
record("literal", () => [...{ [Symbol.iterator]() { return {}; } }]);
record("array", () => [...it]);
record("call", () => Math.max(...it));
record("new", () => new f(...it));
record("eval", () => eval(...it));
class Base { constructor() {} }
class Child extends Base {
  constructor() { super(...it); f(...[], 1); }
}
record("super", () => new Child());
record("trailing", () => f(0, ...it,));
record("nbsp", () => eval("f(...5,\u00a0)"));
record("lineSeparator", () => eval("f(...it,\u2028)"));
record("bom", () => eval("f(...null,\ufeff)"));
record("middle", () => f(...it, 1));
record("multiple", () => f(...[], ...it));
record("middleNull", () => f(...null, 1));
record("multipleNumber", () => f(...[], ...5));
const trace = [];
for (const step of ["get", "step", "value", "done", "ok"]) {
  const xs = { get [Symbol.iterator]() {
    trace.push("iterator");
    return () => ({
      get next() {
        trace.push("next");
        if (step === "get") throw Error("get");
        return () => {
          if (step === "step") throw Error("step");
          if (step === "value") return { get value() { throw Error("value"); } };
          if (step === "done") return { get done() { throw Error("done"); } };
          return { done: true };
        };
      },
      return() { trace.push("return"); return {}; }
    });
  } };
  record(step, () => [...xs]);
}
out.trace = trace.join(" ");
export const result = out;
"##;
    let actual = import_result(&[("main.mjs", main)]).await;
    // Node 22.22.2.
    assert_same_keys(
        &actual,
        &serde_json::json!({
            "literal": "{(intermediate value)} is not iterable",
            "array": "it is not iterable",
            "call": "Math.max is not a function",
            "new": "f is not a function",
            "eval": "eval is not a function",
        "super": "super is not a function",
            "trailing": "f is not a function",
        "nbsp": "Spread syntax requires ...iterable[Symbol.iterator] to be a function",
        "lineSeparator": "f is not a function",
        "bom": "null is not iterable (cannot read property null)",
            "middle": "number 1 is not a function",
            "multiple": "number 1 is not a function",
            "middleNull": "object null is not iterable (cannot read property Symbol(Symbol.iterator))",
            "multipleNumber": "number 5 is not iterable (cannot read property Symbol(Symbol.iterator))",
            "get": "get",
            "step": "step",
            "value": "value",
            "done": "done",
            "ok": "no error",
            "trace": "iterator next iterator next iterator next iterator next iterator next"
        }),
    );
}

const CASES: &str = r##"Object.assign(globalThis, { a: 1, b: 2, n: null, o: {}, f: () => 1, g: undefined, big: 5n });
const sync = {
  forOfAnd: "for (const x of a && b) ;", forOfComma: "for (const x of (a, b)) ;", forOfCall: "for (const x of f()) ;",
  forOfRootCall: "for (const x of (0, g())) ;", forOfMember: "for (const x of o.k) ;", forOfNew: "for (const x of (0, new g)) ;",
  forOfConditional: "for (const x of a ? b : a) ;", forOfNullish: "for (const x of n ?? b) ;", forOfBigInt: "for (const x of 1n) ;",
  spreadAnd: "[...(a && b)]", spreadRootCall: "[...(0, g())]", spreadNew: "[...(0, new g)]", spreadBigInt: "[...big]",
  patternComma: "const [q] = (a, b)", patternRootCall: "const [q] = (0, g())", patternNew: "const [q] = (0, new g)",
  yieldStar: "(function*(){ yield* a })().next()", yieldStarWalk: "(function*(){ yield* g(); b; a })().next()",
  yieldStarComma: "(function*(){ yield* g(), b; a })().next()", yieldStarIf: "(function*(){ if (a) yield* g(); else b; a })().next()",
  yieldStarFor: "(function*(){ for (let i = 0; i < 1; i++) yield* g(); b })().next()",
  yieldStarForClosure: "(function*(){ for (let i = 0; i < 1; i++) { () => i; yield* g() } b })().next()",
  yieldStarTry: "(function*(){ try { yield* g() } catch (e) { throw e } finally { b } })().next()",
  yieldStarCall: "(function*(){ yield* g(); a })().next()", yieldStarNew: "(function*(){ yield* new g; a })().next()",
  yieldStarSwitch: "(function*(){ switch (a) { case 1: yield* g(); case 2: b } })().next()",
  yieldStarLabel: "(function*(){ l: yield* g(); b })().next()", yieldStarVar: "(function*(){ var v; yield* g(); let w; b; function q() {} ; })().next()",
  yieldStarForOf: "(function*(){ for (const x of [1]) yield* g(); b })().next()",
};
const async = {
  forAwaitNull: "for await (const x of n) ;", forAwaitNumber: "for await (const x of a) ;", forAwaitCall: "for await (const x of f()) ;",
  forAwaitRootCall: "for await (const x of (0, g())) ;", forAwaitNew: "for await (const x of (0, new g)) ;",
  forAwaitNotCallable: "for await (const x of { [Symbol.asyncIterator]: 1 }) ;",
  forAwaitResult: "for await (const x of { [Symbol.asyncIterator]() { return 1 } }) ;",
  forAwaitSyncResult: "for await (const x of { [Symbol.iterator]() { return 1 } }) ;",
};
const asyncGen = {
  asyncYieldStar: "yield* a", asyncYieldStarWalk: "yield* a; b", asyncYieldStarNew: "yield* new g", asyncYieldStarCall: "yield* g(); a",
};
const out = {};
const record = (name, err) => { out[name] = err ? `${err.constructor.name}: ${err.message}` : 'no error'; };
for (const [name, src] of Object.entries(sync)) {
  try { (0, eval)(src); record(name); } catch (err) { record(name, err); }
}
await Promise.all([
  ...Object.entries(async).map(([name, src]) => (0, eval)(`(async function () { ${src} })()`).then(() => record(name), (err) => record(name, err))),
  ...Object.entries(asyncGen).map(([name, src]) => (0, eval)(`(async function* () { ${src} })().next()`).then(() => record(name), (err) => record(name, err))),
]);
// pi's transpiler wraps each await of the module in helper calls, which V8 does not see
const nothing = async () => null;
await (async () => { for (const x of (0, await nothing())) ; })().then(() => record('awaitComma'), (err) => record('awaitComma', err));
await (async () => { for (const x of n ?? await nothing()) ; })().then(() => record('awaitNullish'), (err) => record('awaitNullish', err));
export const result = out;
"##;

const NODE_22: &str = r##"{
  "asyncYieldStar": "TypeError: undefined is not a function",
  "asyncYieldStarCall": "TypeError: yield* (intermediate value)(intermediate value)(intermediate value)(intermediate value)(intermediate value) is not async iterable",
  "asyncYieldStarNew": "TypeError: yield* (intermediate value)(intermediate value)(intermediate value)(intermediate value) is not a constructor",
  "asyncYieldStarWalk": "TypeError: undefined is not a function",
  "awaitComma": "TypeError: (0 , (intermediate value)) is not iterable",
  "awaitNullish": "TypeError: (n ?? (intermediate value)) is not iterable",
  "forAwaitCall": "TypeError: f(...) is not a function or its return value is not async iterable",
  "forAwaitNew": "TypeError: (0 , (intermediate value)) is not a constructor",
  "forAwaitNotCallable": "TypeError: number 1 is not a function",
  "forAwaitNull": "TypeError: Cannot read properties of null (reading 'Symbol(Symbol.asyncIterator)')",
  "forAwaitNumber": "TypeError: a is not async iterable",
  "forAwaitResult": "TypeError: Result of the Symbol.asyncIterator method is not an object",
  "forAwaitRootCall": "TypeError: (0 , g(...)) is not a function or its return value is not async iterable",
  "forAwaitSyncResult": "TypeError: Result of the Symbol.iterator method is not an object",
  "forOfAnd": "TypeError: number 2 is not iterable (cannot read property Symbol(Symbol.iterator))",
  "forOfBigInt": "TypeError: (intermediate value) is not iterable",
  "forOfCall": "TypeError: f is not a function or its return value is not iterable",
  "forOfComma": "TypeError: (a , b) is not iterable",
  "forOfConditional": "TypeError: number 2 is not iterable (cannot read property Symbol(Symbol.iterator))",
  "forOfMember": "TypeError: o.k is not iterable",
  "forOfNew": "TypeError: (0 , g) is not a constructor",
  "forOfNullish": "TypeError: (n ?? b) is not iterable",
  "forOfRootCall": "TypeError: (0 , g) is not a function or its return value is not iterable",
  "patternComma": "TypeError: number 2 is not iterable (cannot read property Symbol(Symbol.iterator))",
  "patternNew": "TypeError: (0 , g) is not a constructor",
  "patternRootCall": "TypeError: (0 , g) is not a function or its return value is not iterable",
  "spreadAnd": "TypeError: (a && b) is not iterable",
  "spreadBigInt": "TypeError: big is not iterable",
  "spreadNew": "TypeError: (0 , g) is not a constructor",
  "spreadRootCall": "TypeError: (0 , g) is not a function or its return value is not iterable",
  "yieldStar": "TypeError: number 1 is not iterable (cannot read property Symbol(Symbol.iterator))",
  "yieldStarCall": "TypeError: yield* (intermediate value)(intermediate value) is not iterable",
  "yieldStarComma": "TypeError: yield* (intermediate value) , b)(intermediate value) is not iterable",
  "yieldStarFor": "TypeError: yield* (intermediate value)(intermediate value) is not iterable",
  "yieldStarForClosure": "TypeError: yield* (intermediate value)(intermediate value)(intermediate value) is not iterable",
  "yieldStarForOf": "TypeError: yield* (intermediate value)(intermediate value) is not iterable",
  "yieldStarIf": "TypeError: yield* (intermediate value)(intermediate value)(intermediate value) is not iterable",
  "yieldStarLabel": "TypeError: yield* (intermediate value)(intermediate value) is not iterable",
  "yieldStarNew": "TypeError: yield* (intermediate value)(intermediate value) is not a constructor",
  "yieldStarSwitch": "TypeError: yield* (intermediate value)(intermediate value)(intermediate value) is not iterable",
  "yieldStarTry": "TypeError: yield* (intermediate value)(intermediate value)(intermediate value) is not iterable",
  "yieldStarVar": "TypeError: yield* (intermediate value)(intermediate value)(intermediate value) is not iterable",
  "yieldStarWalk": "TypeError: yield* (intermediate value)(intermediate value)(intermediate value) is not iterable"
}
"##;

/// Every statement of a generator was counted into each earlier yield* site one by one, so
/// 160,000 `yield*` statements took 11 s to compile.
#[tokio::test]
async fn many_yield_star_statements_compile_quickly() {
    const MAIN: &str = r#"Object.assign(globalThis, { b: 1, f: () => [], g: () => undefined });
const body = "yield* f();".repeat(160000) + "yield* g(); b; b";
const start = Date.now();
const gen = new Function(`return function* () { ${body} }`)();
const fast = Date.now() - start < 5000;
let message;
try { gen().next(); } catch (err) { message = `${err.constructor.name}: ${err.message}`; }
export const result = { fast, message };
"#;
    let result = import_result(&[("main.mjs", MAIN)]).await;
    let walk = "TypeError: yield* (intermediate value)(intermediate value)(intermediate value) is not iterable";
    assert_eq!(result, serde_json::json!({ "fast": true, "message": walk }));
}
