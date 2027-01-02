use serde_json::json;

const SCRIPT: &str = r##"
const fs = require('node:fs');
const stage = (name) => fs.writeFileSync('stage', name);
const chunks = async (blob) => {
  const out = [];
  for await (const chunk of blob.stream()) out.push(Buffer.from(chunk).toString());
  return out;
};
fs.writeFileSync('a.txt', 'hello');
const file = await fs.openAsBlob('a.txt');

stage('slice');
let bigint;
try { file.slice(1n); bigint = 'no error'; } catch (e) { bigint = e.name; }
const sliceIntegerConversion = [
  file.slice(Infinity).size, file.slice(0, Infinity).size, file.slice(2 ** 63).size,
  file.slice(1e300).size, file.slice(2 ** 64 + 2).size, file.slice(-3).size, bigint,
];

stage('byob');
const reader = file.stream().getReader({ mode: 'byob' });
const streamIsByteStream = [];
for (;;) {
  const { done, value } = await reader.read(new Uint8Array(2));
  streamIsByteStream.push([done, Buffer.from(value).toString(), value.byteLength]);
  if (done) break;
}

stage('bom');
fs.writeFileSync('bom.txt', Buffer.from([0xef, 0xbb, 0xbf, 0x41, 0xff]));
const textStripsBom = await (await fs.openAsBlob('bom.txt')).text();

stage('chunks');
const composedStreamKeepsParts = [
  await chunks(new Blob(['a', 'b', file, new Uint8Array([99]), '', file.slice(1, 3)])),
  await chunks(new Blob(['ab', file, 'cd']).slice(1, 8)),
];

stage('empty');
fs.writeFileSync('empty.txt', '');
const empty = await fs.openAsBlob('empty.txt');
fs.writeFileSync('empty.txt', 'changed');
let emptyFileChecksModification;
try { emptyFileChecksModification = await empty.text(); } catch (e) { emptyFileChecksModification = [e.name, e.message]; }
stage('done');

return {
  sliceIntegerConversion,
  streamIsByteStream,
  textStripsBom,
  composedStreamKeepsParts,
  emptyFileChecksModification,
};
"##;

#[tokio::test]
async fn file_backed_blob_matches_node() {
    super::check(
        SCRIPT,
        json!({
            "sliceIntegerConversion": [5, 0, 5, 5, 5, 3, "TypeError"],
            "streamIsByteStream": [[false, "he", 2], [false, "ll", 2], [false, "o", 1], [true, "", 0]],
            "textStripsBom": "A\u{fffd}",
            "composedStreamKeepsParts": [["a", "b", "hello", "c", "el"], ["b", "hello", "c"]],
            "emptyFileChecksModification": ["NotReadableError", "The blob could not be read"],
        }),
    )
    .await;
}
