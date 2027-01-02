use serde_json::json;

const SCRIPT: &str = r##"
const w = require('node:stream/web');
const err = (e) => [e.name, e.code ?? null, e.message];
const sync = (f) => { try { f(); return 'ok'; } catch (e) { return err(e); } };
const settle = (p) => p.then(() => 'ok', err);
const desired = (strategy) => { let d = null; new w.ReadableStream({ start(c) { d = c.desiredSize; } }, strategy); return d; };

const ws = new w.WritableStream({ close() { return new Promise(() => {}); } });
const writer = ws.getWriter();
writer.close();
const closingWriter = await settle(writer.close());
writer.releaseLock();
const ws2 = new w.WritableStream({ close() { return new Promise(() => {}); } });
ws2.close();
const closingStream = await settle(ws2.close());
const ws3 = new w.WritableStream();
await ws3.close();
const rs = new w.ReadableStream();
const reader = rs.getReader();
const pending = reader.read();
reader.releaseLock();
let closedController;
new w.ReadableStream({ start(c) { closedController = c; } });
closedController.close();
const invalidStateMessages = {
  locked: sync(() => { const r = new w.ReadableStream(); r.getReader(); r.getReader(); }),
  enqueueClosed: sync(() => closedController.enqueue(1)),
  releasingReader: await settle(pending),
  detachedReader: await settle(reader.read()),
  closingWriter,
  closingStream,
  closedStream: await settle(ws3.close()),
  detachedWriter: await settle(writer.write(1)),
};

const strategyHighWaterMark = {
  negative: sync(() => new w.ReadableStream({}, { highWaterMark: -1 })),
  nan: sync(() => new w.WritableStream({}, { highWaterMark: NaN })),
  byteStream: sync(() => new w.ReadableStream({ type: 'bytes' }, { highWaterMark: -3 })),
  transformReadableFirst: sync(() => new w.TransformStream({}, { highWaterMark: -1 }, { highWaterMark: -2 })),
  coercedString: desired({ highWaterMark: '5' }),
  negativeString: sync(() => new w.WritableStream({}, { highWaterMark: '-2' })),
};

const strategySize = {
  readable: sync(() => new w.ReadableStream({}, { size: 1 })),
  writable: sync(() => new w.WritableStream({}, { size: 'x' })),
  writableSizeBeforeHighWaterMark: sync(() => new w.WritableStream({}, { highWaterMark: -1, size: 1 })),
  byteStreamRejectsSize: sync(() => new w.ReadableStream({ type: 'bytes' }, { size: 1 })),
  transformReadable: sync(() => new w.TransformStream({}, {}, { size: true })),
};

const underlyingObjectValidation = {
  sourceNull: sync(() => new w.ReadableStream(null)),
  sourceNumber: sync(() => new w.ReadableStream(5)),
  sourceArray: sync(() => new w.ReadableStream([])),
  strategyNull: sync(() => new w.ReadableStream({}, null)),
  strategyNumber: sync(() => new w.WritableStream({}, 7)),
  transformerNull: sync(() => new w.TransformStream(null)),
  readableStrategy: sync(() => new w.TransformStream({}, {}, 3)),
  sourcePull: sync(() => new w.ReadableStream({ pull: 'x' })),
  sourcePullFalsy: sync(() => new w.ReadableStream({ pull: 0 })),
  byteSourceCancel: sync(() => new w.ReadableStream({ type: 'bytes', cancel: 'x' })),
  sinkAbort: sync(() => new w.WritableStream({ abort: {} })),
  transformerFlush: sync(() => new w.TransformStream({ flush: 1 })),
  strategiesBeforeTransformer: sync(() => new w.TransformStream({ transform: 1 }, { highWaterMark: -1 })),
  autoAllocateChunkSize: sync(() => new w.ReadableStream({ type: 'bytes', autoAllocateChunkSize: 0 })),
  getReaderNull: sync(() => new w.ReadableStream().getReader(null)),
  getReaderNumber: sync(() => new w.ReadableStream().getReader(5)),
};

const streamTypeValidation = {
  sourceType: sync(() => new w.ReadableStream({ type: 'foo' })),
  sourceTypeNull: sync(() => new w.ReadableStream({ type: null })),
  sourceTypeBytesObject: sync(() => new w.ReadableStream({ type: { toString() { return 'bytes'; } } }).getReader({ mode: 'byob' })),
  sinkType: sync(() => new w.WritableStream({ type: 'bytes' })),
  readableType: sync(() => new w.TransformStream({ readableType: 'bytes' })),
  writableType: sync(() => new w.TransformStream({ writableType: 'bytes' })),
};

