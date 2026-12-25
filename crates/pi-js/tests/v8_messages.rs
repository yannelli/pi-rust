//! Runtime errors QuickJS words like V8, so code that matches Node's messages behaves the same.
//! The expected messages are Node 22's.

use crate::common::assert_same_keys;
use crate::modules_cjs::import_result;
use serde_json::{Value, json};

const COLLECT: &str = "const out = {};\n\
    const t = async (name, f) => { try { await f(); out[name] = 'no error'; } \
    catch (e) { out[name] = `${e.constructor.name}: ${e.message}`; } };\n";

/// Run `cases` in an ES module, which pi compiles to bytecode first, and return each case's error.
async fn errors_of(cases: &str) -> Value {
    let main = format!("{COLLECT}{cases}export const result = out;\n");
    import_result(&[("main.mjs", &main)]).await
}

/// A call, `new`, spread, or for-of names the expression V8 prints; a value from a built-in has its type.
#[tokio::test]
async fn names_callees_iterables_and_constructors() {
    let result = errors_of(
        r##"const o = { a: null, f() { return 5; } }, u = undefined, n = null, five = 5;
await t('member', () => o.a());
await t('callResult', () => o.f()());
await t('optional', () => o.a?.b());
await t('computed', () => { const k = 'a'; o[k](); });
await t('stringKey', () => o['a']());
await t('identifier', () => u());
await t('newIdentifier', () => new five());
await t('newMember', () => new o.f());
await t('newLiteral', () => new 5());
await t('proxy', () => { const p = new Proxy({}, {}); p(); });
await t('builtinNumber', () => [1].map(1));
await t('builtinString', () => [1].map('abc'));
await t('builtinNull', () => [1].map(null));
await t('builtinIterable', () => new Map(5));
await t('reflectConstruct', () => Reflect.construct(() => 1, []));
await t('newSymbol', () => new Symbol());
await t('forOf', () => { for (const x of n) {} });
await t('forOfCall', () => { for (const x of o.f()) {} });
await t('spread', () => [...u]);
await t('spreadArgument', () => Math.max(...five));
await t('spreadArgumentNull', () => Math.max(...n));
await t('forAwait', async () => { for await (const x of 5) {} });
await t('iteratorResult', () => { for (const x of { [Symbol.iterator]() { return { next() { return 5; } }; } }) {} });
await t('iteratorMethodResult', () => [...{ [Symbol.iterator]() { return 5; } }]);
await t('arrayFromNull', () => Array.from(null));
"##,
    )
    .await;
    assert_same_keys(
        &result,
        &json!({
            "member": "TypeError: o.a is not a function",
            "callResult": "TypeError: o.f(...) is not a function",
            "optional": "no error",
            "computed": "TypeError: o[k] is not a function",
            "stringKey": "TypeError: o.a is not a function",
            "identifier": "TypeError: u is not a function",
            "newIdentifier": "TypeError: five is not a constructor",
            "newMember": "TypeError: o.f is not a constructor",
            "newLiteral": "TypeError: 5 is not a constructor",
            "proxy": "TypeError: p is not a function",
            "builtinNumber": "TypeError: number 1 is not a function",
            "builtinString": "TypeError: string \"abc\" is not a function",
            "builtinNull": "TypeError: object null is not a function",
            "builtinIterable": "TypeError: number 5 is not iterable (cannot read property Symbol(Symbol.iterator))",
            "reflectConstruct": "TypeError: () => 1 is not a constructor",
            "newSymbol": "TypeError: Symbol is not a constructor",
            "forOf": "TypeError: n is not iterable",
            "forOfCall": "TypeError: o.f is not a function or its return value is not iterable",
            "spread": "TypeError: u is not iterable",
            "spreadArgument": "TypeError: Spread syntax requires ...iterable[Symbol.iterator] to be a function",
            "spreadArgumentNull": "TypeError: n is not iterable (cannot read property null)",
            "forAwait": "TypeError: 5 is not async iterable",
            "iteratorResult": "TypeError: Iterator result 5 is not an object",
            "iteratorMethodResult": "TypeError: Result of the Symbol.iterator method is not an object",
            "arrayFromNull": "TypeError: object null is not iterable (cannot read property Symbol(Symbol.iterator))",
        }),
    );
}

mod patterns;

