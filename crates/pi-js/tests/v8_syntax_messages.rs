//! Parser and RegExp SyntaxErrors QuickJS words like V8. The expected messages are Node 22's.

use crate::common::assert_same_keys;
use crate::modules_cjs::import_result;
use serde_json::Value;

async fn result_of(main: &str) -> Value {
    import_result(&[("main.mjs", main)]).await
}

/// Each case compiles source with `new Function` or eval; sloppy code runs inside `new Function`.
#[tokio::test]
async fn parser_errors_use_v8_wording() {
    let result = result_of(
        r#####"const parse = {
  unexpectedIdent: "a b", unexpectedNumber: "a 1", unexpectedString: "a 'x'", unexpectedEnd: "if (", unexpectedToken: "a = )",
  unexpectedTemplate: "var `x`", strictReserved: "'use strict'; var let = 1", reservedWord: "var enum", escapedKeyword: "v\\u0061r x",
  invalidToken: "a @ b", unterminatedString: "'abc", templateEof: "`${", missingCatch: "try {}", illegalBreak: "break", undefinedLabel: "continue x", newlineThrow: "throw\n1", redeclared: "let a; let a", constInit: "const a",
  destructInit: "let {a}", lhsAssign: "1 = 2", lhsPrefix: "++1", lhsPostfix: "1++", lhsFor: "for (1 in a);",
  restLast: "let [...a, b] = []", restParam: "function f(...a, b) {}", restDefault: "function f(...a = 1) {}",
  duplicateCtor: "class A { constructor() {} constructor() {} }", superOutside: "super.x",
  awaitHint: "await f()", yieldParam: "function* g(a = yield) {}", strictWith: "'use strict'; with (a) {}",
  strictDelete: "'use strict'; delete a", strictOctal: "'use strict'; 010", leadingZero: "'use strict'; 08",
  numericSeparator: "1__0", shorthandInit: "({ a = 1 })", malformedArrow: "a + b => 1", optionalNew: "new a?.b()",
  deletePrivate: "class A { #a; m() { delete this?.#a } }", classEval: "class eval {}", lexicalFunction: "let A; function A() {}",
  escapedAsync: "\\u0061sync function f() {}", missingParen: "f(a b)", getterParams: "({ get a(x) {} })",
  setterParams: "({ set a() {} })", importOutside: "import x from 'y'", destructTarget: "[a + b] = []",
  restIdentifier: "let {...{a}} = {}", asyncAwaitParam: "async (a = await 1) => 1",
};
const runtime = {
  callAssign: () => { const f = () => 0; return new Function("f", "f() = 1")(f); },
  callPrefix: () => { const f = () => 0; return new Function("f", "++f()")(f); },
  evalRedeclare: () => new Function('let D; eval("function D() {}")')(),
  endOfInput: () => (0, eval)("if ("),
  illegalReturn: () => (0, eval)("return"),
  newTarget: () => (0, eval)("new.target"),
};
const regexps = {};
const out = {};
const run = (name, f) => { try { f(); out[name] = "no error"; } catch (e) { out[name] = `${e.constructor.name}: ${e.message}`; } };
for (const [name, src] of Object.entries(parse)) run(name, () => new Function(src));
for (const [name, f] of Object.entries({ ...runtime, ...regexps })) run(name, f);
export const result = out;
"#####,
    )
    .await;
    let expected: Value = serde_json::from_str(
        r#####"{
    "unexpectedIdent": "SyntaxError: Unexpected identifier 'b'",
    "unexpectedNumber": "SyntaxError: Unexpected number",
    "unexpectedString": "SyntaxError: Unexpected string",
    "unexpectedEnd": "SyntaxError: Unexpected token '}'",
    "unexpectedToken": "SyntaxError: Unexpected token ')'",
    "unexpectedTemplate": "SyntaxError: Unexpected template string",
    "strictReserved": "SyntaxError: Unexpected strict mode reserved word",
    "reservedWord": "SyntaxError: Unexpected reserved word",
    "escapedKeyword": "SyntaxError: Keyword must not contain escaped characters",
    "invalidToken": "SyntaxError: Invalid or unexpected token",
    "unterminatedString": "SyntaxError: Invalid or unexpected token",
    "templateEof": "SyntaxError: Unexpected token '}'",
    "missingCatch": "SyntaxError: Missing catch or finally after try",
    "illegalBreak": "SyntaxError: Illegal break statement",
    "undefinedLabel": "SyntaxError: Undefined label 'x'",
    "newlineThrow": "SyntaxError: Illegal newline after throw",
    "redeclared": "SyntaxError: Identifier 'a' has already been declared",
    "constInit": "SyntaxError: Missing initializer in const declaration",
    "destructInit": "SyntaxError: Missing initializer in destructuring declaration",
    "lhsAssign": "SyntaxError: Invalid left-hand side in assignment",
    "lhsPrefix": "SyntaxError: Invalid left-hand side expression in prefix operation",
    "lhsPostfix": "SyntaxError: Invalid left-hand side expression in postfix operation",
    "lhsFor": "SyntaxError: Invalid left-hand side in for-loop",
    "restLast": "SyntaxError: Rest element must be last element",
    "restParam": "SyntaxError: Rest parameter must be last formal parameter",
    "restDefault": "SyntaxError: Rest parameter may not have a default initializer",
    "duplicateCtor": "SyntaxError: A class may only have one constructor",
    "superOutside": "SyntaxError: 'super' keyword unexpected here",
    "awaitHint": "SyntaxError: await is only valid in async functions and the top level bodies of modules",
    "yieldParam": "SyntaxError: Yield expression not allowed in formal parameter",
    "strictWith": "SyntaxError: Strict mode code may not include a with statement",
    "strictDelete": "SyntaxError: Delete of an unqualified identifier in strict mode.",
    "strictOctal": "SyntaxError: Octal literals are not allowed in strict mode.",
    "leadingZero": "SyntaxError: Decimals with leading zeros are not allowed in strict mode.",
    "numericSeparator": "SyntaxError: Only one underscore is allowed as numeric separator",
    "shorthandInit": "SyntaxError: Invalid shorthand property initializer",
    "malformedArrow": "SyntaxError: Malformed arrow function parameter list",
    "optionalNew": "SyntaxError: Invalid optional chain from new expression",
    "deletePrivate": "SyntaxError: Private fields can not be deleted",
    "classEval": "SyntaxError: Unexpected eval or arguments in strict mode",
    "lexicalFunction": "SyntaxError: Identifier 'A' has already been declared",
    "escapedAsync": "SyntaxError: Keyword must not contain escaped characters",
    "missingParen": "SyntaxError: missing ) after argument list",
    "getterParams": "SyntaxError: Getter must not have any formal parameters.",
    "setterParams": "SyntaxError: Setter must have exactly one formal parameter.",
    "importOutside": "SyntaxError: Cannot use import statement outside a module",
    "destructTarget": "SyntaxError: Invalid destructuring assignment target",
    "restIdentifier": "SyntaxError: `...` must be followed by an identifier in declaration contexts",
    "asyncAwaitParam": "SyntaxError: missing ) after argument list",
    "callAssign": "ReferenceError: Invalid left-hand side in assignment",
    "callPrefix": "ReferenceError: Invalid left-hand side expression in prefix operation",
    "evalRedeclare": "SyntaxError: Identifier 'D' has already been declared",
    "endOfInput": "SyntaxError: Unexpected end of input",
    "illegalReturn": "SyntaxError: Illegal return statement",
    "newTarget": "SyntaxError: new.target expression is not allowed here"
}"#####,
    )
    .unwrap();
    assert_same_keys(&result, &expected);
}

