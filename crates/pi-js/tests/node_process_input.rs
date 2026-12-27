//! Explicit --input-type results from Node 22.22.2.
use super::Case;

pub(super) const STDIN: &str = r#"
import path from "node:path";
await 0;
console.log(path.basename(import.meta.filename), import.meta.main, typeof require, typeof module, process.argv.slice(1).join(":"));
"#;

pub(super) const CASES: &[Case] = &[
    Case {
        args: &[
            "--input-type=module",
            "-r",
            "./globals.cjs",
            "--import",
            "./globals.mjs",
            "-e",
            "console.log(globalThis.require, typeof module)",
        ],
        stdout: "undefined undefined\nundefined function\n23 function\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "--input-type=module",
            "--import",
            "./register.mjs",
            "-e",
            r#"import 'alias';
export function then() { console.log('called') }
console.log(globalThis.imported, import.meta.resolve('./missing.mjs') === new URL('./missing.mjs', import.meta.url).href);"#,
        ],
        stdout: "1 true\n",
        stderr: "",
        code: 0,
    },
    // Node 22 can replay inherited eval flags. Always run the requested child instead.
    Case {
        args: &[
            "-e",
            "console.log('stale')",
            "--no-warnings",
            "--eval=if(process.env.PI_EVAL_CHILD) console.log('replayed'); else require('child_process').fork('./argv.js', ['marker'], {env:{...process.env,PI_EVAL_CHILD:'1'}})",
        ],
        stdout: "[[\"--no-warnings\"],[\"marker\"]]\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["--input-type=module", "-e", r#"throw Object.assign(new Error("mine"),{code:"ERR_MODULE_NOT_FOUND"})"#],
        stdout: "",
        stderr: "{url}[eval1]:1\nthrow Object.assign(new Error(\"mine\"),{code:\"ERR_MODULE_NOT_FOUND\"})\n                    ^\n\nError: mine\n    at <frames> {\n  code: 'ERR_MODULE_NOT_FOUND'\n}\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &[
            "--no-warnings",
            "--experimental-transform-types",
            "--input-type=module-typescript",
            "-e",
            "const n: number = 1; await 0; throw new Error(\"boom\");",
        ],
        stdout: "",
        stderr: "{url}[eval1]:3\nthrow new Error(\"boom\");\n      ^\n\nError: boom\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &[
            "--no-warnings",
            "--experimental-transform-types",
            "--input-type=commonjs-typescript",
            "-e",
            "const n: number = 1; throw new Error(\"boom\");",
        ],
        stdout: "",
        stderr: "[eval]:2\nthrow new Error(\"boom\");\n^\n\nError: boom\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &[
            "--input-type=module",
            "-e",
            r#"
import { fork } from "node:child_process";
if (process.argv.includes("marker") || process.env.PI_EVAL_CHILD) {
  console.log("replayed");
} else {
  fork("./argv.js", ["marker"], { env: { ...process.env, PI_EVAL_CHILD: "1" } });
}"#,
        ],
        stdout: "[[\"--input-type=module\"],[\"marker\"]]\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "--input-type=commonjs-typescript",
            "-e",
            r#"
