use serde_json::json;

const SCRIPT: &str = r##"
const { inspect, formatWithOptions } = require('node:util');
const original = inspect.defaultOptions;
const saved = { ...original };
let defaults;
try {
  inspect.defaultOptions = { depth: 0 };
  inspect.defaultOptions = { sorted: true };
  defaults = [original === inspect.defaultOptions, Object.isSealed(original),
    inspect.defaultOptions.maxArrayLength, inspect({ z: 1, a: { nested: true } })];
  try { inspect.defaultOptions = null; } catch (e) { defaults.push(e.code); }
} finally { inspect.defaultOptions = saved; }
const hook = { [inspect.custom](depth, opts) {
  return [depth, opts.depth, opts.label, opts.showProxy, 'seen' in opts, 'circular' in opts,
    'indentationLvl' in opts, opts.stylize('text', 'string')].join('/');
} };
const props = { get a() { return this.b.x; }, get b() { return { x: 7 }; }, set b(v) {} };
let reads = 0;
const arr = Object.defineProperty([1], '0', { get() { return ++reads; } });
const numeric = { numericSeparator: true };
const longestFirst = { sorted: (a, b) => String(b).length - String(a).length };
const sparse = [,, 1, , 2, 3];
return {
  inspectDefaults: defaults,
  customInspectOptions: inspect({ hook }, { depth: Infinity, label: 'ext' }),
  inspectGetters: [inspect(props, { getters: 'get' }), inspect(props, { getters: 'set' }),
    inspect({ get bad() { throw Error('oops'); } }, { getters: true })],
  inspectArrayAccessors: [inspect(arr), reads, inspect(arr, { getters: true }), reads],
  inspectSortedEntries: [inspect(new Set([3, 1, 2]), { sorted: true }),
    inspect(new Map([[1, 'a'], [2, 'long']]), longestFirst),
    inspect(Object.assign([1, 20], { abc: 1, a: 'long', [Symbol('k')]: 3 }), longestFirst)],
  inspectCollectionLimits: [inspect(new Set([3, 1, 2]), { maxArrayLength: 1 }),
    inspect(new Map([[1, 'a'], [2, 'b']]), { maxArrayLength: 1 })],
  inspectSparseLimits: [inspect(sparse, { maxArrayLength: 2 }), inspect(Array(1000), { maxArrayLength: 1 })],
  inspectNumericSeparators: [inspect([-1234567.12345, 1234567n, -0], numeric),
    formatWithOptions(numeric, '%s %d %i %f', 1234, '4567', '0xFFFF', '12345.6789')],
  inspectControlEscapes: inspect(['\x1b[31m', '\v\x7f\x85']),
};
"##;

#[tokio::test]
async fn inspect_options_and_collection_output_match_node() {
    super::check(
        SCRIPT,
        json!({
            "inspectDefaults": [true, true, 100, "{ a: [Object], z: 1 }", "ERR_INVALID_ARG_TYPE"],
            "customInspectOptions": "{ hook: Infinity/Infinity/ext/false/false/false/false/text }",
            "inspectGetters": [
                "{ a: [Getter: 7], b: [Getter/Setter] }",
                "{ a: [Getter], b: [Getter/Setter] { x: 7 } }",
                "{ bad: [Getter: <Inspection threw (oops)>] }"
            ],
            "inspectArrayAccessors": ["[ [Getter] ]", 0, "[ [Getter: 1] ]", 1],
            "inspectSortedEntries": [
                "Set(3) { 1, 2, 3 }",
                "Map(2) { 2 => 'long', 1 => 'a' }",
                "[ 1, 20, [Symbol(k)]: 3, a: 'long', abc: 1 ]"
            ],
            "inspectCollectionLimits": [
                "Set(3) { 3, ... 2 more items }",
                "Map(2) { 1 => 'a', ... 1 more item }"
            ],
            "inspectSparseLimits": ["[ <2 empty items>, 1, ... 3 more items ]", "[ <1000 empty items> ]"],
            "inspectNumericSeparators": [
                "[ -1_234_567.123_45, 1_234_567n, 0 ]",
                "1_234 4_567 65_535 12_345.678_9"
            ],
            "inspectControlEscapes": "[ '\\x1B[31m', '\\x0B\\x7F\\x85' ]"
        }),
    )
    .await;
}