/// Destructuring names the source expression, the parameter's value, or V8's `.for` and `.catch`.
#[tokio::test]
async fn names_the_value_a_pattern_cannot_destructure() {
    let result = errors_of(
        r##"const n = null, u = undefined, o = { b: null, f() { return null; } };
await t('declaration', () => { const { a } = n; });
await t('member', () => { const { a } = o.b; });
await t('methodCall', () => { const { a } = o.f(); });
await t('assignment', () => { let a; ({ a } = u); });
await t('empty', () => { const {} = n; });
await t('rest', () => { const { ...r } = n; });
await t('withDefault', () => { const { a = 1 } = n; });
await t('nested', () => { const { a: { b } } = { a: null }; });
await t('parameter', () => { function f({ a }) {} f(); });
await t('parameterNull', () => { function f({ a }) {} f(null); });
await t('forOfBinding', () => { for (const { a } of [null]) {} });
await t('catchBinding', () => { try { throw null; } catch ({ a }) {} });
await t('array', () => { const [a] = n; });
await t('arrayCall', () => { const g = () => 5; const [a] = g(); });
await t('arrayMember', () => { const [a] = o.b; });
await t('arrayParameter', () => { function f([a]) {} f(5); });
"##,
    )
    .await;
    assert_same_keys(
        &result,
        &json!({
            "declaration": "TypeError: Cannot destructure property 'a' of 'n' as it is null.",
            "member": "TypeError: Cannot destructure property 'a' of 'o.b' as it is null.",
            "methodCall": "TypeError: Cannot destructure property 'a' of 'o.f(...)' as it is null.",
            "assignment": "TypeError: Cannot destructure property 'a' of 'u' as it is undefined.",
            "empty": "TypeError: Cannot destructure 'n' as it is null.",
            "rest": "TypeError: Cannot destructure 'n' as it is null.",
            "withDefault": "TypeError: Cannot read properties of null (reading 'a')",
            "nested": "TypeError: Cannot read properties of null (reading 'b')",
            "parameter": "TypeError: Cannot destructure property 'a' of 'undefined' as it is undefined.",
            "parameterNull": "TypeError: Cannot destructure property 'a' of 'object null' as it is null.",
            "forOfBinding": "TypeError: Cannot destructure property 'a' of '.for' as it is null.",
            "catchBinding": "TypeError: Cannot destructure property 'a' of '.catch' as it is null.",
            "array": "TypeError: n is not iterable",
            "arrayCall": "TypeError: g is not a function or its return value is not iterable",
            "arrayMember": "TypeError: object null is not iterable (cannot read property Symbol(Symbol.iterator))",
            "arrayParameter": "TypeError: number 5 is not iterable (cannot read property Symbol(Symbol.iterator))",
        }),
    );
}

#[tokio::test]
async fn words_property_and_builtin_errors_like_v8() {
    let result = errors_of(
        r##"class A { #x = 1; static get(o) { return o.#x; } m() {} }
await t('readUndefined', () => undefined.foo);
await t('readNull', () => { const v = null; return v[Symbol.iterator]; });
await t('setUndefined', () => { undefined.foo = 1; });
await t('tdz', () => { x; let x = 1; });
await t('constAssign', () => { const c = 1; c = 2; });
await t('readOnly', () => { 'use strict'; Object.freeze([1])[0] = 2; });
await t('notExtensible', () => { 'use strict'; Object.preventExtensions({}).a = 1; });
await t('classCall', () => A());
await t('privateBrand', () => A.get({}));
await t('bigintMix', () => 1n + 1);
await t('toFixed', () => (1).toFixed(101));
await t('arrayLength', () => new Array(-1));
await t('instanceofRight', () => ({}) instanceof 5);
await t('inOperand', () => 'a' in 5);
await t('circularJson', () => { const a = { b: { c: {} } }; a.b.c.d = a; JSON.stringify(a); });
await t('reflectGet', () => Reflect.get(1, 'a'));
await t('defineProperty', () => Object.defineProperty(1, 'a', {}));
await t('repeat', () => 'a'.repeat(-1));
await t('invalidDate', () => new Date(NaN).toISOString());
"##,
    )
    .await;
    assert_same_keys(
        &result,
        &json!({
            "readUndefined": "TypeError: Cannot read properties of undefined (reading 'foo')",
            "readNull": "TypeError: object null is not iterable (cannot read property Symbol(Symbol.iterator))",
            "setUndefined": "TypeError: Cannot set properties of undefined (setting 'foo')",
            "tdz": "ReferenceError: Cannot access 'x' before initialization",
            "constAssign": "TypeError: Assignment to constant variable.",
            "readOnly": "TypeError: Cannot assign to read only property '0' of object '[object Array]'",
            "notExtensible": "TypeError: Cannot add property a, object is not extensible",
            "classCall": "TypeError: Class constructor A cannot be invoked without 'new'",
            "privateBrand": "TypeError: Cannot read private member #x from an object whose class did not declare it",
            "bigintMix": "TypeError: Cannot mix BigInt and other types, use explicit conversions",
            "toFixed": "RangeError: toFixed() digits argument must be between 0 and 100",
            "arrayLength": "RangeError: Invalid array length",
            "instanceofRight": "TypeError: Right-hand side of 'instanceof' is not an object",
            "inOperand": "TypeError: Cannot use 'in' operator to search for 'a' in 5",
            "circularJson": "TypeError: Converting circular structure to JSON\n    --> starting at object with constructor 'Object'\n    |     property 'b' -> object with constructor 'Object'\n    |     property 'c' -> object with constructor 'Object'\n    --- property 'd' closes the circle",
            "reflectGet": "TypeError: Reflect.get called on non-object",
            "defineProperty": "TypeError: Object.defineProperty called on non-object",
            "repeat": "RangeError: Invalid count value: -1",
            "invalidDate": "RangeError: Invalid time value",
        }),
    );
}

