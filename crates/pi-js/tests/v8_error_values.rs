//! Error descriptions built from JavaScript values, without invoking user code.

use crate::common::{run_cjs, runtime, tempdir};
use serde_json::json;

#[tokio::test]
async fn v8_error_values_preserve_utf16_and_use_node_clipping_rules() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    // Compare in JS because JSON cannot round-trip an unmatched surrogate through Rust.
    let result = run_cjs(
        &runtime,
        &root,
        r##"
"use strict";
const failures = {};
let cases = 0;
function expect(label, op, expected, name = "TypeError") {
  ++cases;
  try {
    op();
    failures[label] = "no error";
  } catch (e) {
    if (e.name !== name || e.message !== expected)
      failures[label] = JSON.stringify([e.name, e.message, expected]);
  }
}
const key = "漢🤖\0".repeat(80) + "\ud800tail";
const word = "A".repeat(300);
const value = key + "\udc00";
expect("read", () => null[key], "Cannot read properties of null (reading '" + key + "')");
expect("write", () => { (void 0)[key] = 1; }, "Cannot set properties of undefined (setting '" + key + "')");
expect("add", () => { Object.preventExtensions({})[key] = 2; },
       "Cannot add property " + key + ", object is not extensible");
const frozen = Object.freeze({ [key]: 0 });
expect("define", () => Object.defineProperty(frozen, key, { value: 1 }), "Cannot redefine property: " + key);
expect("read-only", () => { frozen[key] = 1; },
       "Cannot assign to read only property '" + key + "' of object '#<Object>'");
expect("delete", () => { delete frozen[key]; }, "Cannot delete property '" + key + "' of #<Object>");
expect("primitive", () => { value[key] = 0; }, "Cannot create property '" + key + "' on string '" + value + "'");
expect("in", () => key in value, "Cannot use 'in' operator to search for '" + key + "' in " + value);
expect("prototype", () => Object.create(value), "Object prototype may only be an Object or null: " + value);
expect("bigint", () => BigInt(value), "Cannot convert " + value + " to a BigInt", "SyntaxError");
for (const s of ["x".repeat(1000), "a".repeat(999) + "🤖", value.repeat(7), "x".repeat(2_000_000)]) {
  const display = s.length > 1000 ? s.slice(0, 1000) + "…" : s;
  expect("bigint" + s.length, () => BigInt(s), "Cannot convert " + display + " to a BigInt", "SyntaxError");
}
expect("flags", () => RegExp("", value), "Invalid flags supplied to RegExp constructor '" + value + "'", "SyntaxError");
expect("name", () => eval(word), word + " is not defined", "ReferenceError");
expect("tdz", () => eval("let " + word + "=" + word), "Cannot access '" + word + "' before initialization", "ReferenceError");
const C = eval("(class " + word + " {})");
expect("class", () => C(), "Class constructor " + word + " cannot be invoked without 'new'");
const cycle = new C();
cycle[key] = cycle;
expect("json", () => JSON.stringify(cycle), "Converting circular structure to JSON\n    --> starting at object with constructor '" +
       word + "'\n    --- property '" + key + "' closes the circle");
function resolver(label, input, display) {
  expect(label, () => new Promise(input), "Promise resolver " + display + " is not a function");
}
resolver("constructor", cycle, "#<" + word + ">");
resolver("tag", { toString: 0, [Symbol.toStringTag]: key }, "[object " + key + "]");
resolver("error", Object.assign(new Error(value), { name: key }), key + ": " + value);
let calls = 0;
function trap() { ++calls; throw Error("side effect"); }
resolver("getter", { get constructor() { trap(); }, get [Symbol.toStringTag]() { trap(); } }, "[object Object]");
resolver("proxy", new Proxy({}, { get: trap, getPrototypeOf: trap }), "#<Object>");
for (const s of ["x".repeat(100), "x".repeat(99) + "🤖", value]) {
  const display = s.length > 100 ? s.slice(0, 100) + "<...>" : s;
  expect("map" + s.length, () => [1].map(s), 'string "' + display + '" is not a function');
}
for (const s of ["🙉".repeat(64), "a".repeat(129), value]) {
  const display = "Symbol(" + (s.length > 128 ? s.slice(0, 56) + "...<omitted>..." + s.slice(-56) : s) + ")";
  expect("symbol" + s.length, () => null[Symbol(s)], "Cannot read properties of null (reading '" + display + "')");
  resolver("global" + s.length, Symbol.for(s), display);
}
for (const size of [118, 119, 400]) {
  const source = "()=>{/*" + "東".repeat(size) + "*/}";
  const arrow = eval(source);
  const display = source.length > 128 ? source.slice(0, 111) + "...<omitted>..." + source.slice(-2) : source;
  expect("arrow" + size, () => Reflect.construct(arrow, []), display + " is not a constructor");
}
let coercions = 0;
for (const text of ["gg", "uv", "a\0\ud800"]) {
  const flags = { toString() { ++coercions; return text; } };
  const message = "Invalid flags supplied to RegExp constructor '" + text + "'";
  expect("flags ctor " + text, () => RegExp("", flags), message, "SyntaxError");
  expect("flags compile " + text, () => /x/.compile("", flags), message, "SyntaxError");
}
return { failures, cases, calls, coercions };
"##,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(result, json!({"failures": {}, "cases": 42, "calls": 0, "coercions": 6}));
}

