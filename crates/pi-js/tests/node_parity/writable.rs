use serde_json::json;

const SCRIPT: &str = r##"
const stream = require('node:stream');
const { Writable, Readable, Transform, PassThrough, finished } = stream;
function failure(fn) {
  try { fn(); return null; }
  catch (e) { return [e.name, e.code, e.message]; }
}

const writePressure = [0, 1].map(highWaterMark => {
  let release;
  const sink = new Writable({ highWaterMark, write(chunk, encoding, cb) {
    if (String(chunk) === 'now') cb(); else release = cb;
  }});
  const result = [sink.write('now'), sink.writableNeedDrain, sink.write('later'), sink.writableNeedDrain];
  sink.on('drain', () => result.push('drain'));
  release();
  sink.end();
  return result;
});

const batch = new Writable({ decodeStrings: false, writev(entries, cb) { cb(); } });
const callback = () => {};
batch.cork();
batch.write('ab', 'latin1', callback);
batch.write(Buffer.from('cd'));
const snapshot = batch.writableBuffer;
const bufferedWrites = snapshot.map(entry => [String(entry.chunk), entry.encoding ?? null, entry.callback === callback]);
snapshot.pop();
bufferedWrites.push(batch.writableBuffer.length);
batch.end();

const defaultEncoding = ['invalid', '', null, 'UTF-8'].map(value =>
  failure(() => new Writable({ defaultEncoding: value }).destroy()));

const source = new Writable({ autoDestroy: false });
const destination = new Writable();
const writablePipe = [];
source.on('error', e => writablePipe.push([e.code, e.message]));
source.pipe(destination);
writablePipe.push(source.listenerCount('data'), PassThrough.prototype.pipe === Readable.prototype.pipe);
source.destroy();
destination.destroy();

const transformWatermarks = [
  { readableHighWaterMark: 0 }, { highWaterMark: 0, writableHighWaterMark: 5 },
  { highWaterMark: 3, readableHighWaterMark: 0 },
].map(options => {
  const t = new Transform(options);
  const marks = [t.readableHighWaterMark, t.writableHighWaterMark];
  t.destroy();
  return marks;
});

const modes = s => [stream.isReadable(s), stream.isWritable(s)];
const duplex = new PassThrough();
const streamDirections = [null, {}, { readable: true, writable: true }, source, new Readable(), duplex,
  new ReadableStream(), new WritableStream()].map(modes);
duplex.destroy();
streamDirections.push(modes(duplex));

const initial = stream.getDefaultHighWaterMark(true);
const defaultWatermark = [-1, 1.5, '2'].map(value => failure(() => stream.setDefaultHighWaterMark(true, value)));
defaultWatermark.push(stream.getDefaultHighWaterMark(true) === initial);
stream.setDefaultHighWaterMark(true, initial);

const controller = new AbortController();
const pending = new Writable();
const finishedAbort = [];
finished(pending, { signal: controller.signal }, function (e) {
  finishedAbort.push(e.name, e.code, e.cause, this === pending, pending.listenerCount('finish'), pending.destroyed);
});
controller.abort('stop');
pending.destroy();
return { writePressure, bufferedWrites, defaultEncoding, writablePipe, transformWatermarks,
  streamDirections, defaultWatermark, finishedAbort };
"##;

#[tokio::test]
async fn writable_and_stream_utilities_match_node() {
    super::check(SCRIPT, json!({
        "writePressure": [[true, false, false, true, "drain"], [true, false, false, true, "drain"]],
        "bufferedWrites": [["ab", "latin1", true], ["cd", "buffer", false], 2],
        "defaultEncoding": [
            ["TypeError", "ERR_UNKNOWN_ENCODING", "Unknown encoding: invalid"],
            ["TypeError", "ERR_UNKNOWN_ENCODING", "Unknown encoding: "], null, null
        ],
        "writablePipe": [["ERR_STREAM_CANNOT_PIPE", "Cannot pipe, not readable"], 0, true],
        "transformWatermarks": [[0, 0], [0, 5], [3, 3]],
        "streamDirections": [[null, null], [null, null], [false, false], [null, false], [true, null],
            [true, true], [true, null], [null, true], [false, false]],
        "defaultWatermark": [
            ["RangeError", "ERR_OUT_OF_RANGE", "The value of \"value\" is out of range. It must be >= 0 && <= 9007199254740991. Received -1"],
            ["RangeError", "ERR_OUT_OF_RANGE", "The value of \"value\" is out of range. It must be an integer. Received 1.5"],
            ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"value\" argument must be of type number. Received type string ('2')"], true
        ],
        "finishedAbort": ["AbortError", "ABORT_ERR", "stop", true, 0, false]
    })).await;
}