import type { X } from './missing.ts';
const n: X = 42;
console.log(module.id, __dirname, __filename, module.exports === exports, process._eval.includes('n: X'));
module.exports = n;
console.log(module.exports, process.features.typescript);"#,
        ],
        stdout: "[eval] . [eval] true true\n42 strip\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["--input-type=module-typescript", "-e", "declare module F { export type x = number }"],
        stdout: "",
        stderr: "[eval]:1\ndeclare module F { export type x = number }\n        ^^^^^^^^\n\nSyntaxError [ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX]: `module` keyword is not supported. Use `namespace` instead.\n    at <frames> {\n  code: 'ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX'\n}\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &[
            "--input-type=module-typescript",
            "-e",
            "declare module 'm' {} declare namespace N {} console.log('ok')",
        ],
        stdout: "ok\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["--input-type=module-typescript", "-e", "function d(c: any) {} @d class C {}"],
        stdout: "",
        stderr: "{url}[eval1]:1\nfunction d(c     ) {} @d class C {}\n                      ^\n\nSyntaxError: Invalid or unexpected token\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &[
            "--no-warnings",
            "--experimental-transform-types",
            "--no-experimental-strip-types",
            "--experimental-strip-types",
            "--input-type=module-typescript",
            "-e",
            "enum X { A }; console.log(X.A, process.features.typescript)",
        ],
        stdout: "0 transform\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["--no-experimental-strip-types", "--input-type=module-typescript", "-p", "process.features.typescript"],
        stdout: "false\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["--input-type=module", "-e", "import 'missing-cli-package/sub'"],
        stdout: "",
        stderr: "<internal source line>\n\nError [ERR_MODULE_NOT_FOUND]: Cannot find package 'missing-cli-package' imported from {dir}[eval1]\n    at <frames> {\n  code: 'ERR_MODULE_NOT_FOUND'\n}\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["--input-type=module", "-e", "import './missing.mjs'"],
        stdout: "",
        stderr: "<internal source line>\n\nError [ERR_MODULE_NOT_FOUND]: Cannot find module '{dir}missing.mjs' imported from {dir}[eval1]\n    at <frames> {\n  code: 'ERR_MODULE_NOT_FOUND',\n  url: '{url}missing.mjs'\n}\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["--input-type=module-typescript", "-e", "const n:number=1; throw new Error(\"boom\")"],
        stdout: "",
        stderr: "[eval]:1\nconst n       =1; throw new Error(\"boom\")\n                        ^\n\nError: boom\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["--input-type=commonjs-typescript", "-e", "const n:number=1; throw new Error(\"boom\")"],
        stdout: "",
        stderr: "[eval]:1\nconst n       =1; throw new Error(\"boom\")\n                  ^\n\nError: boom\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["--input-type=module-typescript", "-e", "const x = ;"],
        stdout: "",
        stderr: "[eval]:1\nconst x = ;\n          ^\n\nSyntaxError [ERR_INVALID_TYPESCRIPT_SYNTAX]: Expression expected\n    at <frames> {\n  code: 'ERR_INVALID_TYPESCRIPT_SYNTAX'\n}\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["--input-type=module", "--no_warnings", "-e", "await new Promise(()=>{})"],
        stdout: "",
        stderr: "",
        code: 13,
    },
    Case {
        args: &["--input-type=module", "-e", "const x = ;"],
        stdout: "",
        stderr: "{url}[eval1]:1\nconst x = ;\n          ^\n\nSyntaxError: Unexpected token ';'\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["--input-type=module-typescript", "-e", "enum Color { Red }"],
        stdout: "",
        stderr: "[eval]:1\nenum Color { Red }\n^^^^^^^^^^^^^^^^^^\n\nSyntaxError [ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX]: TypeScript enum is not supported in strip-only mode\n    at <frames> {\n  code: 'ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX'\n}\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["--input-type=commonjs-typescript", "-e", "export = 5"],
        stdout: "",
        stderr: "[eval]:1\nexport = 5\n^^^^^^^^^^\n\nSyntaxError [ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX]: TypeScript export assignment is not supported in strip-only mode\n    at <frames> {\n  code: 'ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX'\n}\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["--input-type=module-typescript", "--no-experimental-strip-types", "-e", "console.log(typeof require)"],
        stdout: "function\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "--input-type=module-typescript",
            "--no-experimental-strip-types",
            "-e",
            "const n: number = 1; console.log(n)",
        ],
        stdout: "",
        stderr: "[eval]:1\nconst n: number = 1; console.log(n)\n      ^\n\nSyntaxError: Missing initializer in const declaration\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["--no-strip-types", "--input-type=commonjs-typescript", "-p", "1"],
        stdout: "",
        stderr: "{exe}: bad option: --no-strip-types\n",
        code: 9,
    },
    Case {
        args: &[
            "--experimental-transform-types",
            "--no-warnings",
            "--input-type=module-typescript",
            "-e",
            "enum Color { Red }; console.log(Color.Red)",
        ],
        stdout: "0\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["--input-type=module", "-e", "export function then() { console.log('called') }; console.log('main')"],
        stdout: "main\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "--input-type=module-typescript",
            "-e",
            "import * as unused from './imp.mjs'; console.log(globalThis.imported)",
        ],
        stdout: "1\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "--input-type=module",
            "-e",
            r#"
