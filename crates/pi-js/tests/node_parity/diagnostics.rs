use serde_json::json;

const SCRIPT: &str = r##"
const dc = require('node:diagnostics_channel');
const { AsyncLocalStorage, AsyncResource, createHook, executionAsyncResource, triggerAsyncId } = require('node:async_hooks');

const direct = new dc.Channel('direct');
const listener = () => {};
direct.subscribe(listener);
const registeredChannel = [dc.channel('direct') === direct, dc.hasSubscribers('direct'), dc.unsubscribe('direct', listener)];

const trace = dc.tracingChannel('operation');
const handlers = { asyncEnd() {} };
trace.subscribe(handlers);
const callbackContext = {};
const outer = trace.traceCallback(cb => cb(null, 7) === undefined ? 'done' : 'leaked', -1, callbackContext, null, () => 42);
const tracedCallbackReturn = [outer, callbackContext.result];
const promise = Promise.resolve(12);
promise.then = () => 'overridden';
const tracedPromiseThen = await trace.tracePromise(() => promise);
trace.unsubscribe(handlers);

const custom = dc.tracingChannel(trace);
const traceRouting = [Reflect.set(custom, 'start', dc.channel('other')), custom.start === trace.start,
  Reflect.deleteProperty(trace, 'end')];

const storage = new AsyncLocalStorage();
const resource = storage.run('captured', () => new AsyncResource('parent'));
const snapshot = resource.runInAsyncScope(() => AsyncLocalStorage.snapshot());
const snapshotScope = snapshot.call({}, function (n) {
  'use strict';
  return [triggerAsyncId() === resource.asyncId(), this === undefined, storage.getStore(), n];
}, 9);

const hookStores = [];
function record(id) {
  if (id === resource.asyncId()) hookStores.push(storage.getStore());
}
const scopeHook = createHook({ before: record, after: record }).enable();
storage.run('caller', () => {
  resource.runInAsyncScope(() => hookStores.push(executionAsyncResource() === resource));
  hookStores.push(storage.getStore());
});
scopeHook.disable();

const hookChanges = [];
const late = createHook({ init(id, type) { if (type === 'task') hookChanges.push('late'); } });
const early = createHook({ init(id, type) { if (type === 'task') hookChanges.push('early'); } });
const first = createHook({ init(id, type) {
  if (type !== 'task') return;
  hookChanges.push('first');
  early.disable();
  late.enable();
  if (hookChanges.length === 1) new AsyncResource('task');
} }).enable();
early.enable();
new AsyncResource('task');
new AsyncResource('task');
let emptyResourceType = 'accepted';
try { new AsyncResource(''); } catch (e) { emptyResourceType = [e.name, e.code, e.message]; }
first.disable();
late.disable();
storage.disable();
return { registeredChannel, tracedCallbackReturn, tracedPromiseThen, traceRouting, snapshotScope,
  hookStores, hookChanges, emptyResourceType };
"##;

#[tokio::test]
async fn tracing_channels_and_async_resource_scopes_match_node() {
    super::check(
        SCRIPT,
        json!({
            "registeredChannel": [true, true, true],
            "tracedCallbackReturn": ["done", 7],
            "tracedPromiseThen": 12,
            "traceRouting": [false, true, false],
            "snapshotScope": [true, true, "captured", 9],
            "hookStores": ["captured", true, "captured", "caller"],
            "hookChanges": ["first", "first", "early", "early", "first", "late"],
            "emptyResourceType": ["TypeError", "ERR_ASYNC_TYPE", "Invalid name for async \"type\": "]
        }),
    )
    .await;
}