const count = new w.CountQueuingStrategy({ highWaterMark: '3' });
const bytes = new w.ByteLengthQueuingStrategy({ highWaterMark: 16 });
const queuingStrategyInit = {
  missingInit: sync(() => new w.CountQueuingStrategy()),
  nullInit: sync(() => new w.ByteLengthQueuingStrategy(null)),
  missingHighWaterMark: sync(() => new w.CountQueuingStrategy({})),
  coerced: count.highWaterMark,
  ownKeys: Object.keys(count).concat(Object.keys(bytes)),
  sharedSize: count.size === new w.CountQueuingStrategy({ highWaterMark: 1 }).size && bytes.size === new w.ByteLengthQueuingStrategy({ highWaterMark: 1 }).size,
  sizes: [count.size.call(undefined, 'x'), bytes.size(new Uint8Array(4)), count.size.length, bytes.size.length],
  used: desired(new w.ByteLengthQueuingStrategy({ highWaterMark: 10 })),
};

const readerWriterStreamValidation = {
  readerMissing: sync(() => new w.ReadableStreamDefaultReader()),
  readerObject: sync(() => new w.ReadableStreamDefaultReader({})),
  writerMissing: sync(() => new w.WritableStreamDefaultWriter()),
  writerObject: sync(() => new w.WritableStreamDefaultWriter({ locked: false })),
};

const transformReadableHighWaterMark = {};
const readableStrategies = { emptyStrategy: {}, sizeOnly: { size() { return 1; } }, nullStrategy: null, explicit: { highWaterMark: 2 } };
for (const [key, strategy] of Object.entries(readableStrategies)) {
  new w.TransformStream({ start(c) { transformReadableHighWaterMark[key] = c.desiredSize; } }, undefined, strategy);
}
await new Promise((resolve) => setTimeout(resolve, 0));

return {
  invalidStateMessages,
  strategyHighWaterMark,
  strategySize,
  underlyingObjectValidation,
  streamTypeValidation,
  queuingStrategyInit,
  readerWriterStreamValidation,
  transformReadableHighWaterMark,
};
"##;

