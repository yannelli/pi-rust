use serde_json::json;

const SCRIPT: &str = r##"
const { Buffer } = require('node:buffer');
const { StringDecoder } = require('node:string_decoder');
function result(fn) {
  try { return fn(); } catch (error) { return error.code || error.name; }
}
const raw = Uint8Array.of(10, 20, 30, 40).buffer;
const window = new DataView(raw, 1, 2);
const overlap = Buffer.from('abcdefg');
overlap.fill(overlap.subarray(0, 2), 1);
const written = Buffer.alloc(6, 255);
const search = Buffer.from('ababa');
const utf16 = new StringDecoder('ucs2');
const utf8 = new StringDecoder();
const b64 = new StringDecoder('base64');
utf8.write(Buffer.from([0xe2]));
b64.write(Buffer.from('x'));
return {
  arrayBufferBounds: [Buffer.from(raw, NaN).toString('hex'), Buffer.from(raw, 1.5).length,
    result(() => Buffer.from(raw, 1, -1).length), result(() => Buffer.from(raw, 2, 3).length)],
  arrayLikeConversion: [result(() => Buffer.from(window).length), result(() => Buffer.from({length: '3'}).length),
    Buffer.from({length: 1, 0: 65, [Symbol.toPrimitive]: () => 'other'}).toString()],
  byteLengthEstimates: [Buffer.byteLength('aaZZ11', 'hex'), Buffer.byteLength(' YWJj ', 'base64'),
    Buffer.byteLength('a@b==', 'base64url'), result(() => Buffer.byteLength('é', 'unknown'))],
  utf16Write: [written.write('AB', 1, 3, 'ucs-2'), written.write('C', 5, 'utf16le'), written.toString('hex')],
  fillViewBytes: [Buffer.alloc(5, window).toString('hex'), overlap.toString()],
  searchOffsets: [search.indexOf('a', 1.5), search.lastIndexOf('a', NaN),
    search.lastIndexOf('', -9), search.includes('b', -2.8)],
  utf16Chunks: [utf16.write(Buffer.from('41003dd8', 'hex')), utf16.write(Buffer.from([0])),
    utf16.write(Buffer.from([0xde])), utf16.write(Buffer.from('3dd8', 'hex')), utf16.end().charCodeAt(0) || 0],
  decoderTextReset: [utf8.text(Buffer.from('abc'), 1), utf8.end(), b64.text(Buffer.from('abcd'), 1), b64.end()]
};
"##;

#[tokio::test]
async fn buffer_and_incremental_decoding_match_node_22() {
    super::check(
        SCRIPT,
        json!({
            "arrayBufferBounds": ["0a141e28", 3, 0, "ERR_BUFFER_OUT_OF_BOUNDS"],
            "arrayLikeConversion": [0, 0, "A"],
            "byteLengthEstimates": [3, 4, 2, 2],
            "utf16Write": [2, 0, "ff4100ffffff"],
            "fillViewBytes": ["141e141e14", "aababab"],
            "searchOffsets": [2, 4, 0, true],
            "utf16Chunks": ["A", "", "😀", "", 55357],
            "decoderTextReset": ["bc", "", "YmNk", ""]
        }),
    )
    .await;
}
