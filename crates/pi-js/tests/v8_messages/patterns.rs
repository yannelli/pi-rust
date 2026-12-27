use super::{assert_same_keys, errors_of, json};

#[tokio::test]
async fn repeated_pattern_names_survive_bytecode_packing() {
    let result = errors_of(
        r##"
const obj = { first: [], second: null, third: [] };
await t("array", () => { const { first: [], third: [], second: [] } = obj; });
await t("computed", () => { const { [1]: {}, [2]: {} } = obj; });
await t("mixed", () => { const { first: [], second: {}, third: [] } = obj; });
await t("middle", () => { const { first: [], [2]: {}, third: [] } = obj; });
await t("unnamed", () => { let x; for ({first:{},second:{}} of [obj]) {} });
"##,
    )
    .await;
    assert_same_keys(
        &result,
        &json!({
            "array": "TypeError: Cannot destructure property 'Symbol(Symbol.iterator)' of 'obj' as it is null.",
            "computed": "TypeError: Cannot destructure 'obj' as it is undefined.",
            "mixed": "TypeError: Cannot destructure property 'second' of 'obj' as it is null.",
            "middle": "TypeError: Cannot destructure 'obj' as it is undefined.",
            "unnamed": "TypeError: Cannot read properties of null"
        }),
    );
}

#[tokio::test]
async fn names_nested_patterns_and_default_parameters() {
    let result = errors_of(
        r##"const obj = { first: {}, second: null }, key = "second";
await t("empty", () => { const { first: {}, second: {} } = obj; });
await t("computed", () => { const { second: { [key]: x } } = obj; });
await t("computedParent", () => { const { [key]: {} } = obj; });
await t("rest", () => { const { second: { ...x } } = obj; });
await t("deep", () => { const { first: { x: {} } } = obj; });
await t("deepArray", () => { const { first: { x: [] } } = obj; });
await t("arrayNull", () => { const { a: [x] } = { a: null }; });
await t("arrayNumber", () => { const { a: [x] } = { a: 5 }; });
await t("arrayComputed", () => { const { [key]: [x] } = obj; });
await t("arrayParam", () => { (({ a: [x] }) => x)({ a: null }); });
await t("arrayMember", () => { const { a: [x] } = obj.first; });
await t("arrayAssign", () => { let x; ({ second: [x] } = obj); });
await t("objectInArray", () => { const [{}] = [null]; });
await t("defaultNull", () => { function f({ a } = null) {} f(); });
await t("defaultUndef", () => { function f({ a } = undefined) {} f(); });
await t("defaultArg", () => { (({ a } = {}) => a)(null); });
await t("defaultNested", () => { const { a: { b } = null } = {}; });
await t("defaultArrayChild", () => { const [ { a } = null ] = []; });
await t("defaultNestedArray", () => { const { a: [x] = [] } = { a: null }; });
await t("otherScope", () => { const { first: {}, second: {} } = (() => { const { x: {} } = { x: {} }; return obj; })(); });
"##,
    )
    .await;
    // Node 22.22.2.
    assert_same_keys(
        &result,
        &json!({
            "empty": "TypeError: Cannot destructure property 'second' of 'obj' as it is null.",
            "computed": "TypeError: Cannot destructure property 'second' of 'obj' as it is null.",
            "computedParent": "TypeError: Cannot destructure 'obj' as it is null.",
            "rest": "TypeError: Cannot read properties of null",
            "deep": "TypeError: Cannot read properties of undefined",
            "deepArray": "TypeError: undefined is not iterable (cannot read property Symbol(Symbol.iterator))",
            "arrayNull": "TypeError: Cannot destructure property 'Symbol(Symbol.iterator)' of '{(intermediate value)}' as it is null.",
            "arrayNumber": "TypeError: {(intermediate value)} is not iterable (cannot read property Symbol(Symbol.iterator))",
            "arrayComputed": "TypeError: object null is not iterable (cannot read property Symbol(Symbol.iterator))",
            "arrayParam": "TypeError: Cannot destructure property 'Symbol(Symbol.iterator)' of 'object null' as it is null.",
            "arrayMember": "TypeError: Cannot destructure property 'Symbol(Symbol.iterator)' of 'obj.first' as it is undefined.",
            "arrayAssign": "TypeError: Cannot destructure property 'Symbol(Symbol.iterator)' of 'obj' as it is null.",
            "objectInArray": "TypeError: Cannot read properties of null",
            "defaultNull": "TypeError: Cannot destructure property 'a' of '(intermediate value)(intermediate value)(intermediate value)' as it is null.",
            "defaultUndef": "TypeError: Cannot destructure property 'a' of '(intermediate value)(intermediate value)(intermediate value)' as it is undefined.",
            "defaultArg": "TypeError: Cannot destructure property 'a' of '(intermediate value)(intermediate value)(intermediate value)' as it is null.",
            "defaultNested": "TypeError: Cannot destructure property 'b' of 'null' as it is null.",
            "defaultArrayChild": "TypeError: Cannot destructure property 'a' of 'null' as it is null.",
            "defaultNestedArray": "TypeError: object null is not iterable (cannot read property Symbol(Symbol.iterator))",
            "otherScope": "TypeError: Cannot destructure property 'second' of '(intermediate value)(intermediate value)(...)' as it is null."
        }),
    );
}

