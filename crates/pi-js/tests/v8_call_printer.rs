//! Call errors print the callee as V8's CallPrinter does, so messages match Node's for any expression.
//! The expected messages are Node 22's.

use crate::common::assert_same_keys;
use crate::modules_cjs::import_result;
use serde_json::Value;

/// Each case runs in an indirect eval; a message over 160 characters is compared by length and ends.
#[tokio::test]
async fn call_errors_print_callees_like_v8() {
    let result = import_result(&[("main.mjs", CASES)]).await;
    let expected: Value = serde_json::from_str(NODE_22).expect("expected messages are JSON");
    assert_same_keys(&result, &expected);
}

const CASES: &str = r##"Object.assign(globalThis, { a: 1, b: 2, c: 3, d: 4, e: 5, o: {}, s: 's', arr: [], tag: () => 1, n: null, F: function () {}, f: () => () => null });
const P = 'p'.repeat(200), K = 'k'.repeat(300);
const cases = {
  notEqual: "(a != b)()", nary: "((a + b) + c)()", rightAssoc: "(a ** b ** c)()",
  comparison: "(a < b < c)()", fold: "(1 + 2 + a)()", noFold: "(a + 1 + 2)()",
  stringSum: "(\"a\" + 1)()", typeofTypeof: "(typeof typeof a)()", negString: "(-\"1\")()",
  notString: "(!\"a\")()", prefix: "(++a)()", comma: "(a, b)()", logicalAssign: "(o.u ??= 0)()",
  conditional: "(a ? b : c ? d : e)()", optionalParen: "(o?.x)()",
  calledFunction: "(function(){ a; b; })()()", calledArrow: "(() => { a; b; })()()",
  commaFunctions: "(function(){ a; b; }, function(){ a; b; }).x()",
  classMembers: "(class { m(){} n(){} }).x()",
  objectLiteral: "({a, b, ...o, m(){}, get g(){return 1}, [s]: 1}).zz()",
  arraySpread: "[...arr]()", arrayHole: "[,1]()", templateSubstitutions: "`a${a}b${b}c`()",
  template: "`x`()", tagged: "tag`x`()", regexp: "(/a\\/b/gimsuy)()",
  templateKey: "o[`k`]()", templateKeySubstitution: "o[`k${a}`]()", escapedKey: "o[\"a\\x41\"]()",
  nulKey: "o[\"\\x00\"]()", longKey: "o['" + K + "']()", longCallee: "o." + P + "()",
  longOperand: "(a + o." + P + ")()",
  patternName: "const [q] = n", patternCall: "const [q] = f()", patternNew: "const [q] = new F()",
  patternMember: "const [q] = o.y", patternOptional: "const [q] = o?.y", patternOptionalCall: "const [q] = f?.()",
  patternLogical: "const [q] = a && n", patternParens: "const [q] = (n)", patternLeadingCall: "const [q] = f()()",
  patternConditional: "const [q] = a ? n : n", patternUnary: "const [q] = -a", patternBigInt: "const [q] = 1n",
  patternTagged: "const [q] = tag`x`", patternAssignment: "let q; [q] = n", patternUnaryCall: "const [q] = -f()",
  patternUnaryNew: "const [q] = !new F()", nestedNew: "new new F()()",
  nestedNewResult: "function G() { return function () { this.k = 1; }; } if (new new G()().k !== 1) throw new Error('inner new took the arguments');",
  arrowAfterOperator: "a + (b) => c", arrowLiteral: "x = (1) => 2", arrowCall: "(a)(b) => c",
  arrowFunction: "(function(){})\n=> 1", arrowNested: "((a, b)) => c",
};
const out = {};
for (const [name, src] of Object.entries(cases)) {
  try { (0, eval)(src); out[name] = 'no error'; }
  catch (err) {
    const m = `${err.constructor.name}: ${err.message}`;
    out[name] = m.length > 160 ? `${m.length} ${m.slice(0, 20)}...${m.slice(-30)}` : m;
  }
}
export const result = out;
"##;