#[tokio::test]
async fn builtin_argument_errors_match_node_before_iterator_access() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let result = run_cjs(
        &runtime,
        &root,
        r##"
const failures = [];
let cases = 0;
function expect(op, message, name = "TypeError") {
  cases++;
  try {
    op();
    failures.push([message, "no error"]);
  } catch (e) {
    if (e.name !== name || e.message !== message) failures.push([message, e.name, e.message]);
  }
}
for (const name of ["map", "filter", "some", "every", "forEach", "reduce", "reduceRight", "find", "findIndex",
                    "findLast", "findLastIndex"]) {
  for (const receiver of [null, undefined]) {
    expect(() => Array.prototype[name].call(receiver, 1), "Array.prototype." + name + " called on null or undefined");
  }
}
for (const value of [1, null, undefined, 2n, false, "foo", Symbol("s")]) {
  const message = "Iterator value " + String(value) + " is not an entry object";
  expect(() => new Map([value]), message);
  expect(() => new WeakMap([value]), message);
  expect(() => Object.fromEntries([value]), message);
}
const accesses = [];
const receiver = {
  get next() { accesses.push("next"); return () => ({ done: true }); },
  get return() { accesses.push("return"); }
};
for (const name of ["map", "filter", "flatMap", "some", "every", "forEach", "find", "reduce", "take", "drop", "toArray"]) {
  const method = Iterator.prototype[name];
  const label = "Iterator.prototype." + name;
  expect(() => method.call(1, 1), label + " called on non-object");
  if (name === "take" || name === "drop") {
    for (const value of [-1.5, "bad", undefined, NaN]) {
      expect(() => method.call(receiver, value), String(value) + " must be positive", "RangeError");
    }
    expect(() => method.call(receiver, { valueOf() { throw new Error("coercion"); } }), "coercion", "Error");
  } else if (name !== "toArray") {
    const description = name === "flatMap" ? label : 'string "' + label + '"';
    expect(() => method.call(receiver, 1), description + " is not a function");
  }
}
expect(() => [][Symbol.iterator]().reduce(() => 0), "Reduce of a done iterator with no initial value");
for (const name of ["constructor", Symbol.toStringTag]) {
  const setter = Object.getOwnPropertyDescriptor(Iterator.prototype, name).set;
  const property = name === "constructor" ? ".constructor" : "[Symbol.toStringTag]";
  expect(() => setter.call(1, 1), "set Iterator.prototype" + property + " called on non-object");
}
const symbol = Symbol.prototype;
for (const [method, suffix] of [
  [symbol.toString, ".toString"], [symbol.valueOf, ".valueOf"],
  [Object.getOwnPropertyDescriptor(symbol, "description").get, ".description"],
  [symbol[Symbol.toPrimitive], " [ @@toPrimitive ]"]
]) {
  expect(() => method.call(null), "Symbol.prototype" + suffix + " requires that 'this' be a Symbol");
}
expect(() => Symbol.keyFor(42), "42 is not a symbol");
for (const method of [BigInt.asIntN, BigInt.asUintN]) {
  for (const bits of [-1, Infinity, 2 ** 53]) {
    expect(() => method(bits, 2n), "Invalid value: not (convertible to) a safe integer", "RangeError");
  }
  expect(() => method({ valueOf() { throw new RangeError("bits"); } }, 2n), "bits", "RangeError");
}
expect(() => 2n ** -1n, "undefined must be positive", "RangeError");
return { failures, cases, accesses };
"##,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(result, json!({"failures": [], "cases": 89, "accesses": []}));
}
