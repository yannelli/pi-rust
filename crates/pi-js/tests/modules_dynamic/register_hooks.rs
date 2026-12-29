//! Synchronous loader hooks, compared with Node 22.23.5.
use crate::common::{run_cjs_within, runtime, tempdir, write};
use serde_json::json;

#[tokio::test]
async fn resolve_can_delegate_twice_and_deregister_after_import() {
    let (_dir, root) = tempdir();
    write(&root, "sdk.mjs", "export default 'original'");
    write(&root, "bundle.mjs", "export default 'bundle'");
    write(&root, "plugin/index.mjs", "export { default } from '../sdk.mjs'");
    write(&root, "plugin/other.mjs", "export { default } from '../sdk.mjs'");
    write(
        &root,
        "entry.mjs",
        r#"
import { registerHooks } from 'node:module';
export default async () => {
  const dir = new URL('./plugin/', import.meta.url).href;
  const sdk = import.meta.resolve('./sdk.mjs');
  const bundle = import.meta.resolve('./bundle.mjs');
  const calls = [];
  const hook = registerHooks({
    resolve(name, ctx, next) {
      const result = next(name, ctx);
      if (result.url === sdk && ctx.parentURL?.startsWith(dir)) {
        calls.push(ctx.conditions, result.format);
        return next(bundle, ctx);
      }
      return result;
    }
  });
  let first;
  try {
    first = await import('./plugin/index.mjs');
  } finally {
    hook.deregister();
    hook.deregister();
  }
  const other = await import('./plugin/other.mjs');
  return [first.default, other.default, first === await import('./plugin/index.mjs'), calls];
};
"#,
    );
    let (runtime, _) = runtime(&root);
    let result = run_cjs_within(
        &runtime,
        &root,
        r#"
require('fs').writeFileSync(require('path').join(__dirname, 'stage'), 'import');
return (await import('./entry.mjs')).default();
"#,
        20,
    )
    .await;
    assert_eq!(
        result,
        json!(["bundle", "original", true, [["node", "import", "module-sync", "node-addons"], "module"]])
    );
}

#[tokio::test]
async fn synchronous_chains_wrap_loads_and_preserve_import_attributes() {
    let (_dir, root) = tempdir();
    write(&root, "value.mjs", "export default 3");
    write(&root, "meta.mjs", "export default import.meta.resolve('alias')");
    let (runtime, _) = runtime(&root);
    let result = run_cjs_within(
        &runtime,
        &root,
        r#"
require('fs').writeFileSync(require('path').join(__dirname, 'stage'), 'chains');
const { registerHooks } = require('module');
const trace = [];
const base = registerHooks({
  resolve(name, ctx, next) {
    if (name === 'alias') {
      trace.push(ctx.marker);
      return {url:'custom:data', importAttributes:{type:'json'}, shortCircuit:true};
    }
    return next(name);
  },
  load(url, ctx, next) {
    if (url === 'custom:data') {
      trace.push(ctx.importAttributes.type);
      return {format:'json', source:Buffer.from('{"n":8}'), shortCircuit:true};
    }
    return next(url, ctx);
  },
});
const outer = registerHooks({
  resolve(name, ctx, next) {
    if (name === 'alias') trace.push('outer');
    return next(name, {marker: 'inner'});
  },
  load(url, ctx, next) {
    const result = next(url);
    if (url.endsWith('/value.mjs')) {
      trace.push([ctx.format, Buffer.isBuffer(result.source)]);
      result.source = result.source.toString().replace('3','9');
    }
    return result;
  },
});
const a = await import('./value.mjs');
const b = await import('alias');
const meta = await import('./meta.mjs');
outer.deregister();
base.deregister();
return [Object.isFrozen(base), Object.keys(base), a.default, b.default.n, meta.default, trace];
"#,
        20,
    )
    .await;
    assert_eq!(
        result,
        json!([
            true,
            ["resolve", "load"],
            9,
            8,
            "custom:data",
            [["module", true], "outer", "inner", "json", "outer", "inner"]
        ])
    );
}

