//! Structured cloning of buffer views in worker messages and in the local runtime.

use crate::common::*;
use serde_json::json;

#[tokio::test]
async fn cloned_views_keep_their_buffer_and_length_mode() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs(
        &runtime,
        &root,
        r#"
const { MessageChannel, receiveMessageOnPort } = require("worker_threads");
const out = [];
for (const BufferType of [SharedArrayBuffer, ArrayBuffer]) {
  for (const move of BufferType === ArrayBuffer ? [false, true] : [false]) {
    for (const local of [true, false]) {
      const buffer = new BufferType(4, { maxByteLength: 12 });
      const tracking = new Uint16Array(buffer, 2);
      const fixed = new Uint16Array(buffer, 2, 1);
      const data = new DataView(buffer, 1);
      const message = { buffer, tracking, fixed, data, again: tracking };
      const transfer = move ? [buffer] : [];
      let copy;
      if (local) copy = structuredClone(message, { transfer });
      else {
        const { port1, port2 } = new MessageChannel();
        port1.postMessage(message, transfer);
        copy = receiveMessageOnPort(port2).message;
        port1.close();
        port2.close();
      }
      const sizes = () => [copy.tracking.length, copy.fixed.length, copy.data.byteLength];
      const same = [copy.tracking, copy.fixed, copy.data].every((view) => view.buffer === copy.buffer);
      const before = sizes();
      if (BufferType === SharedArrayBuffer) buffer.grow(10);
      else copy.buffer.resize(10);
      out.push([same, copy.again === copy.tracking, copy.buffer.maxByteLength, buffer.detached ?? false, before, sizes()]);
    }
  }
}
return out;
"#,
    )
    .await;
    // Node 22.22.2.
    let copied = json!([true, true, 12, false, [1, 1, 3], [4, 1, 9]]);
    let moved = json!([true, true, 12, true, [1, 1, 3], [4, 1, 9]]);
    assert_eq!(actual, json!([copied, copied, copied, copied, moved, moved]));
}

#[tokio::test]
async fn serialized_view_flags_match_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs(
        &runtime,
        &root,
        r#"
const { Serializer } = require("node:v8");
return [new ArrayBuffer(4), new ArrayBuffer(4, { maxByteLength: 12 })].map((b) => {
  const serializer = new Serializer();
  serializer.writeHeader();
  serializer.writeValue([b, new Uint16Array(b, 2), new Uint16Array(b, 2, 1), new DataView(b, 1)]);
  return serializer.releaseBuffer().toString("hex");
});
"#,
    )
    .await;
    // Node 22.22.2.
    assert_eq!(
        actual,
        json!([
            "ff0f41044204000000005e0156570202005e0156570202005e01563f010300240004",
            "ff0f41047e040c000000005e0156570200035e0156570202025e01563f010003240004"
        ])
    );
}
