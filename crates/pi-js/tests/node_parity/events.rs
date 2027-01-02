use serde_json::json;

const SCRIPT: &str = r##"
const E = require('node:events');
const stage = name => require('node:fs').writeFileSync('stage', name);
const failure = fn => {
  try { fn(); return null; } catch (e) { return [e.name, e.code ?? null, e.message]; }
};
const limit = E.defaultMaxListeners;
const listenerValidation = [
  failure(() => new E().setMaxListeners(-1)),
  failure(() => E.setMaxListeners('2')),
  failure(() => { E.defaultMaxListeners = NaN; }),
  failure(() => new E().once('data', 4)),
];
E.defaultMaxListeners = limit;

const captureDefault = [];
const before = new E();
E.captureRejections = true;
const during = new E();
E.captureRejections = false;
for (const emitter of [before, during, new E()]) {
  let captured = false;
  emitter.on('test', () => ({ then() { captured = true; } }));
  emitter.emit('test');
  captureDefault.push(captured);
}
captureDefault.push(failure(() => new E({ captureRejections: 1 })));

stage('capture');
const rejectionRouting = [];
const source = new E({ captureRejections: true });
source[E.captureRejectionSymbol] = function(err, event, ...args) {
  rejectionRouting.push([this === source, err.message, event, ...args]);
};
source.on('error', err => rejectionRouting.push(err.message));
source.once('job', async () => { throw new Error('failed'); });
source.emit('job', 3, 'payload');
rejectionRouting.push('emitted');
await new Promise(resolve => setImmediate(resolve));

const signal = AbortSignal.abort('cancelled');
const aborted = new E();
const preAbortedSignals = [failure(() => E.on(aborted, 'data', { signal })), aborted.eventNames()];
E.addAbortListener(signal, () => preAbortedSignals.push('abort'));
preAbortedSignals.push('sync');
await Promise.resolve();

stage('event target');
const target = new EventTarget();
const once = E.once(target, 'ready').then(([e]) => e.type, () => 'rejected');
const stream = E.on(target, 'ready');
const next = stream.next().then(({ value }) => value[0].type, () => 'rejected');
target.dispatchEvent(new Event('error'));
target.dispatchEvent(new Event('ready'));
const targetErrorEvents = await Promise.all([once, next]);
await stream.return();

stage('close');
const input = new E();
const untilEnd = E.on(input, 'data', { close: ['end', 'stop'] });
input.emit('data', 1);
input.emit('stop');
input.emit('data', 2);
const closeEvents = [input.eventNames(), (await untilEnd.next()).value, (await untilEnd.next()).done];
await untilEnd.return();

stage('watermarks');
const watermarks = [];
const flow = new E();
flow.pause = () => watermarks.push('pause');
flow.resume = () => watermarks.push('resume');
const buffered = E.on(flow, 'item', { highWaterMark: 2, lowWatermark: 2 });
for (const n of [1, 2, 3, 4]) { flow.emit('item', n); watermarks.push(n); }
for (let i = 0; i < 4; i++) watermarks.push((await buffered.next()).value[0]);
await buffered.return();

stage('iterator throw');
const iterator = E.on(new E(), 'data');
const pending = iterator.next().then(result => result.done, e => e.message);
const thrown = iterator.throw(new Error('stop'));
const status = await Promise.resolve(thrown).then(() => 'ok', e => e.message);
await iterator.return();
const iteratorThrow = [status, await pending];

stage('abort error');
const abortErrorShape = await E.once(new E(), 'x', { signal: AbortSignal.abort('gone') })
  .catch(e => [e.constructor.name, Object.keys(e), JSON.stringify(e), e.cause]);
const invalidEmitter = [failure(() => E.on({}, 'x')), await E.once(5, 'x').then(() => null, e => [e.name, e.code, e.message])];

stage('stopped abort');
const stopper = new AbortController();
stopper.signal.addEventListener('abort', e => e.stopImmediatePropagation());
const stoppedOnce = E.once(new E(), 'never', { signal: stopper.signal }).catch(e => e.name);
const stoppedNext = E.on(new E(), 'never', { signal: stopper.signal }).next().catch(e => e.name);
const stopped = [];
E.addAbortListener(stopper.signal, () => stopped.push('listener'));
stopper.abort('halt');
const unsettled = new Promise(resolve => setImmediate(resolve, 'pending'));
const abortListenersIgnoreStop = [stopped, await Promise.race([Promise.all([stoppedOnce, stoppedNext]), unsettled])];
return { listenerValidation, captureDefault, rejectionRouting, preAbortedSignals, targetErrorEvents,
  closeEvents, watermarks, iteratorThrow, abortErrorShape, invalidEmitter, abortListenersIgnoreStop };
"##;

#[tokio::test]
async fn event_listener_capture_abort_and_iterator_behavior_matches_node() {
    super::check(
        SCRIPT,
        json!({
            "listenerValidation": [
                ["RangeError", "ERR_OUT_OF_RANGE", "The value of \"setMaxListeners\" is out of range. It must be >= 0. Received -1"],
                ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"setMaxListeners\" argument must be of type number. Received type string ('2')"],
                ["RangeError", "ERR_OUT_OF_RANGE", "The value of \"defaultMaxListeners\" is out of range. It must be >= 0. Received NaN"],
                ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"listener\" argument must be of type function. Received type number (4)"]
            ],
            "captureDefault": [false, true, false, ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"options.captureRejections\" property must be of type boolean. Received type number (1)"]],
            "rejectionRouting": ["emitted", [true, "failed", "job", 3, "payload"]],
            "preAbortedSignals": [["AbortError", "ABORT_ERR", "The operation was aborted"], [], "sync", "abort"],
            "targetErrorEvents": ["ready", "ready"],
            "closeEvents": [[], [1], true],
            "watermarks": [1, 2, "pause", 3, 4, 1, 2, "resume", 3, 4],
            "iteratorThrow": ["ok", "stop"],
            "abortErrorShape": ["AbortError", ["code", "name"], "{\"code\":\"ABORT_ERR\",\"name\":\"AbortError\"}", "gone"],
            "invalidEmitter": [
                ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"emitter\" argument must be an instance of EventEmitter. Received an instance of Object"],
                ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"emitter\" argument must be an instance of EventEmitter. Received type number (5)"]
            ],
            "abortListenersIgnoreStop": [["listener"], ["AbortError", "AbortError"]]
        }),
    )
    .await;
}