#[tokio::test]
async fn web_stream_constructors_strategies_and_validation_match_node() {
    super::check(
        SCRIPT,
        json!({
            "invalidStateMessages": {
                "locked": [
                    "TypeError",
                    "ERR_INVALID_STATE",
                    "Invalid state: ReadableStream is locked"
                ],
                "enqueueClosed": [
                    "TypeError",
                    "ERR_INVALID_STATE",
                    "Invalid state: Controller is already closed"
                ],
                "releasingReader": [
                    "TypeError",
                    "ERR_INVALID_STATE",
                    "Invalid state: Releasing reader"
                ],
                "detachedReader": [
                    "TypeError",
                    "ERR_INVALID_STATE",
                    "Invalid state: The reader is not attached to a stream"
                ],
                "closingWriter": [
                    "TypeError",
                    "ERR_INVALID_STATE",
                    "Invalid state: Failure to close WritableStream"
                ],
                "closingStream": [
                    "TypeError",
                    "ERR_INVALID_STATE",
                    "Invalid state: Failure closing WritableStream"
                ],
                "closedStream": [
                    "TypeError",
                    "ERR_INVALID_STATE",
                    "Invalid state: WritableStream is closed"
                ],
                "detachedWriter": [
                    "TypeError",
                    "ERR_INVALID_STATE",
                    "Invalid state: Writer is not bound to a WritableStream"
                ]
            },
            "strategyHighWaterMark": {
                "negative": [
                    "RangeError",
                    "ERR_INVALID_ARG_VALUE",
                    "The property 'strategy.highWaterMark' is invalid. Received -1"
                ],
                "nan": [
                    "RangeError",
                    "ERR_INVALID_ARG_VALUE",
                    "The property 'strategy.highWaterMark' is invalid. Received NaN"
                ],
                "byteStream": [
                    "RangeError",
                    "ERR_INVALID_ARG_VALUE",
                    "The property 'strategy.highWaterMark' is invalid. Received -3"
                ],
                "transformReadableFirst": [
                    "RangeError",
                    "ERR_INVALID_ARG_VALUE",
                    "The property 'strategy.highWaterMark' is invalid. Received -2"
                ],
                "coercedString": 5,
                "negativeString": [
                    "RangeError",
                    "ERR_INVALID_ARG_VALUE",
                    "The property 'strategy.highWaterMark' is invalid. Received -2"
                ]
            },
            "strategySize": {
                "readable": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"strategy.size\" property must be of type function. Received type number (1)"
                ],
                "writable": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"strategy.size\" property must be of type function. Received type string ('x')"
                ],
                "writableSizeBeforeHighWaterMark": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"strategy.size\" property must be of type function. Received type number (1)"
                ],
                "byteStreamRejectsSize": [
                    "RangeError",
                    "ERR_INVALID_ARG_VALUE",
                    "The property 'strategy.size' is invalid. Received 1"
                ],
                "transformReadable": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"strategy.size\" property must be of type function. Received type boolean (true)"
                ]
            },
            "underlyingObjectValidation": {
                "sourceNull": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"source\" argument must be of type object. Received null"
                ],
                "sourceNumber": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"source\" argument must be of type object. Received type number (5)"
                ],
                "sourceArray": "ok",
                "strategyNull": "ok",
                "strategyNumber": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"strategy\" argument must be of type object. Received type number (7)"
                ],
                "transformerNull": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"transformer\" argument must be of type object. Received null"
                ],
                "readableStrategy": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"readableStrategy\" argument must be of type object. Received type number (3)"
                ],
                "sourcePull": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"source.pull\" property must be of type function. Received type string ('x')"
                ],
                "sourcePullFalsy": "ok",
                "byteSourceCancel": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"source.cancel\" property must be of type function. Received type string ('x')"
                ],
                "sinkAbort": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"sink.abort\" property must be of type function. Received an instance of Object"
                ],
                "transformerFlush": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"transformer.flush\" property must be of type function. Received type number (1)"
                ],
                "strategiesBeforeTransformer": [
                    "RangeError",
                    "ERR_INVALID_ARG_VALUE",
                    "The property 'strategy.highWaterMark' is invalid. Received -1"
                ],
                "autoAllocateChunkSize": [
                    "TypeError",
                    "ERR_INVALID_ARG_VALUE",
                    "The property 'source.autoAllocateChunkSize' is invalid. Received 0"
                ],
                "getReaderNull": "ok",
                "getReaderNumber": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"options\" argument must be of type object. Received type number (5)"
                ]
            },
            "streamTypeValidation": {
                "sourceType": [
                    "TypeError",
                    "ERR_INVALID_ARG_VALUE",
                    "The property 'source.type' is invalid. Received 'foo'"
                ],
                "sourceTypeNull": [
                    "TypeError",
                    "ERR_INVALID_ARG_VALUE",
                    "The property 'source.type' is invalid. Received null"
                ],
                "sourceTypeBytesObject": "ok",
                "sinkType": [
                    "RangeError",
                    "ERR_INVALID_ARG_VALUE",
                    "The argument 'type' is invalid. Received 'bytes'"
                ],
                "readableType": [
                    "RangeError",
                    "ERR_INVALID_ARG_VALUE",
                    "The property 'transformer.readableType' is invalid. Received 'bytes'"
                ],
                "writableType": [
                    "RangeError",
                    "ERR_INVALID_ARG_VALUE",
                    "The property 'transformer.writableType' is invalid. Received 'bytes'"
                ]
            },
            "queuingStrategyInit": {
                "missingInit": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"init\" argument must be of type object. Received undefined"
                ],
                "nullInit": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"init\" argument must be of type object. Received null"
                ],
                "missingHighWaterMark": [
                    "TypeError",
                    "ERR_MISSING_OPTION",
                    "init.highWaterMark is required"
                ],
                "coerced": 3,
                "ownKeys": [],
                "sharedSize": true,
                "sizes": [
                    1,
                    4,
                    0,
                    1
                ],
                "used": 10
            },
            "readerWriterStreamValidation": {
                "readerMissing": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"stream\" argument must be an instance of ReadableStream. Received undefined"
                ],
                "readerObject": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"stream\" argument must be an instance of ReadableStream. Received an instance of Object"
                ],
                "writerMissing": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"stream\" argument must be an instance of WritableStream. Received undefined"
                ],
                "writerObject": [
                    "TypeError",
                    "ERR_INVALID_ARG_TYPE",
                    "The \"stream\" argument must be an instance of WritableStream. Received an instance of Object"
                ]
            },
            "transformReadableHighWaterMark": {
                "emptyStrategy": 0,
                "sizeOnly": 0,
                "nullStrategy": 0,
                "explicit": 2
            }
        }),
    )
    .await;
}
