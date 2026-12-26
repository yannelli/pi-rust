//! fs.openAsBlob: a Blob that reads its file lazily and fails once the file changed.

use crate::common;

use common::*;
use serde_json::json;

#[tokio::test]
async fn cloned_blob_slices_stay_lazy_and_memory_parts_are_immutable() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const fs = require("fs");
const path = require("path");
const stage = (step) => fs.appendFileSync(path.join(__dirname, "stage"), step + "\n");
const { MessageChannel, receiveMessageOnPort } = require("worker_threads");
const file = path.join(__dirname, "parts.txt");
fs.writeFileSync(file, "hello world");
const original = await fs.openAsBlob(file);
const bytes = new Uint8Array([97, 98]);
const slice = original.slice(0, 5, "Text/Plain");
const mixed = new Blob([bytes, slice]);
bytes[0] = 89;
const message = [slice, mixed, slice, new File(["abc"], "letter")];
const { port1, port2 } = new MessageChannel();
port1.postMessage(message);
const copies = [structuredClone(message), receiveMessageOnPort(port2).message];
port1.close();
port2.close();
stage("read copies");
const out = [await mixed.text()];
for (const [first, second, again, memory] of copies) {
  out.push([first === again, first.type, await first.text(), await second.text(), memory.constructor.name, await memory.text()]);
}
stage("remove file");
fs.unlinkSync(file);
for (const [first] of copies) {
  try { await first.text(); } catch (error) { out.push(error.name); }
}
return out;
"#,
        30,
    )
    .await;
    // Node 22.22.2.
    let copy = json!([true, "text/plain", "hello", "abhello", "Blob", "abc"]);
    assert_eq!(actual, json!(["abhello", copy, copy, "NotReadableError", "NotReadableError"]));
}

#[tokio::test]
async fn open_as_blob_reads_lazily_like_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    // Expected output from Node 22.22.2.
    let actual = run_cjs_within(
        &runtime,
        &root,
        r#"
const fs = require("fs");
const path = require("path");
const stage = (step) => require("fs").appendFileSync(require("path").join(__dirname, "stage"), step + "\n");
stage("read file");
const file = path.join(__dirname, "blob.txt");
fs.writeFileSync(file, "hello world");
// Explicit times: a rewrite within one tick of a coarse file system clock keeps the mtime.
fs.utimesSync(file, 1, 1.25);
const out = [];
const settle = (label, promise) => promise.then(
  (value) => out.push([label, "ok", typeof value === "string" ? value : value instanceof ArrayBuffer ? value.byteLength : String(value)]),
  (error) => out.push([label, "err", error.name, error.code, error.message, error.constructor.name]),
);
const blob = await fs.openAsBlob(file, { type: "Text/Plain" });
out.push(["blob", blob.size, blob.type, Object.prototype.toString.call(blob), blob instanceof Blob]);
await settle("text", blob.text());
const tail = blob.slice(6);
const middle = blob.slice(1, -3, "X/Y");
out.push(["slices", tail.size, middle.size, middle.type]);
await settle("tail", tail.text());
await settle("middle", middle.text());
await settle("nested", blob.slice(2, 9).slice(1, -1).text());
const mixed = new Blob(["<", blob.slice(0, 5), new Uint8Array([33]), blob.slice(6), ">"]);
out.push(["mixed", mixed.size]);
await settle("mixed text", mixed.text());
stage("read mixed stream");
const reader = mixed.stream().getReader();
const chunks = [];
for (;;) {
  const { done, value } = await reader.read();
  if (done) break;
  chunks.push(Buffer.from(value).toString());
}
out.push(["mixed chunks", chunks]);
stage("modify file");
fs.writeFileSync(file, "HELLO WORLD");
fs.utimesSync(file, 1, 1.5);
await settle("changed text", blob.text());
await settle("changed slice", tail.text());
await settle("changed mixed", mixed.arrayBuffer());
await settle("changed bytes", blob.bytes());
await settle("changed stream", blob.stream().getReader().read());
const fresh = await fs.openAsBlob(file);
await settle("fresh", fresh.text());
fs.unlinkSync(file);
await settle("deleted", fresh.text());
try {
  fs.openAsBlob(path.join(__dirname, "missing"));
} catch (error) {
  out.push(["missing", error.name, error.code, error.message]);
}
try {
  fs.openAsBlob(file, "x");
} catch (error) {
  out.push(["options", error.code, error.message]);
}
stage("read large file");
const big = path.join(__dirname, "big.bin");
fs.writeFileSync(big, Buffer.alloc(150000, 7));
const sizes = [];
const bigReader = (await fs.openAsBlob(big)).stream().getReader();
for (;;) {
  const { done, value } = await bigReader.read();
  if (done) break;
  sizes.push(value.byteLength);
}
out.push(["chunk sizes", sizes]);
try {
  structuredClone(await fs.openAsBlob(big));
} catch (error) {
  out.push(["clone", error.name, error.code, error.message]);
}
return out;
"#,
        30,
    )
    .await;
    assert_eq!(
        actual,
        json!([
            ["blob", 11, "Text/Plain", "[object Blob]", true],
            ["text", "ok", "hello world"],
            ["slices", 5, 7, "x/y"],
            ["tail", "ok", "world"],
            ["middle", "ok", "ello wo"],
            ["nested", "ok", "lo wo"],
            ["mixed", 13],
            ["mixed text", "ok", "<hello!world>"],
            ["mixed chunks", ["<", "hello", "!", "world", ">"]],
            ["changed text", "err", "NotReadableError", 0, "The blob could not be read", "DOMException"],
            ["changed slice", "err", "NotReadableError", 0, "The blob could not be read", "DOMException"],
            ["changed mixed", "err", "NotReadableError", 0, "The blob could not be read", "DOMException"],
            ["changed bytes", "err", "NotReadableError", 0, "The blob could not be read", "DOMException"],
            ["changed stream", "err", "NotReadableError", 0, "The blob could not be read", "DOMException"],
            ["fresh", "ok", "HELLO WORLD"],
            ["deleted", "err", "NotReadableError", 0, "The blob could not be read", "DOMException"],
            ["missing", "TypeError", "ERR_INVALID_ARG_VALUE", "Unable to open file as blob"],
            [
                "options",
                "ERR_INVALID_ARG_TYPE",
                "The \"options\" argument must be of type object. Received type string ('x')"
            ],
            ["chunk sizes", [65536, 65536, 18928]],
            ["clone", "TypeError", "ERR_INVALID_STATE", "Invalid state: File-backed Blobs are not cloneable"]
        ])
    );
}
