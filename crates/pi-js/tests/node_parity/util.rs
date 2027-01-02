use serde_json::json;

const SCRIPT: &str = r##"
const util = require('node:util');
const vm = require('node:vm');
const { PassThrough } = require('node:stream');
process.noDeprecation = true;
delete process.env.FORCE_COLOR;
const fail = (fn) => {
  try {
    fn();
    return 'no error';
  } catch (error) {
    return `${error.code}: ${error.message}`;
  }
};
const reject = (promise) => promise.then(() => 'resolved', (error) => `${error.code}: ${error.message}`);

const negated = util.parseArgs({
  args: ['--no-color', '--verbose'],
  options: { color: { type: 'boolean' }, verbose: { type: 'boolean' } },
  allowNegative: true,
  tokens: true,
});

const falsy = await new Promise((resolve) => util.callbackify(() => Promise.reject(0))((error) => resolve([error.code, error.message, error.reason])));
const receiver = { name: 'receiver' };
const boundThis = await new Promise((resolve) => util.callbackify(async () => 1).call(receiver, function () { resolve(this === receiver); }));

const Legacy = function () {};
const Base = function () {};
Base.prototype.hello = () => 'hi';
util.inherits(Legacy, Base);
const plainCtor = { prototype: {} };
util.inherits(plainCtor, { prototype: { shared: true } });

class Widget {
  static create() { return 'static'; }
}
const Deprecated = util.deprecate(Widget, 'Widget is deprecated', 'PARITY1');
const widget = new Deprecated();

const controller = new AbortController();
const pending = util.aborted(controller.signal, {});
controller.abort();
const abortEvent = await pending;

const tty = { isTTY: true, write() {}, on() {} };
const plain = { validateStream: false };
const nestedStyle = util.styleText(['bold', 'red'], `a${util.styleText('red', 'b', plain)}c`, plain);
const ttyStyle = util.styleText('red', 'x', { stream: tty });
process.env.FORCE_COLOR = '0';
const forcedOff = util.styleText('red', 'x', { stream: tty });
delete process.env.FORCE_COLOR;

const foreign = vm.runInNewContext('({ date: new Date(0), map: new Map(), set: new Set(), regexp: /x/g, promise: Promise.resolve(), buffer: new ArrayBuffer(1), view: new DataView(new ArrayBuffer(1)), bytes: new Uint8Array(1), number: Object(1), error: new Error("x") })');
const checks = ['isDate', 'isMap', 'isSet', 'isRegExp', 'isPromise', 'isArrayBuffer', 'isDataView', 'isUint8Array', 'isNumberObject'];
const fakes = [Date, Map, Set, RegExp, Promise, ArrayBuffer, DataView, Uint8Array, Number];

return {
  parseArgsNegatedTokenName: [negated.values, negated.tokens.map((token) => `${token.name} ${token.rawName}`)],
  callbackifyErrors: [
    fail(() => util.callbackify(1)),
    fail(() => util.callbackify(async () => 1)(1, 2)),
    falsy,
    boundThis,
  ],
  inheritsValidation: [
    fail(() => util.inherits(null, Base)),
    fail(() => util.inherits(Legacy, undefined)),
    fail(() => util.inherits(Legacy, () => {})),
    new Legacy().hello(),
    Legacy.super_ === Base,
    Object.getPrototypeOf(plainCtor.prototype).shared,
  ],
  deprecateWrapsClasses: [
    widget instanceof Widget,
    widget instanceof Deprecated,
    Deprecated.prototype === Widget.prototype,
    Deprecated.create(),
    fail(() => util.deprecate(() => {}, 'message', 5)),
  ],
  abortedValidation: [
    await reject(util.aborted({}, {})),
    await reject(util.aborted(undefined, {})),
    await reject(util.aborted(AbortSignal.abort(), 1)),
    await reject(util.aborted(AbortSignal.abort(), null)),
    (await util.aborted(AbortSignal.abort(), () => {})) === undefined,
    abortEvent instanceof Event && abortEvent.type,
  ],
  styleTextNode22: [
    nestedStyle,
    util.styleText(['underline', 'none'], 'x', plain),
    util.styleText(['dim', 'bgRed', 'strikethrough', 'grey'], 'x', plain),
    util.styleText('red', 'x', { stream: new PassThrough() }),
    ttyStyle,
    forcedOff,
    fail(() => util.styleText('red', 5)),
    fail(() => util.styleText('red', 'x', { stream: {} })),
    fail(() => util.styleText('red', 'x', { validateStream: 1 })),
    fail(() => util.styleText('nope', 'x', plain)).replace(/must be one of: .*\./, 'must be one of: <styles>.'),
  ],
  typesBrandChecks: [
    Object.keys(foreign).map((key) => `${key}:${checks.filter((name) => util.types[name](foreign[key])).join(',')}`),
    checks.map((name, index) => util.types[name](Object.create(fakes[index].prototype))),
    [util.types.isDate(new Proxy(new Date(), {})), util.types.isMap(new Proxy(new Map(), {})), util.types.isRegExp(RegExp.prototype)],
    [util.types.isTypedArray(new Float64Array(1)), util.types.isBoxedPrimitive(Object(Symbol())), util.types.isBigIntObject(Object(1n))],
    util.isError(foreign.error),
  ],
  legacyHelpers: [
    util.isBuffer(Buffer.alloc(1)),
    util.isBuffer(new Uint8Array(1)),
    util._extend({ a: 1, b: 1 }, Object.assign(Object.create({ inherited: 1 }), { b: 2, c: 3 })),
    util._extend({ a: 1 }, 'text'),
    util.types.isArgumentsObject((function () { return arguments; })()),
    util.types.isArgumentsObject([]),
    util.types.isArgumentsObject({ [Symbol.toStringTag]: 'Arguments' }),
    typeof util.types.isFloat16Array,
  ],
};
"##;

