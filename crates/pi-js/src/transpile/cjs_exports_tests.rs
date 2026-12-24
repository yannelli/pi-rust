//! Cases from the `cjs-module-lexer` README, which documents what Node detects.

use std::path::Path;

use super::CjsExports;
use crate::transpile::{ModuleFormat, TranspileOptions, transpile};

fn scan(source: &str) -> CjsExports {
    let transpiled = transpile(Path::new("/x/a.cjs"), source, &TranspileOptions::default()).unwrap();
    assert_eq!(transpiled.format, ModuleFormat::CommonJs);
    transpiled.cjs_exports
}

fn names(source: &str) -> Vec<String> {
    let mut names = scan(source).exports;
    names.sort();
    names
}

#[test]
fn finds_member_assignments_anywhere() {
    let source = "(function (exports) { exports.a = 'a'; exports['b'] = 'b'; if (false) module.exports.c = 1; })(exports);\n\
                  exports.let = 1; exports.enum = 1; exports.d += 1; exports[name] = 2; if (exports.e === 0 || typeof exports.f == 'x') {}";
    assert_eq!(names(source), ["a", "b", "c", "e", "enum", "f", "let"]);
}

#[test]
fn reads_define_property_forms_and_skips_other_getters() {
    let source = r#"
Object.defineProperty(exports, 'a', { enumerable: true, get: function () { return q.p; } });
Object.defineProperty(exports, 'b', { enumerable: true, get: function () { return q['p']; } });
Object.defineProperty(exports, 'c', { enumerable: true, get () { return b; } });
Object.defineProperty(exports, 'd', { value: 'd' });
Object.defineProperty(module.exports, '__esModule', { value: true });
Object.defineProperty(exports, 'e', { get () { return 'nope'; } });
Object.defineProperty(exports, 'f', { enumerable: false, get () { return p; } });
Object.defineProperty(exports, 'g', { configurable: true, get () { return p; } });
Object.defineProperty(exports, 'h', { get: () => p });
Object.defineProperty(exports, 'i', { enumerable: true, get: function () { return dynamic(); } });
exports.e = 1;
"#;
    assert_eq!(names(source), ["__esModule", "a", "b", "c", "d"]);
}

#[test]
fn reads_object_literals_up_to_the_first_unread_property() {
    assert_eq!(names("module.exports = { a, 'b': b, c: c, ...d };"), ["a", "b", "c"]);
    let source = "module.exports = { a, ...d, b: require('c'), c: \"not detected since require('c') above bails\" };";
    assert_eq!(names(source), ["a", "b"]);
    assert_eq!(names("module.exports = { a: 1, b };"), Vec::<String>::new());
    // esbuild's annotation for Node.
    assert_eq!(names("0 && (module.exports = { x, y });"), ["x", "y"]);
}

#[test]
fn keeps_the_last_module_exports_reexport() {
    let source = "module.exports = require('a');\n(module => module.exports = require('b'))(NOT_MODULE);\nif (false) module.exports = require('c');";
    assert_eq!(scan(source).reexports, ["c"]);
    let source = "module.exports = require('ignored');\nmodule.exports = { ...require('a'), ...require('b') };";
    assert_eq!(scan(source).reexports, ["a", "b"]);
    assert_eq!(scan("module.exports = require('./common')(exports);").reexports, ["./common"]);
    assert_eq!(scan("module.exports = require('util').deprecate;").reexports, ["util"]);
}

#[test]
fn reads_transpiler_star_reexports_at_the_top_level() {
    let source = r#"
"use strict";
exports.__esModule = true;
var _external = require("external");
Object.keys(_external).forEach(function (key) {
  if (key === "default" || key === "__esModule") return;
  exports[key] = _external[key];
});
var _wild = _interopRequireWildcard(require("wild"));
Object.keys(_wild).forEach(function (key) {
  if (key === "default" || key === "__esModule") return;
  Object.defineProperty(exports, key, { enumerable: true, get: function () { return _wild[key]; } });
});
__exportStar(require("./star"), exports);
tslib_1.__exportStar(require("./tslib"), exports);
__export(require("./old"));
0 && __export(require("./annotated"));
function nested() { __exportStar(require("./nested"), exports); }
"#;
    assert_eq!(scan(source).reexports, ["external", "wild", "./star", "./tslib", "./old", "./annotated"]);
    assert_eq!(names(source), ["__esModule"]);
}

#[test]
fn scans_commonjs_only() {
    let transpiled =
        transpile(Path::new("/x/a.mjs"), "export const a = 1; exports.b = 2;", &TranspileOptions::default()).unwrap();
    assert_eq!(transpiled.cjs_exports, CjsExports::default());
    let transpiled =
        transpile(Path::new("/x/a.cts"), "const a: number = 1;\nexport = { a };", &TranspileOptions::default())
            .unwrap();
    assert_eq!(transpiled.cjs_exports.exports, ["a"]);
}
