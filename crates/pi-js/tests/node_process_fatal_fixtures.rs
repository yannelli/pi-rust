//! The scripts the cases of node_process_fatal run, written to a temporary directory.

pub(crate) const FIXTURES: &[(&str, &str)] = &[
    ("argv.js", "console.log(JSON.stringify([process.execArgv, process.argv.slice(2)]));"),
    (
        "async_fn.js",
        "async function run() {
  await null;
  throw new Error('async');
}
run();",
    ),
    (
        "capture_sync.js",
        "process.on('exit', (code) => console.log('exit', code));
process.setUncaughtExceptionCaptureCallback((error) => console.log('capture', error.message));
throw new Error('main');",
    ),
    (
        "capture_throws.js",
        "process.on('exit', (code) => console.log('exit', code));
process.setUncaughtExceptionCaptureCallback(() => { throw new Error('from capture'); });
setTimeout(() => { throw new Error('first'); }, 1);",
    ),
    (
        "custom_inspect.js",
        "const error = new Error('custom');
error[Symbol.for('nodejs.util.inspect.custom')] = () => 'CUSTOM';
throw error;",
    ),
    (
        "error_props.js",
        "const error = new TypeError('bad thing');
error.code = 'E_BAD';
error.extra = { n: 1 };
throw error;",
    ),
    (
        "esm_capture.mjs",
        r#"process.setUncaughtExceptionCaptureCallback((e) => console.log("capture", e.message));
throw new Error("esm cap");"#,
    ),
    (
        "esm_fatal.mjs",
        "process.on('uncaughtException', (error, origin) => console.log('listener', error.message, origin));
throw new Error('esm');",
    ),
    ("esm_num.mjs", "throw 42;"),
    (
        "esm_plain.mjs",
        "process.on('exit', (code) => console.log('exit', code));
throw new Error('esm plain');",
    ),
    (
        "exit_calls_exit.js",
        "process.on('exit', (code) => { console.log('exit', code); process.exit(3); });
throw new Error('main');",
    ),
    (
        "exit_code_rejection.js",
        "process.exitCode = 4;
process.on('exit', (code) => console.log('exit', code, process.exitCode));
Promise.reject(new Error('r'));",
    ),
    (
        "exit_listener_throws.js",
        "process.on('exit', () => { throw new Error('in exit'); });
throw new Error('main');",
    ),
    (
        "exit_sets_code.js",
        "process.on('exit', (code) => { console.log('exit', code); process.exitCode = 9; });
throw new Error('main');",
    ),
    (
        "fake_error.js",
        r#"throw { name: 'Fake', message: 'not an error', stack: 'Fake: not an error\n    at nowhere' };"#,
    ),
    (
        "fatal_rejection.js",
        "process.on('exit', (code) => console.log('exit', code));
Promise.reject(42);",
    ),
    (
        "fatal_rejection_error.js",
        "process.on('exit', (code) => console.log('exit', code));
Promise.reject(new Error('rejected'));",
    ),
    (
        "fatal_sync.js",
        "process.on('exit', (code) => console.log('exit', code, process.exitCode));
process.exitCode = 5;
throw new Error('main');",
    ),
    (
        "fatal_timer.js",
        "process.on('exit', (code) => console.log('exit', code));
setTimeout(() => { throw new Error('late'); }, 1);",
    ),
    (
        "finally.js",
        "try {
  throw new Error('a');
} finally {
  console.log('cleanup');
}",
    ),
    ("first_line.js", "function f() { throw new Error('first'); }\nf();"),
    (
        "handler_throws.js",
        "process.on('exit', (code) => console.log('exit', code));
process.on('uncaughtException', () => { throw new Error('inner'); });
setTimeout(() => { throw new Error('first'); }, 1);",
    ),
    (
        "listener_throws_rej.js",
        "process.on('exit', (code) => console.log('exit', code));
process.on('unhandledRejection', () => { throw new Error('from listener'); });
Promise.reject(new Error('rejected'));",
    ),
    ("imp.mjs", "globalThis.imported = 1;"),
    ("pending.mjs", "await new Promise(() => {});"),
    ("globals.cjs", "console.log(typeof globalThis.require, typeof globalThis.module);"),
    ("globals.mjs", "console.log(typeof globalThis.require, typeof globalThis.module); globalThis.require = 23;"),
    ("register.mjs", "import { register } from 'node:module'; register('./alias.mjs', import.meta.url);"),
    (
        "alias.mjs",
        "export function resolve(name, context, next) { return next(name === 'alias' ? './imp.mjs' : name, context); }",
    ),
    ("import_listener.js", "process.on('uncaughtException', (e, o) => console.log('listener', o));\nthrow 5;"),
    ("import_throw.js", "process.on('exit', (c) => console.log('exit', c));\n  throw new Error('c');"),
    ("main_ok.js", "console.log('main ran')"),
    (
        "monitor_only.js",
        "process.on('uncaughtExceptionMonitor', (error, origin) => console.log('monitor', error.message, origin));
process.on('exit', (code) => console.log('exit', code));
throw new Error('boom');",
    ),
    (
        "nested.js",
        "function inner() {
	throw new RangeError('deep');
}
function outer() { inner(); }
outer();",
    ),
    (
        "order_micro.js",
        "process.on('uncaughtException', (error) => console.log('listener', error.message));
Promise.resolve().then(() => console.log('micro'));
process.nextTick(() => console.log('tick'));
setImmediate(() => console.log('immediate'));
throw new Error('main');",
    ),
    ("pre.js", "throw new Error('pre')"),
    (
        "pre_handled.js",
        r#"process.on("uncaughtException", (e) => console.log("listener", e.message));
throw new Error("pre handled");"#,
    ),
    (
        "rejection_handled_listener.js",
        "process.on('exit', (code) => console.log('exit', code));
process.on('unhandledRejection', (reason) => console.log('unhandled', reason));
Promise.reject(42);",
    ),
    ("rejection_object.js", "Promise.reject({ a: 1 });"),
    (
        "rethrow.js",
        "try {
  throw new Error('a');
} catch (error) {
  console.log('caught');
  throw error;
}",
    ),
    (
        "sync_throw.js",
        "process.on('exit', (code) => console.log('exit', code));
process.on('uncaughtException', (error, origin) => console.log('listener', error.message, origin));
throw new Error('main');",
    ),
    (
        "throw_in_exit_normal.js",
        "process.on('exit', () => { throw new Error('in exit'); });
console.log('main done');",
    ),
    ("throw_null.js", "throw null;"),
    ("throw_object.js", "throw { a: 1, b: 'x' };"),
    (
        "throw_string.js",
        "process.on('exit', (code) => console.log('exit', code));
throw 'plain string';",
    ),
    ("throw_symbol.js", "throw Symbol('s');"),
    (
        "typed.ts",
        "interface Point {
  x: number;
}
const origin: Point = { x: 0 };
function f(point: Point): never {
  throw new Error('typed ' + point.x);
}
f(origin);",
    ),
];