#[tokio::test]
async fn util_helpers_match_node() {
    super::check(
        SCRIPT,
        json!({
            "parseArgsNegatedTokenName": [
                {
                    "color": false,
                    "verbose": true
                },
                [
                    "color --no-color",
                    "verbose --verbose"
                ]
            ],
            "callbackifyErrors": [
                "ERR_INVALID_ARG_TYPE: The \"original\" argument must be of type function. Received type number (1)",
                "ERR_INVALID_ARG_TYPE: The last argument must be of type function. Received type number (2)",
                [
                    "ERR_FALSY_VALUE_REJECTION",
                    "Promise was rejected with falsy value",
                    0
                ],
                true
            ],
            "inheritsValidation": [
                "ERR_INVALID_ARG_TYPE: The \"ctor\" argument must be of type function. Received null",
                "ERR_INVALID_ARG_TYPE: The \"superCtor\" argument must be of type function. Received undefined",
                "ERR_INVALID_ARG_TYPE: The \"superCtor.prototype\" property must be of type object. Received undefined",
                "hi",
                true,
                true
            ],
            "deprecateWrapsClasses": [
                true,
                true,
                true,
                "static",
                "ERR_INVALID_ARG_TYPE: The \"code\" argument must be of type string. Received type number (5)"
            ],
            "abortedValidation": [
                "ERR_INVALID_ARG_TYPE: The \"signal\" argument must be an instance of AbortSignal. Received an instance of Object",
                "ERR_INVALID_ARG_TYPE: The \"signal\" argument must be an instance of AbortSignal. Received undefined",
                "ERR_INVALID_ARG_TYPE: The \"resource\" argument must be of type object. Received type number (1)",
                "ERR_INVALID_ARG_TYPE: The \"resource\" argument must be of type object. Received null",
                true,
                "abort"
            ],
            "styleTextNode22": [
                "\u{1b}[1m\u{1b}[31ma\u{1b}[31mb\u{1b}[31mc\u{1b}[39m\u{1b}[22m",
                "\u{1b}[4mx\u{1b}[24m",
                "\u{1b}[2m\u{1b}[41m\u{1b}[9m\u{1b}[90mx\u{1b}[39m\u{1b}[29m\u{1b}[49m\u{1b}[22m",
                "x",
                "\u{1b}[31mx\u{1b}[39m",
                "x",
                "ERR_INVALID_ARG_TYPE: The \"text\" argument must be of type string. Received type number (5)",
                "ERR_INVALID_ARG_TYPE: The \"stream\" argument must be an instance of ReadableStream, WritableStream, or Stream. Received an instance of Object",
                "ERR_INVALID_ARG_TYPE: The \"options.validateStream\" property must be of type boolean. Received type number (1)",
                "ERR_INVALID_ARG_VALUE: The argument 'format' must be one of: <styles>. Received 'nope'"
            ],
            "typesBrandChecks": [
                [
                    "date:isDate",
                    "map:isMap",
                    "set:isSet",
                    "regexp:isRegExp",
                    "promise:isPromise",
                    "buffer:isArrayBuffer",
                    "view:isDataView",
                    "bytes:isUint8Array",
                    "number:isNumberObject",
                    "error:"
                ],
                [
                    false,
                    false,
                    false,
                    false,
                    false,
                    false,
                    false,
                    false,
                    false
                ],
                [
                    false,
                    false,
                    false
                ],
                [
                    true,
                    true,
                    true
                ],
                true
            ],
            "legacyHelpers": [
                true,
                false,
                {
                    "a": 1,
                    "b": 2,
                    "c": 3
                },
                {
                    "a": 1
                },
                true,
                false,
                false,
                "function"
            ]
        }),
    )
    .await;
}
