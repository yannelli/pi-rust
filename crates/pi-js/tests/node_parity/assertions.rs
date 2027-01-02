use serde_json::json;

const SCRIPT: &str = r##"
const assert = require('node:assert');
const { isDeepStrictEqual: strict } = require('node:util');
function compare(a, b) {
  let loose = true;
  try { assert.deepEqual(a, b, 'comparison'); }
  catch (e) { if (e.code !== 'ERR_ASSERTION') throw e; loose = false; }
  return [strict(a, b), loose];
}
const callback = () => 1;
const symbol = Symbol('id');
const error = new TypeError('boom');
const raise = () => { throw error; };
const messageOf = (fn) => { try { fn(); } catch (e) { return e.message; } };
async function outcome(fn) {
  try { await fn(); return 'ok'; }
  catch (e) { return e === error ? 'original' : e.code || e.name; }
}
return {
  functionIdentity: [compare({ callback }, { callback: () => 1 }), compare(callback, callback)],
  sparseArrayLength: [compare([], Array(1)), compare([1], [1,,]), compare(Array(2), Array(2))],
  urlHrefComparison: [compare(new URL('http://a/?x=1'), new URL('http://a/?x=2')),
    compare({ url: new URL('file:///a') }, { url: new URL('file:///a') })],
  weakCollectionIdentity: [compare(new WeakMap(), new WeakMap()), compare(new WeakSet(), new WeakSet())],
  boxedPrimitives: [compare(Object(1n), Object(2n)), compare(Object(symbol), Object(Symbol('id'))),
    compare(Object(symbol), Object(symbol))],
  nestedErrorDetails: [compare(new Error('x'), new Error('x', { cause: undefined })),
    compare(new Error('x', { cause: { n: 1 } }), new Error('x', { cause: { n: '1' } })),
    compare(new AggregateError([error]), new AggregateError([new Error('other')]))],
  exceptionObjectMatcher: [await outcome(() => assert.throws(raise, new TypeError('other'))),
    await outcome(() => assert.rejects(Promise.reject(error), new Error('boom'))),
    await outcome(() => assert.throws(raise, { missing: undefined })),
    await outcome(() => assert.throws(raise, {})), await outcome(() => assert.throws(raise, new TypeError('boom')))],
  exceptionClassMismatch: [await outcome(() => assert.throws(raise, RangeError)),
    await outcome(() => assert.rejects(Promise.reject(error), RangeError)),
    messageOf(() => assert.throws(() => { throw new (class TypeError extends Error {})('m'); }, TypeError)),
    messageOf(() => assert.throws(raise, function check() { return 1; }))],
  unwantedErrorFilters: [await outcome(() => assert.doesNotThrow(raise, /boom/)),
    await outcome(() => assert.doesNotThrow(raise, e => e === error)),
    await outcome(() => assert.doesNotReject(Promise.reject(error), RangeError)),
    await outcome(() => assert.doesNotReject(Promise.reject(error), /other/)),
    await outcome(() => assert.doesNotReject(Promise.reject(error), () => false))],
};
"##;

#[tokio::test]
async fn deep_comparisons_and_exception_matchers_follow_node() {
    super::check(SCRIPT, json!({
        "functionIdentity": [[false, false], [true, true]],
        "sparseArrayLength": [[false, false], [false, false], [true, true]],
        "urlHrefComparison": [[false, false], [true, true]],
        "weakCollectionIdentity": [[false, false], [false, false]],
        "boxedPrimitives": [[false, false], [false, false], [true, true]],
        "nestedErrorDetails": [[false, false], [false, true], [false, false]],
        "exceptionObjectMatcher": ["ERR_ASSERTION", "ERR_ASSERTION", "ERR_ASSERTION", "ERR_INVALID_ARG_VALUE", "ok"],
        "exceptionClassMismatch": [
            "ERR_ASSERTION",
            "ERR_ASSERTION",
            "The error is expected to be an instance of \"TypeError\". Received an error with identical name but a different prototype.\n\nError message:\n\nm",
            "The \"check\" validation function is expected to return \"true\". Received 1\n\nCaught error:\n\nTypeError: boom"
        ],
        "unwantedErrorFilters": ["ERR_ASSERTION", "ERR_ASSERTION", "original", "original", "original"]
    })).await;
}
