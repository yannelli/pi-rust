//! Reversible synchronous hooks in a shared extension runtime.
use crate::common::{run_cjs_within, runtime, tempdir, write};
use serde_json::json;

#[tokio::test]
async fn deregistration_restores_native_imports_after_the_pending_link() {
    let (_dir, root) = tempdir();
    let (runtime, _) = runtime(&root);
    runtime.register_virtual_module("virtual-sdk", pi_js::VirtualModule::Json(json!({"n":3})));
    write(&root, "meta.mjs", "export const resolve = import.meta.resolve");
    write(&root, "package.json", r#"{"version":"1.0.0"}"#);
    let json_import = "import pkg from './package.json'; export default pkg.version;";
    write(&root, "before.ts", json_import);
    write(&root, "after.ts", json_import);
    write(&root, "entry.mjs", "export default 'original';");
    write(&root, "dep.mjs", "export default { value: 42 };");
    let result = run_cjs_within(
        &runtime,
        &root,
        r#"
const stage = require('fs').appendFileSync.bind(null, require('path').join(__dirname,'stage'));
stage('native');
const { registerHooks } = require('node:module');
const { resolve } = await import('./meta.mjs');
const before = await import('./before.ts');
const sdk = await import('virtual-sdk');
const names = [resolve('virtual-sdk')];
stage('in flight');
const hook = registerHooks({
  load(url, ctx, next) {
    if (!url.endsWith('/entry.mjs')) return next(url);
    hook.deregister();
    return {format:'module', source:"export {default} from './dep.mjs'", shortCircuit:true};
  }
});
names.push(resolve('virtual-sdk'));
const entry = await import('./entry.mjs');
stage('deregistered');
names.push(resolve('virtual-sdk'));
const after = await import('./after.ts');
const same = entry === await import('./entry.mjs') && sdk === await import('virtual-sdk');
const again = registerHooks({ resolve(name, ctx, next) {
  return next(name === 'alias' ? './entry.mjs' : name);
}});
const alias = await import('alias');
again.deregister();
return [before.default, after.default, entry.default.value, same, alias === entry, names];
"#,
        20,
    )
    .await;
    assert_eq!(result, json!(["1.0.0", "1.0.0", 42, true, true, ["virtual-sdk", "virtual-sdk", "virtual-sdk"]]));
}

#[tokio::test]
async fn active_hooks_allow_local_json_without_weakening_attribute_checks() {
    let (_dir, root) = tempdir();
    write(&root, "settings.json", r#"{"n":7}"#);
    write(&root, "other.json", "{}");
    write(&root, "local.ts", "import settings from './settings.json'; export default settings.n");
    write(&root, "not-json.mjs", "export default 42");
    let (runtime, _) = runtime(&root);
    let result = run_cjs_within(
        &runtime,
        &root,
        r#"
require('fs').writeFileSync(require('path').join(__dirname, 'stage'), 'active JSON');
const { registerHooks } = require('node:module');
let seen;
const hook = registerHooks({
  load(url, ctx, next) {
    if (url.endsWith('/settings.json')) seen = [ctx.format, Object.keys(ctx.importAttributes)];
    return next(url, ctx);
  }
});
const local = await import('./local.ts');
const code = promise => promise.then(() => 'loaded', error => error.code);
const invalid = await code(import('./other.json', {with: {type: 'text'}}));
const incompatible = await code(import('./not-json.mjs', {with: {type: 'json'}}));
const data = await code(import('data:application/json,{}'));
hook.deregister();
return [local.default, seen, invalid, incompatible, data];
"#,
        20,
    )
    .await;
    assert_eq!(
        result,
        json!([
            7,
            ["json", []],
            "ERR_IMPORT_ATTRIBUTE_UNSUPPORTED",
            "ERR_IMPORT_ATTRIBUTE_TYPE_INCOMPATIBLE",
            "ERR_IMPORT_ATTRIBUTE_MISSING"
        ])
    );
}

#[tokio::test]
async fn synchronous_load_failures_are_retried() {
    let (_dir, root) = tempdir();
    write(&root, "first.mjs", "export default 1");
    write(&root, "second.mjs", "export default 2");
    write(&root, "third.mjs", "export default 3");
    let (runtime, _) = runtime(&root);
    let result = run_cjs_within(
        &runtime,
        &root,
        r#"
require('fs').writeFileSync(require('path').join(__dirname, 'stage'), 'retry');
const { registerHooks } = require('module');
const seen = new Set();
const hook = registerHooks({
  load(url, ctx, next) {
    if (!seen.has(url)) {
      seen.add(url);
      if (url.endsWith('/third.mjs')) return {format:'module',source:'export const ;',shortCircuit:true};
      throw new Error('once');
    }
    return next(url);
  }
});
const load = name => import(name).then(m => m.default, e => e.message);
const values = [await load('./first.mjs'), await load('./first.mjs'), await load('./second.mjs')];
values.push(await import('./third.mjs').catch(e => e.name), await load('./third.mjs'));
hook.deregister();
return [...values, await load('./second.mjs')];
"#,
        20,
    )
    .await;
    assert_eq!(result, json!(["once", 1, "once", "SyntaxError", 3, 2]));
}

#[tokio::test]
async fn commonjs_handlers_and_nested_require_work_with_both_apis() {
    let (_dir, root) = tempdir();
    write(&root, "note.txt", "hello text");
    write(&root, "outer.cjs", "module.exports = require('alias')");
    write(&root, "inner.cjs", "module.exports = 'inner'");
    let (runtime, _) = runtime(&root);
    let result = run_cjs_within(
        &runtime,
        &root,
        r#"
const fs = require('fs');
const stage = fs.appendFileSync.bind(null, require('path').join(__dirname,'stage'));
const { registerHooks, register } = require('module');
require.extensions['.txt'] = (m, file) => { m.exports = fs.readFileSync(file, 'utf8').toUpperCase(); };
let seen = 0;
const hook = registerHooks({
  resolve(name, ctx, next) { return next(name === 'alias' ? './inner.cjs' : name); },
  load(url, ctx, next) { if (url.endsWith('.txt')) seen++; return next(url); }
});
stage('custom');
const text = require('./note.txt');
stage('nested');
register('data:text/javascript,export%20{}');
const value = require('./outer.cjs');
hook.deregister();
return [text, seen, value];
"#,
        20,
    )
    .await;
    assert_eq!(result, json!(["HELLO TEXT", 0, "inner"]));
}

#[tokio::test]
async fn commonjs_validates_conditions_and_compiles_an_unknown_format() {
    let (_dir, root) = tempdir();
    let (runtime, _) = runtime(&root);
    let result = run_cjs_within(
        &runtime,
        &root,
        r#"
require('fs').writeFileSync(require('path').join(__dirname, 'stage'), 'conditions');
const { registerHooks } = require('node:module');
const hook = registerHooks({
  resolve(name, ctx, next) {
    if (name === 'unknown') return {url:'custom:unknown',shortCircuit:true};
    return next(name, {conditions:'not an array'});
  },
  load() { return {format:'other',source:'module.exports=42',shortCircuit:true}; }
});
const value = require('unknown');
let code;
try { require('node:fs'); } catch (error) { code = error.code; }
hook.deregister();
return [value, code];
"#,
        20,
    )
    .await;
    assert_eq!(result, json!([42, "ERR_INVALID_ARG_VALUE"]));
}

#[tokio::test]
async fn commonjs_hooks_see_package_and_typescript_formats() {
    let (_dir, root) = tempdir();
    write(&root, "plain.js", "module.exports = 1");
    write(&root, "plain.ts", "const n: number = 2; module.exports = n");
    write(&root, "typed.mts", "const n: number = 3; export default n");
    write(&root, "typed.cts", "const n: number = 4; module.exports = n");
    write(&root, "esm/package.json", r#"{"type":"module"}"#);
    write(&root, "esm/index.js", "export default 5");
    write(&root, "cjs/package.json", r#"{"type":"commonjs"}"#);
    write(&root, "cjs/index.js", "module.exports = 6");
    let (runtime, _) = runtime(&root);
    let result = run_cjs_within(
        &runtime,
        &root,
        r#"
require('fs').writeFileSync(require('path').join(__dirname, 'stage'), 'formats');
const { registerHooks } = require('module');
const seen = [];
const hook = registerHooks({ load(url, ctx, next) {
  const result = next(url, ctx);
  seen.push([ctx.format, result.format]);
  return result;
}});
const values = [require('./plain.js'), require('./plain.ts'), require('./typed.mts').default,
  require('./typed.cts'), require('./esm/index.js').default, require('./cjs/index.js')];
require('node:path');
hook.deregister();
return [values, seen];
"#,
        20,
    )
    .await;
    assert_eq!(
        result,
        json!([
            [1, 2, 3, 4, 5, 6],
            [
                [null, null],
                ["typescript", "typescript"],
                ["module-typescript", "module-typescript"],
                ["commonjs-typescript", "commonjs-typescript"],
                ["module", "module"],
                ["commonjs", "commonjs"],
                ["builtin", "builtin"]
            ]
        ])
    );
}