const NODE_22: &str = r##"{
  "notEqual": "TypeError: (!(a == b)) is not a function",
  "nary": "TypeError: (a + b + c) is not a function",
  "rightAssoc": "TypeError: (a ** (b ** c)) is not a function",
  "comparison": "TypeError: ((a < b) < c) is not a function",
  "fold": "TypeError: (3 + a) is not a function",
  "noFold": "TypeError: (a + 1 + 2) is not a function",
  "stringSum": "TypeError: (\"a\" + 1) is not a function",
  "typeofTypeof": "TypeError: (typeof (typeof a)) is not a function",
  "negString": "TypeError: (-\"1\") is not a function",
  "notString": "TypeError: false is not a function",
  "prefix": "TypeError: (++a) is not a function",
  "comma": "TypeError: (a , b) is not a function",
  "logicalAssign": "TypeError: o.u is not a function",
  "conditional": "TypeError: (intermediate value)(intermediate value)(intermediate value)(intermediate value)(intermediate value) is not a function",
  "optionalParen": "TypeError: (intermediate value) is not a function",
  "calledFunction": "TypeError: (intermediate value)(intermediate value)(...) is not a function",
  "calledArrow": "TypeError: (intermediate value)(intermediate value)(...) is not a function",
  "commaFunctions": "TypeError: ((intermediate value)(intermediate value) , (intermediate value)(intermediate value)).x is not a function",
  "classMembers": "TypeError: (intermediate value)(intermediate value).x is not a function",
  "objectLiteral": "TypeError: {(intermediate value)(intermediate value)(intermediate value)(intermediate value)(intermediate value)(intermediate value)}.zz is not a function",
  "arraySpread": "TypeError: [(...arr)] is not a function",
  "arrayHole": "TypeError: [(intermediate value),1] is not a function",
  "templateSubstitutions": "TypeError: ab is not a function",
  "template": "TypeError: \"x\" is not a function",
  "tagged": "TypeError: tag(...) is not a function",
  "regexp": "TypeError: /a\\/b/gimsuy is not a function",
  "templateKey": "TypeError: o.k is not a function",
  "templateKeySubstitution": "TypeError: o[a] is not a function",
  "escapedKey": "TypeError: o.aA is not a function",
  "nulKey": "TypeError: o.\u0000 is not a function",
  "longKey": "331 TypeError: o.kkkkkkk...kkkkkkkkkkkk is not a function",
  "longCallee": "231 TypeError: o.ppppppp...pppppppppppp is not a function",
  "longOperand": "237 TypeError: (a + o.pp...ppppppppppp) is not a function",
  "patternName": "TypeError: n is not iterable",
  "patternCall": "TypeError: f is not a function or its return value is not iterable",
  "patternNew": "TypeError: F is not a function or its return value is not iterable",
  "patternMember": "TypeError: undefined is not iterable (cannot read property Symbol(Symbol.iterator))",
  "patternOptional": "TypeError: undefined is not iterable (cannot read property Symbol(Symbol.iterator))",
  "patternOptionalCall": "TypeError: function is not iterable (cannot read property Symbol(Symbol.iterator))",
  "patternLogical": "TypeError: object null is not iterable (cannot read property Symbol(Symbol.iterator))",
  "patternParens": "TypeError: object null is not iterable (cannot read property Symbol(Symbol.iterator))",
  "patternLeadingCall": "TypeError: f is not iterable (cannot read property Symbol(Symbol.iterator))",
  "patternConditional": "TypeError: (intermediate value)(intermediate value)(intermediate value) is not iterable",
  "patternUnary": "TypeError: (-a) is not iterable",
  "patternBigInt": "TypeError: (intermediate value) is not iterable",
  "patternTagged": "TypeError: number 1 is not iterable (cannot read property Symbol(Symbol.iterator))",
  "patternAssignment": "TypeError: object null is not iterable (cannot read property Symbol(Symbol.iterator))",
  "patternUnaryCall": "TypeError: (-f) is not iterable",
  "patternUnaryNew": "TypeError: (!F) is not iterable",
  "nestedNew": "TypeError: (intermediate value) is not a constructor",
  "nestedNewResult": "no error",
  "arrowAfterOperator": "SyntaxError: Malformed arrow function parameter list",
  "arrowLiteral": "SyntaxError: Invalid destructuring assignment target",
  "arrowCall": "SyntaxError: Malformed arrow function parameter list",
  "arrowFunction": "SyntaxError: Invalid destructuring assignment target",
  "arrowNested": "SyntaxError: Invalid destructuring assignment target"
}
"##;

/// Each call of a chain names the whole chain before it, so printing every callee in full made
/// the names grow with the square of the chain: 42,000 calls wrapped the 32-bit name offsets
/// and overflowed the heap, and 8,000 method calls took 14 s to parse.
#[tokio::test]
async fn long_call_chains_compile_with_bounded_names() {
    let calls = "()".repeat(42_000);
    let links = ".add({a:1,b:[1,2,3],c:'some string here',d:{e:2}})".repeat(8_000);
    let main = format!(
        "var a = function () {{ return a; }};\nconst calls = typeof a{calls};\n\
         const b = {{ add() {{ return b; }} }};\nconst start = Date.now();\n\
         const chain = new Function(\"b\", \"return b{links}\");\n\
         const fast = Date.now() - start < 5000;\n\
         export const result = {{ calls, fast, chained: chain(b) === b }};\n"
    );
    let result = import_result(&[("main.mjs", &main)]).await;
    assert_eq!(result, serde_json::json!({ "calls": "function", "fast": true, "chained": true }));
}