#[tokio::test]
async fn existing_require_and_create_require_follow_the_hooks() {
    let (_dir, root) = tempdir();
    write(&root, "value.cjs", "module.exports = require('injected') + 1");
    write(&root, "parent.mjs", "export {default} from 'child'");
    let (runtime, _) = runtime(&root);
    let result = run_cjs_within(
        &runtime,
        &root,
        r#"
require('fs').writeFileSync(require('path').join(__dirname, 'stage'), 'require');
const { registerHooks, createRequire } = require('node:module');
const other = createRequire(__filename);
const trace = [];
const hook = registerHooks({
  resolve(name, ctx, next) {
    if (name === 'injected' || name === 'child') {
      trace.push([name,ctx.conditions,ctx.parentURL.split('/').pop()]);
      return {url:'custom:' + name,shortCircuit:true};
    }
    return next(name === 'alias' ? './value.cjs' : name);
  },
  load(url, ctx, next) {
    if (url === 'custom:injected') return {format:'commonjs',source:'module.exports = 5',shortCircuit:true};
    if (url === 'custom:child') return {format:'module',source:'export default 7',shortCircuit:true};
    const result = next(url,ctx);
    if (url.endsWith('/value.cjs')) {
      trace.push([ctx.format,typeof result.source]);
      result.source = result.source.replace('+ 1','+ 3');
    }
    return result;
  }
});
const a = require('alias');
const b = other('./value.cjs');
const c = other('./parent.mjs');
hook.deregister();
delete require.cache[require.resolve('./value.cjs')];
let code;
try { require('alias'); } catch (e) { code=e.code; }
return [a,b,c.default,code,trace];
"#,
        20,
    )
    .await;
    assert_eq!(
        result,
        json!([
            8,
            8,
            7,
            "MODULE_NOT_FOUND",
            [
                ["commonjs", "string"],
                ["injected", ["require", "node", "node-addons", "module-sync"], "value.cjs"],
                ["child", ["node", "import", "module-sync", "node-addons"], "parent.mjs"]
            ]
        ])
    );
}

#[tokio::test]
async fn synchronous_hooks_wrap_the_registered_worker() {
    let (_dir, root) = tempdir();
    write(
        &root,
        "worker.mjs",
        r#"
export async function resolve(name, context, next) {
  return name === 'inner' ? {url:'custom:inner', shortCircuit:true} : next(name);
}
export async function load(url, context, next) {
  return url === 'custom:inner'
    ? {format:'module', source:'export default 4', shortCircuit:true} : next(url);
}
"#,
    );
    let (runtime, _) = runtime(&root);
    let result = run_cjs_within(
        &runtime,
        &root,
        r#"
const { register, registerHooks } = require('module');
const file = require('url').pathToFileURL(__filename);
const stage = require('fs').appendFileSync.bind(null, require('path').join(__dirname, 'stage'));
stage('register');
const hook = registerHooks({
  resolve(name, ctx, next) { return next(name === 'outer' ? 'inner' : name); },
  load(url, ctx, next) {
    const result = next(url);
    if (url === 'custom:inner') result.source = result.source.toString().replace('4','6');
    return result;
  }
});
register('./worker.mjs', file);
stage('import');
const first = await import('outer');
hook.deregister();
const second = await import('inner');
return [first.default, first === second, await import('outer').catch(e => e.code)];
"#,
        20,
    )
    .await;
    assert_eq!(result, json!([6, true, "ERR_MODULE_NOT_FOUND"]));
}

#[tokio::test]
async fn invalid_hooks_fail_at_the_offending_step() {
    let (_dir, root) = tempdir();
    let (runtime, _) = runtime(&root);
    let result = run_cjs_within(
        &runtime,
        &root,
        r#"
require('fs').writeFileSync(require('path').join(__dirname, 'stage'), 'errors');
const { registerHooks } = require('module');
const out = [];
for (const hooks of [
  {resolve:1}, {load:true},
  {resolve(){return {url:'node:path'}}},
  {resolve(){return {shortCircuit:true,url:2}}},
  {load(){return {shortCircuit:true,format:'module',source:2}}},
]) {
  let hook;
  try {
    hook = registerHooks(hooks);
    await import('data:text/javascript,export default 1');
  } catch (e) {
    out.push([e.name,e.code,e.message]);
  } finally {
    hook?.deregister();
  }
}
return out;
"#,
        20,
    )
    .await;
    assert_eq!(
        result,
        json!([
            [
                "TypeError",
                "ERR_INVALID_ARG_TYPE",
                r#"The "hooks.resolve" property must be of type function. Received type number (1)"#
            ],
            [
                "TypeError",
                "ERR_INVALID_ARG_TYPE",
                r#"The "hooks.load" property must be of type function. Received type boolean (true)"#
            ],
            [
                "TypeError",
                "ERR_INVALID_RETURN_PROPERTY_VALUE",
                r#"Expected true to be returned for the "shortCircuit" from the "resolve" hook but got undefined."#
            ],
            [
                "TypeError",
                "ERR_INVALID_RETURN_PROPERTY_VALUE",
                r#"Expected a URL string to be returned for the "url" from the "resolve" hook but got type number (2)."#
            ],
            [
                "TypeError",
                "ERR_INVALID_RETURN_PROPERTY_VALUE",
                r#"Expected a string, an ArrayBuffer, or a TypedArray to be returned for the "source" from the "load" hook but got type number (2)."#
            ]
        ])
    );
}