#[tokio::test]
async fn distinguishes_literal_keys_and_skipped_calls() {
    let result = errors_of(
        r##"const key = "x", obj = { x: null }, get = () => null, api = () => null;
await t("literalLoop", () => { for (const { ["x"]: [] } of [obj]) {} });
await t("literalCatch", () => { try { throw obj; } catch ({ ["x"]: [] }) {} });
await t("literalObject", () => { const { [ ("x") ]: {} } = obj; });
await t("escapedLiteral", () => { const { ["\u0078"]: {} } = obj; });
await t("literalTemplate", () => { const { [`x`]: {} } = obj; });
await t("dynamicLoop", () => { for (const { [key]: [] } of [obj]) {} });
await t("dynamicComma", () => { const { [(get(), "x")]: [] } = obj; });
await t("computedNumber", () => { const { [1 + 2]: [] } = obj; });
await t("indexKey", () => { const { ["1"]: {} } = obj; });
await t("shortCircuit", () => { (([x] = true || get()) => x)(); });
await t("chained", () => { const [[x] = true || get() || api()] = []; });
await t("propertyAfterChain", () => { const [[x] = (true || get()).missing || api()] = []; });
await t("propertyAfterNullish", () => { const [[x] = (0 ?? get()).missing ?? api()] = []; });
await t("middleLiteral", () => { (([x] = get() || true || api()) => x)(); });
await t("nullishChain", () => { const [[x] = 0 ?? get() ?? api()] = []; });
await t("skipCall", () => { const [[x] = false && get()] = []; });
await t("skipNullish", () => { const [[x] = 0 ?? get()] = []; });
"##,
    )
    .await;
    // Node 22.22.2.
    assert_same_keys(
        &result,
        &json!({
            "literalLoop": "TypeError: Cannot destructure property 'Symbol(Symbol.iterator)' of '.for' as it is null.",
            "literalCatch": "TypeError: Cannot destructure property 'Symbol(Symbol.iterator)' of '.catch' as it is null.",
            "literalObject": "TypeError: Cannot destructure property 'x' of 'obj' as it is null.",
            "escapedLiteral": "TypeError: Cannot destructure property 'x' of 'obj' as it is null.",
            "literalTemplate": "TypeError: Cannot destructure property 'x' of 'obj' as it is null.",
            "dynamicLoop": "TypeError: object null is not iterable (cannot read property Symbol(Symbol.iterator))",
            "dynamicComma": "TypeError: object null is not iterable (cannot read property Symbol(Symbol.iterator))",
            "computedNumber": "TypeError: Cannot destructure property 'Symbol(Symbol.iterator)' of 'obj' as it is undefined.",
            "indexKey": "TypeError: Cannot destructure 'obj' as it is undefined.",
            "shortCircuit": "TypeError: boolean true is not iterable (cannot read property Symbol(Symbol.iterator))",
            "chained": "TypeError: boolean true is not iterable (cannot read property Symbol(Symbol.iterator))",
            "propertyAfterChain": "TypeError: api is not iterable (cannot read property Symbol(Symbol.iterator))",
            "propertyAfterNullish": "TypeError: ((0 ?? get).missing ?? api) is not a function or its return value is not iterable",
            "middleLiteral": "TypeError: get is not iterable (cannot read property Symbol(Symbol.iterator))",
            "nullishChain": "TypeError: number 0 is not iterable (cannot read property Symbol(Symbol.iterator))",
            "skipCall": "TypeError: boolean false is not iterable (cannot read property Symbol(Symbol.iterator))",
            "skipNullish": "TypeError: number 0 is not iterable (cannot read property Symbol(Symbol.iterator))"
        }),
    );
}