/// Literals print their flags as written; the constructor prints them in canonical order.
#[tokio::test]
async fn regexp_errors_use_v8_wording() {
    let result = result_of(
        r#####"const parse = {};
const runtime = {};
const regexps = {
  literalGroup: () => new Function("/(/"), literalFlagsOrder: () => new Function("/(/yi"), literalFlags: () => new Function("/a/gg"),
  ctorGroup: () => new RegExp("(", "yi"), ctorFlags: () => new RegExp("a", "gg"), nothingToRepeat: () => new RegExp("a**"),
  rangeOrder: () => new RegExp("[z-a]"), property: () => new RegExp("\\p{Foo}", "u"), propertyInClass: () => new RegExp("[\\p{Foo}]", "u"),
  unicodeEscape: () => new RegExp("\\u{110000}", "u"), lookbehindQuantifier: () => new RegExp("(?<=a)*"),
  loneBracket: () => new RegExp("]", "u"), unmatchedParen: () => new RegExp("a)"), duplicateName: () => new RegExp("(?<a>x)(?<a>y)"),
  namedReference: () => new RegExp("\\k<a>", "u"), quantifierOrder: () => new RegExp("a{2,1}"), setOperation: () => new RegExp("[&&a]", "v"),
  negatedStrings: () => new RegExp("[^\\q{ab}]", "v"), escapeAtEnd: () => new RegExp("\\"),
};
const out = {};
const run = (name, f) => { try { f(); out[name] = "no error"; } catch (e) { out[name] = `${e.constructor.name}: ${e.message}`; } };
for (const [name, src] of Object.entries(parse)) run(name, () => new Function(src));
for (const [name, f] of Object.entries({ ...runtime, ...regexps })) run(name, f);
export const result = out;
"#####,
    )
    .await;
    let expected: Value = serde_json::from_str(
        r#####"{
    "literalGroup": "SyntaxError: Invalid regular expression: /(/: Unterminated group",
    "literalFlagsOrder": "SyntaxError: Invalid regular expression: /(/yi: Unterminated group",
    "literalFlags": "SyntaxError: Invalid regular expression flags",
    "ctorGroup": "SyntaxError: Invalid regular expression: /(/iy: Unterminated group",
    "ctorFlags": "SyntaxError: Invalid flags supplied to RegExp constructor 'gg'",
    "nothingToRepeat": "SyntaxError: Invalid regular expression: /a**/: Nothing to repeat",
    "rangeOrder": "SyntaxError: Invalid regular expression: /[z-a]/: Range out of order in character class",
    "property": "SyntaxError: Invalid regular expression: /\\p{Foo}/u: Invalid property name",
    "propertyInClass": "SyntaxError: Invalid regular expression: /[\\p{Foo}]/u: Invalid property name in character class",
    "unicodeEscape": "SyntaxError: Invalid regular expression: /\\u{110000}/u: Invalid Unicode escape",
    "lookbehindQuantifier": "SyntaxError: Invalid regular expression: /(?<=a)*/: Invalid quantifier",
    "loneBracket": "SyntaxError: Invalid regular expression: /]/u: Lone quantifier brackets",
    "unmatchedParen": "SyntaxError: Invalid regular expression: /a)/: Unmatched ')'",
    "duplicateName": "SyntaxError: Invalid regular expression: /(?<a>x)(?<a>y)/: Duplicate capture group name",
    "namedReference": "SyntaxError: Invalid regular expression: /\\k<a>/u: Invalid named capture referenced",
    "quantifierOrder": "SyntaxError: Invalid regular expression: /a{2,1}/: numbers out of order in {} quantifier",
    "setOperation": "SyntaxError: Invalid regular expression: /[&&a]/v: Invalid set operation in character class",
    "negatedStrings": "SyntaxError: Invalid regular expression: /[^\\q{ab}]/v: Negated character class may contain strings",
    "escapeAtEnd": "SyntaxError: Invalid regular expression: /\\/: \\ at end of pattern"
}"#####,
    )
    .unwrap();
    assert_same_keys(&result, &expected);
}

