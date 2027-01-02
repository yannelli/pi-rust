use serde_json::json;

const SCRIPT: &str = r##"
const fs = require('node:fs');
const { Readable, Writable, Duplex, Transform } = require('node:stream');
const consumers = require('node:stream/consumers');
const tick = () => new Promise(resolve => setImmediate(resolve));
const failure = fn => { try { fn(); return null; } catch (e) { return [e.name, e.code, e.message]; } };

fs.writeFileSync('stage', 'hwm');
const grow = new Readable({ highWaterMark: 4, read() { this.push('abc'); } });
const readAboveHighWaterMark = [grow.read(10), grow.readableHighWaterMark];
await tick();
readAboveHighWaterMark.push(String(grow.read(10)), failure(() => grow.read(2 ** 31)));
grow.destroy();

fs.writeFileSync('stage', 'empty');
const empty = new Readable({ read() {} });
const sizes = [];
empty.on('data', chunk => sizes.push(chunk.length));
await tick();
const pushEmptyChunks = [empty.push(''), empty.push(Buffer.alloc(0)), empty.push(undefined), empty.push(new Uint8Array(0)), empty.push('ab')];
empty.push(null);
pushEmptyChunks.push(empty.push(''), empty.push(undefined));
await tick();
pushEmptyChunks.push(sizes, empty.errored);

fs.writeFileSync('stage', 'construct');
class Constructed extends Readable {
  _construct(cb) { this.order = ['construct']; cb(); }
  _read() { this.order.push('read'); this.push('k'); this.push(null); }
}
const built = new Constructed();
const subclassConstruct = [built.order ?? null];
await tick();
subclassConstruct.push(String(built.read()), built.order);
for (const Base of [Writable, Duplex, Transform]) {
  const calls = [];
  class Sink extends Base {
    _construct(done) { calls.push('init'); done(); }
    _write(chunk, enc, done) { calls.push('write'); done(); }
  }
  const sink = new Sink();
  await new Promise(resolve => sink.write('x', resolve));
  subclassConstruct.push(calls);
  sink.destroy();
}

fs.writeFileSync('stage', 'unshift');
const ended = new Readable({ read() {}, autoDestroy: false });
ended.push('a');
ended.push(null);
ended.resume();
await new Promise(resolve => ended.on('end', resolve));
const unshiftErrors = [];
ended.on('error', e => unshiftErrors.push([e.code, e.message]));
const unshiftAfterEnd = [ended.unshift('z'), ended.unshift(''), ended.readableLength];
await tick();
unshiftAfterEnd.push(unshiftErrors);

fs.writeFileSync('stage', 'dispose');
const open = new Readable({ read() {} });
open.push('x');
await open[Symbol.asyncDispose]();
const done = Readable.from(['a']);
done.resume();
await new Promise(resolve => done.on('end', resolve));
await done[Symbol.asyncDispose]();
const gone = new Readable({ read() {} });
gone.destroy();
const asyncDisposeAborts = [open.destroyed, open.errored?.name, open.readableAborted, done.errored,
  await gone[Symbol.asyncDispose]().then(() => 'resolved', e => e.code)];

fs.writeFileSync('stage', 'rejection');
const capture = new Readable({ read() {}, captureRejections: true });
const captured = [];
capture.on('error', e => captured.push(e.message));
capture.on('data', async () => { throw new Error('boom'); });
capture.push('x');
await new Promise(resolve => capture.once('error', resolve));
const captureRejectionsDestroy = [capture.destroyed, capture.errored?.message ?? null, captured];
const sink = new Writable({ captureRejections: true });
sink.on('job', async () => { throw new Error('failed'); });
const failed = new Promise(resolve => sink.once('error', resolve));
sink.emit('job');
captureRejectionsDestroy.push((await failed).message, sink.destroyed);

fs.writeFileSync('stage', 'disturbed');
const web = new ReadableStream({ start(c) { c.enqueue('a'); c.close(); } });
const isDisturbed = [Readable.isDisturbed(web)];
await web.getReader().read();
const drained = Readable.from([]);
drained.resume();
await new Promise(resolve => drained.on('end', resolve));
await tick();
isDisturbed.push(Readable.isDisturbed(web), Readable.isDisturbed(null), drained.destroyed, Readable.isDisturbed(drained));

fs.writeFileSync('stage', 'consumers');
const bytes = () => new TextEncoder().encode('hi').buffer;
const consumersAcceptBlobParts = [
  String(await consumers.buffer(Readable.from([bytes(), 'x', 1]))),
  (await consumers.arrayBuffer(Readable.from([bytes()]))).byteLength,
  await (await consumers.blob(Readable.from([bytes(), {}]))).text(),
  Object.keys(consumers),
];

fs.writeFileSync('stage', 'done');
return { readAboveHighWaterMark, pushEmptyChunks, subclassConstruct, unshiftAfterEnd, asyncDisposeAborts,
  captureRejectionsDestroy, isDisturbed, consumersAcceptBlobParts };
"##;

#[tokio::test]
async fn readable_and_consumers_match_node() {
    super::check(
        SCRIPT,
        json!({
            "readAboveHighWaterMark": [null, 16, "abcabcabca", [
                "RangeError",
                "ERR_OUT_OF_RANGE",
                "The value of \"size\" is out of range. It must be <= 1GiB. Received 2147483648"
            ]],
            "pushEmptyChunks": [true, true, true, true, true, false, false, [2], null],
            "subclassConstruct": [null, "k", ["construct", "read"], ["init", "write"], ["init", "write"], ["init", "write"]],
            "unshiftAfterEnd": [false, false, 0, [[
                "ERR_STREAM_UNSHIFT_AFTER_END_EVENT",
                "stream.unshift() after end event"
            ]]],
            "asyncDisposeAborts": [true, "AbortError", true, null, "ERR_STREAM_PREMATURE_CLOSE"],
            "captureRejectionsDestroy": [true, "boom", ["boom"], "failed", true],
            "isDisturbed": [false, true, false, true, false],
            "consumersAcceptBlobParts": [
                "hix1",
                2,
                "hi[object Object]",
                ["arrayBuffer", "blob", "buffer", "text", "json"]
            ]
        }),
    )
    .await;
}