/// pi rewrites `await x` as `__pi_au(await __pi_aw(x))`; messages must not show the helpers.
#[tokio::test]
async fn prints_an_awaited_value_as_an_intermediate_value() {
    let result = errors_of(
        r##"const o = {}, g = async () => null;
await t('member', async () => (await o).bar());
await t('call', async () => (await g())());
await t('destructure', async () => { const { a } = await g(); });
await t('iterate', async () => { for (const x of await g()) {} });
await t('spreadArgument', async () => Math.max(...await g()));
"##,
    )
    .await;
    assert_same_keys(
        &result,
        &json!({
            "member": "TypeError: (intermediate value).bar is not a function",
            "call": "TypeError: (intermediate value) is not a function",
            "destructure": "TypeError: Cannot destructure property 'a' of '(intermediate value)' as it is null.",
            "iterate": "TypeError: (intermediate value) is not iterable",
            "spreadArgument": "TypeError: (intermediate value) is not iterable (cannot read property null)",
        }),
    );
}

/// These built-ins are bytecode compiled into QuickJS, so a bytecode format change must rebuild them.
#[tokio::test]
async fn builtins_compiled_to_bytecode_load() {
    let result = import_result(&[(
        "main.mjs",
        "const fromAsync = await Array.fromAsync([1, Promise.resolve(2)]);\n\
         export const result = [fromAsync, Iterator.zip([[1], [2]]).toArray(), Iterator.zipKeyed({ a: [1] }).toArray()];\n",
    )])
    .await;
    assert_eq!(result, json!([[1, 2], [[1, 2]], [{ "a": 1 }]]));
}

/// A stack frame prints the function's name as UTF-8, `<anonymous>` for an empty or non-string
/// name, and the text before a NUL, as before the frames were formatted without C strings.
#[tokio::test]
async fn stack_frames_print_function_names() {
    let main = r#"const out = {};
function named() { null.x; }
const anon = [function () { null.x; }][0];
const é = { ünï() { null.x; } };
const emptyName = function () { null.x; }; Object.defineProperty(emptyName, 'name', { value: '' });
const nulName = function () { null.x; }; Object.defineProperty(nulName, 'name', { value: 'a\0b' });
const numName = function () { null.x; }; Object.defineProperty(numName, 'name', { value: 42 });
const wide = function () { null.x; }; Object.defineProperty(wide, 'name', { value: '漢字' });
const frame = (f) => { try { f(); } catch (e) { return e.stack.split('\n')[0].trim().replace(/\(.*[\\/]/, '('); } };
const cases = { named, anon, unicode: é.ünï, emptyName, nulName, numName, wide, evalCode: () => eval('null.x') };
for (const [k, f] of Object.entries(cases)) out[k] = frame(f);
export const result = out;
"#;
    let result = import_result(&[("main.mjs", main)]).await;
    assert_eq!(
        result,
        json!({
            "named": "at named (main.mjs:2:20)",
            "anon": "at <anonymous> (main.mjs:3:29)",
            "unicode": "at ünï (main.mjs:4:24)",
            "emptyName": "at <anonymous> (main.mjs:5:33)",
            "nulName": "at a (main.mjs:6:31)",
            "numName": "at <anonymous> (main.mjs:7:31)",
            "wide": "at 漢字 (main.mjs:8:28)",
            "evalCode": "at <eval> (<input>:1:1)"
        })
    );
}