/// Scripts with 32 or more globals look names up through a hash; redeclaration rules must not change.
#[tokio::test]
async fn many_global_declarations_keep_redeclaration_rules() {
    let result = result_of(
        r#####"const pad = (p) => Array.from({ length: 40 }, (_, i) => `var ${p}${i} = ${i};`).join("\n");
const cases = {
  dupFn: (p) => `${pad(p)}\nfunction ${p}f() { return 1 }\nfunction ${p}f() { return 2 }\n${p}f()`,
  dupVar: (p) => `${pad(p)}\nvar ${p}a = 1; var ${p}a = 2; for (var ${p}i = 0; ${p}i < 3; ${p}i++); ${p}a + ${p}i`,
  letThenVar: (p) => `${pad(p)}\nlet ${p}q = 1;\nvar ${p}q = 2;`,
  varThenLet: (p) => `${pad(p)}\nvar ${p}r = 1;\nlet ${p}r = 2;`,
  letThenFn: (p) => `${pad(p)}\nlet ${p}s = 1;\nfunction ${p}s() {}`,
  fnThenLet: (p) => `${pad(p)}\nfunction ${p}t() {}\nlet ${p}t = 1;`,
  blockVar: (p) => `${pad(p)}\nlet ${p}u = 1; { var ${p}u = 2; }`,
  shadowOk: (p) => `${pad(p)}\nvar ${p}z = 1; { let ${p}z = 2; } ${p}z`,
  manyFns: (p) => Array.from({ length: 300 }, (_, i) => `function ${p}g${i}() { return ${i} }`).join("\n") + `\n${p}g0() + ${p}g299()`,
  manyLets: (p) => Array.from({ length: 300 }, (_, i) => `let ${p}h${i} = ${i};`).join("\n") + `\nfunction ${p}h150() {}`,
};
const out = {};
for (const [name, src] of Object.entries(cases)) {
  try { out[name] = String((0, eval)(src(`${name}_`))); } catch (e) { out[name] = `${e.constructor.name}: ${e.message}`; }
}
export const result = out;
"#####,
    )
    .await;
    let expected: Value = serde_json::from_str(
        r#####"{
    "dupFn": "2",
    "dupVar": "5",
    "letThenVar": "SyntaxError: Identifier 'letThenVar_q' has already been declared",
    "varThenLet": "SyntaxError: Identifier 'varThenLet_r' has already been declared",
    "letThenFn": "SyntaxError: Identifier 'letThenFn_s' has already been declared",
    "fnThenLet": "SyntaxError: Identifier 'fnThenLet_t' has already been declared",
    "blockVar": "SyntaxError: Identifier 'blockVar_u' has already been declared",
    "shadowOk": "1",
    "manyFns": "299",
    "manyLets": "SyntaxError: Identifier 'manyLets_h150' has already been declared"
}"#####,
    )
    .unwrap();
    assert_same_keys(&result, &expected);
}