import Module from "node:module";
import path from "node:path";
await 0;
console.log(path.basename(import.meta.filename), import.meta.main, import.meta.url.endsWith("/[eval1]"),
  typeof require, typeof __filename, typeof __dirname, module === Module, process.argv[1]);"#,
            "value",
        ],
        stdout: "[eval1] true true undefined undefined undefined true value\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &[
            "--input-type=module",
            "--import",
            "./imp.mjs",
            "-e",
            "import './imp.mjs'; console.log(await Promise.resolve(globalThis.imported));",
        ],
        stdout: "1\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["--input-type=module-typescript", "-e", "const x: number = await Promise.resolve(42); console.log(x)"],
        stdout: "42\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["--input-type=commonjs-typescript", "-p", "const x: number = 3; x"],
        stdout: "3\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["--input-type=module", "--input-type=commonjs", "-p", "typeof require"],
        stdout: "function\n",
        stderr: "",
        code: 0,
    },
    Case {
        args: &["--input-type=bad", "-e", "console.log(1)"],
        stdout: "",
        stderr: "{exe}: --input-type must be \"module\",\"commonjs\", \"module-typescript\" or \"commonjs-typescript\"\n",
        code: 9,
    },
    Case {
        args: &["--input-type=module", "-p", "1"],
        stdout: "",
        stderr: "<internal source line>\n\nError [ERR_EVAL_ESM_CANNOT_PRINT]: --print cannot be used with ESM input\n    at <frames> {\n  code: 'ERR_EVAL_ESM_CANNOT_PRINT'\n}\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["--input-type=module", "imp.mjs"],
        stdout: "",
        stderr: "<internal source line>\n\nError [ERR_INPUT_TYPE_NOT_ALLOWED]: --input-type can only be used with string input via --eval, --print, or STDIN\n    at <frames> {\n  code: 'ERR_INPUT_TYPE_NOT_ALLOWED'\n}\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["--input-type=module", "-e", "await 1;throw new Error('boom')"],
        stdout: "",
        stderr: "{url}[eval1]:1\nawait 1;throw new Error('boom')\n              ^\n\nError: boom\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["--input-type=module", "-e", "await 1;\nthrow new Error('boom')"],
        stdout: "",
        stderr: "{url}[eval1]:2\nthrow new Error('boom')\n      ^\n\nError: boom\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["--input-type=module", "-e", "throw new Error('boom')"],
        stdout: "",
        stderr: "{url}[eval1]:1\nthrow new Error('boom')\n      ^\n\nError: boom\n    at <frames>\n\nNode.js v22.22.2\n",
        code: 1,
    },
    Case {
        args: &["--input-type=module", "-e", "await 0;\n  await (async () => await new Promise(() => {}))();"],
        stdout: "",
        stderr: "Warning: Detected unsettled top-level await at {url}[eval1]:2\n  await (async () => await new Promise(() => {}))();\n  ^\n\n\n\n",
        code: 13,
    },
    Case {
        args: &["--input-type=module", "--no-warnings", "-e", "import './pending.mjs'; console.log('unreachable')"],
        stdout: "",
        stderr: "",
        code: 13,
    },
    Case {
        args: &[
            "--input-type=module-typescript",
            "--no-warnings",
            "-e",
            "for await (const x of [new Promise(() => {})]) {}",
        ],
        stdout: "",
        stderr: "",
        code: 13,
    },
    Case {
        args: &["--input-type=module", "--no-warnings", "-e", "await new Promise(() => {})"],
        stdout: "",
        stderr: "",
        code: 13,
    },
];