#[tokio::test]
async fn isolates_default_expressions_and_names_loop_and_catch_bindings() {
    let result = errors_of(
        r##"const obj = { value: null }, get = () => null, api = { get };
await t("shorthand", () => { const { a = (({ x }) => x)(null) } = {}; });
await t("computedKey", () => { const { [(({ x }) => x)(null)]: a } = {}; });
await t("arrayInitializer", () => { const [a = (({ x: [] }) => 1)({ x: null })] = []; });
await t("forBinding", () => { for (const { value: {} } of [obj]) {} });
await t("forEmpty", () => { for ({} of [null]) {} });
await t("forRest", () => { let a; for ({ ...a } of [undefined]) {} });
await t("folded", () => { const [[x] = 3 + 2] = []; });
await t("foldedAfterCall", () => { const [[x] = get() || 3 + 2] = []; });
await t("forAssign", () => { for ({ value: {} } of [obj]) {} });
await t("forArray", () => { for ({ value: [] } of [obj]) {} });
await t("forArrayBinding", () => { for (const { value: [] } of [obj]) {} });
await t("catchBinding", () => { try { throw obj; } catch ({ value: {} }) {} });
await t("catchArray", () => { try { throw obj; } catch ({ value: [] }) {} });
await t("defaultCall", () => { (([x] = get()) => x)(); });
await t("defaultArrow", () => { (([x] = (() => null)()) => x)(null); });
await t("defaultMethod", () => { (([x] = api.get()) => x)(5); });
await t("defaultProperty", () => { (([x] = get().value) => x)(null); });
await t("defaultNew", () => { (([x] = new Object()) => x)(); });
await t("nestedCall", () => { const { a: [x] = get() } = {}; });
await t("nestedValue", () => { const [[x] = obj] = []; });
await t("nestedLogical", () => { const [[x] = get() || null] = []; });
await t("nestedComma", () => { const [[x] = (get(), null)] = []; });
"##,
    )
    .await;
    // Node 22.22.2.
    assert_same_keys(
        &result,
        &json!({
            "shorthand": "TypeError: Cannot destructure property 'x' of 'object null' as it is null.",
            "computedKey": "TypeError: Cannot destructure property 'x' of 'object null' as it is null.",
            "arrayInitializer": "TypeError: Cannot destructure property 'Symbol(Symbol.iterator)' of 'object null' as it is null.",
            "forBinding": "TypeError: Cannot destructure property 'value' of '.for' as it is null.",
            "forEmpty": "TypeError: Cannot read properties of null",
            "forRest": "TypeError: Cannot read properties of undefined",
            "folded": "TypeError: number 5 is not iterable (cannot read property Symbol(Symbol.iterator))",
            "foldedAfterCall": "TypeError: get is not iterable (cannot read property Symbol(Symbol.iterator))",
            "forAssign": "TypeError: Cannot read properties of null",
            "forArray": "TypeError: object null is not iterable (cannot read property Symbol(Symbol.iterator))",
            "forArrayBinding": "TypeError: Cannot destructure property 'Symbol(Symbol.iterator)' of '.for' as it is null.",
            "catchBinding": "TypeError: Cannot destructure property 'value' of '.catch' as it is null.",
            "catchArray": "TypeError: Cannot destructure property 'Symbol(Symbol.iterator)' of '.catch' as it is null.",
            "defaultCall": "TypeError: get is not iterable (cannot read property Symbol(Symbol.iterator))",
            "defaultArrow": "TypeError: (intermediate value) is not iterable (cannot read property Symbol(Symbol.iterator))",
            "defaultMethod": "TypeError: api.get is not iterable (cannot read property Symbol(Symbol.iterator))",
            "defaultProperty": "TypeError: object null is not iterable (cannot read property Symbol(Symbol.iterator))",
            "defaultNew": "TypeError: Object is not iterable (cannot read property Symbol(Symbol.iterator))",
            "nestedCall": "TypeError: get is not a function or its return value is not iterable",
            "nestedValue": "TypeError: obj is not iterable",
            "nestedLogical": "TypeError: get is not iterable (cannot read property Symbol(Symbol.iterator))",
            "nestedComma": "TypeError: (get , null) is not iterable"
        }),
    );
}