/// `let` before a name `peek_token` reports as `of`, an escape or a non-ASCII byte, and a
/// private optional chain behind a comma, stay valid: V8 and QuickJS before #471 accept them.
#[tokio::test]
async fn strict_let_names_and_deleting_through_a_comma_parse() {
    let result = result_of(
        r#"let of = 1;
const strict = ["let of = 2; return of", "let \\u0078 = 3; return x", "let א = 4; return א"];
const values = strict.map((src) => new Function(`'use strict'; ${src}`)());
class C { #p = 1; static drop(o) { return delete (0, o?.#p); } }
export const result = { of, values, deleted: C.drop(new C()) };
"#,
    )
    .await;
    assert_eq!(result, serde_json::json!({ "of": 1, "values": [2, 3, 4], "deleted": true }));
}

/// A call used as a target runs once, before the right-hand side. A pattern still fails to parse.
#[tokio::test]
async fn strict_call_targets_throw_at_runtime() {
    let result = result_of(
        r#"const result = {};
for (const expr of [
  "f() = rhs()", "f() += rhs()", "++f()", "f()--", "(f()) = rhs()", "o.f() = rhs()", "f(...[]) = rhs()",
  "for (f() of [1]) {}", "for (f() in { x: 1 }) {}", "for (f() of []) {}", "if (false) f() = rhs()",
  "f() ||= 1", "f() ??= 1", "f?.() = 1", "[f()] = [1]", "({x:f()} = {x:1})", "(0, f()) = 1", "new f() = 1"
]) {
  let calls = 0;
  const f = () => ++calls;
  const rhs = () => { throw new Error("evaluated RHS"); };
  let stage = "parse";
  try {
    const run = Function("f", "o", "rhs", "'use strict'; " + expr);
    stage = "run";
    run(f, { f }, rhs);
    result[expr] = ["ok", calls];
  } catch (e) {
    result[expr] = [stage, calls, e.name, e.message];
  }
}
export { result };
"#,
    )
    .await;
    // Node 22.22.2.
    assert_same_keys(
        &result,
        &serde_json::json!({
            "f() = rhs()": ["run", 1, "ReferenceError", "Invalid left-hand side in assignment"],
            "f() += rhs()": ["run", 1, "ReferenceError", "Invalid left-hand side in assignment"],
            "++f()": ["run", 1, "ReferenceError", "Invalid left-hand side expression in prefix operation"],
            "f()--": ["run", 1, "ReferenceError", "Invalid left-hand side expression in postfix operation"],
            "(f()) = rhs()": ["run", 1, "ReferenceError", "Invalid left-hand side in assignment"],
            "o.f() = rhs()": ["run", 1, "ReferenceError", "Invalid left-hand side in assignment"],
            "f(...[]) = rhs()": ["run", 1, "ReferenceError", "Invalid left-hand side in assignment"],
            "for (f() of [1]) {}": ["run", 1, "ReferenceError", "Invalid left-hand side in for-loop"],
            "for (f() in { x: 1 }) {}": ["run", 1, "ReferenceError", "Invalid left-hand side in for-loop"],
            "for (f() of []) {}": ["ok", 0],
            "if (false) f() = rhs()": ["ok", 0],
            "f() ||= 1": ["parse", 0, "SyntaxError", "Invalid left-hand side in assignment"],
            "f() ??= 1": ["parse", 0, "SyntaxError", "Invalid left-hand side in assignment"],
            "f?.() = 1": ["parse", 0, "SyntaxError", "Invalid left-hand side in assignment"],
            "[f()] = [1]": ["parse", 0, "SyntaxError", "Invalid destructuring assignment target"],
            "({x:f()} = {x:1})": ["parse", 0, "SyntaxError", "Invalid destructuring assignment target"],
            "(0, f()) = 1": ["parse", 0, "SyntaxError", "Invalid left-hand side in assignment"],
            "new f() = 1": ["parse", 0, "SyntaxError", "Invalid left-hand side in assignment"]
        }),
    );
}
