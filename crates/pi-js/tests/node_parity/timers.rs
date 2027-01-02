use serde_json::json;

const SCRIPT: &str = r##"
const fs = require('node:fs');
const timers = require('node:timers');
const tp = require('node:timers/promises');
const stage = (name) => fs.writeFileSync('stage', name);
const tick = () => new Promise((resolve) => timers.setImmediate(resolve, 'pending'));
const failure = (error) => [error.name, error.code, error.message];
const thrown = (fn) => { try { fn(); return 'ok'; } catch (error) { return failure(error); } };
const settled = async (fn) => {
  let promise;
  try { promise = fn(); } catch (error) { return ['sync', ...failure(error)]; }
  try { return ['resolved', await promise]; } catch (error) { return ['rejected', ...failure(error)]; }
};

stage('callbacks');
const callbackTypeErrors = [
  thrown(() => timers.setTimeout(5)),
  thrown(() => timers.setInterval({})),
  thrown(() => timers.setImmediate('abc')),
];
const callbackThis = await new Promise((resolve) => {
  const timeout = timers.setTimeout(function (arg) {
    const outer = this === timeout ? 'timeout' : typeof this;
    const immediate = timers.setImmediate(function (other) {
      resolve([outer, arg, this === immediate ? 'immediate' : typeof this, other]);
    }, 'b');
  }, 1, 'a');
});

stage('hasRef');
const cleared = timers.setTimeout(() => {}, 100000);
timers.clearTimeout(cleared);
const unrefed = timers.setTimeout(() => {}, 100000).unref();
timers.clearTimeout(unrefed);
const unrefedBefore = unrefed.hasRef();
unrefed.ref();
const fired = await new Promise(resolve => {
  const timer = timers.setTimeout(() => resolve(timer), 1);
});
const interval = timers.setInterval(() => {}, 1000);
interval.close();
const hasRefAfterClearOrFire = [cleared.hasRef(), unrefedBefore, unrefed.hasRef(), fired.hasRef(), interval.hasRef()];

stage('warning');
const warnings = [];
const onWarning = (warning) => warnings.push([warning.name, warning.message]);
process.on('warning', onWarning);
timers.clearTimeout(timers.setTimeout(() => {}, 2 ** 31));
timers.clearTimeout(timers.setTimeout(() => {}, -5));
await tick();
process.removeListener('warning', onWarning);

stage('interval');
const iterator = tp.setInterval(1, 'iv');
const intervalReturnEndsIteration = [
  Object.prototype.toString.call(iterator),
  await iterator.next(),
  await iterator.return(),
  await Promise.race([iterator.next(), tick()]),
];
const controller = new AbortController();
const aborting = tp.setInterval(100000, 'iv', { signal: controller.signal });
const waiting = settled(() => aborting.next());
await tick();
controller.abort('why');
const intervalAbortThenDone = [await waiting, await settled(() => Promise.race([aborting.next(), tick()]))];

stage('abort');
const aborted = new AbortController();
aborted.abort('reason');
let abortErrorShape;
try {
  await tp.setTimeout(1, 'v', { signal: aborted.signal });
} catch (error) {
  abortErrorShape = [Object.keys(error), JSON.stringify(error), error.cause, error.constructor.name, error instanceof Error];
}

stage('validation');
const promiseOptionValidation = [
  await settled(() => tp.setTimeout(1, 'v', null)),
  await settled(() => tp.setImmediate('v', { ref: 'x' })),
  await settled(() => tp.scheduler.wait(1, { signal: {} })),
  await settled(() => tp.setTimeout(1, 'v', { signal: null })),
  await settled(() => tp.setInterval(1, 'v', 5).next()),
  await settled(() => tp.scheduler.wait('5')),
];

stage('stopped abort');
const stopper = new AbortController();
stopper.signal.addEventListener('abort', (event) => event.stopImmediatePropagation());
const stoppedOptions = { signal: stopper.signal, ref: false };
const stoppedTimeout = settled(() => tp.setTimeout(100000, 'v', stoppedOptions));
const stoppedInterval = settled(() => tp.setInterval(100000, 'v', stoppedOptions).next());
stopper.abort('halt');
const abortIgnoresStopImmediatePropagation = await Promise.race([Promise.all([stoppedTimeout, stoppedInterval]), tick()]);
stage('done');

return {
  callbackTypeErrors,
  callbackThis,
  hasRefAfterClearOrFire,
  timeoutOverflowWarning: warnings,
  promiseOptionValidation,
  intervalReturnEndsIteration,
  intervalAbortThenDone,
  abortErrorShape,
  abortIgnoresStopImmediatePropagation,
};
"##;

#[tokio::test]
async fn timers_match_node() {
    super::check(
        SCRIPT,
        json!({
            "callbackTypeErrors": [
                ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"callback\" argument must be of type function. Received type number (5)"],
                ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"callback\" argument must be of type function. Received an instance of Object"],
                ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"callback\" argument must be of type function. Received type string ('abc')"]
            ],
            "callbackThis": ["timeout", "a", "immediate", "b"],
            "hasRefAfterClearOrFire": [true, false, true, true, true],
            "timeoutOverflowWarning": [["TimeoutOverflowWarning", "2147483648 does not fit into a 32-bit signed integer.\nTimeout duration was set to 1."]],
            "promiseOptionValidation": [
                ["rejected", "TypeError", "ERR_INVALID_ARG_TYPE", "The \"options\" argument must be of type object. Received null"],
                ["rejected", "TypeError", "ERR_INVALID_ARG_TYPE", "The \"options.ref\" property must be of type boolean. Received type string ('x')"],
                ["rejected", "TypeError", "ERR_INVALID_ARG_TYPE", "The \"options.signal\" property must be an instance of AbortSignal. Received an instance of Object"],
                ["rejected", "TypeError", "ERR_INVALID_ARG_TYPE", "The \"options.signal\" property must be an instance of AbortSignal. Received null"],
                ["rejected", "TypeError", "ERR_INVALID_ARG_TYPE", "The \"options\" argument must be of type object. Received type number (5)"],
                ["rejected", "TypeError", "ERR_INVALID_ARG_TYPE", "The \"delay\" argument must be of type number. Received type string ('5')"]
            ],
            "intervalReturnEndsIteration": ["[object AsyncGenerator]", {"value": "iv", "done": false}, {"done": true}, {"done": true}],
            "intervalAbortThenDone": [["rejected", "AbortError", "ABORT_ERR", "The operation was aborted"], ["resolved", {"done": true}]],
            "abortErrorShape": [["code", "name"], "{\"code\":\"ABORT_ERR\",\"name\":\"AbortError\"}", "reason", "AbortError", true],
            "abortIgnoresStopImmediatePropagation": [
                ["rejected", "AbortError", "ABORT_ERR", "The operation was aborted"],
                ["rejected", "AbortError", "ABORT_ERR", "The operation was aborted"]
            ]
        }),
    )
    .await;
}
