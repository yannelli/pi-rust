// node:stream/consumers: collect a Node, web, or async-iterable stream.
const { Buffer } = require("buffer");

// Like Node, collect chunks into a Blob, so any Blob part (ArrayBuffer, string, object) works.
async function blob(stream) {
  const chunks = [];
  const resume = internal.captureForAwait();
  for await (const chunk of stream) {
    resume?.();
    chunks.push(chunk);
  }
  return new Blob(chunks);
}

async function arrayBuffer(stream) {
  const result = await blob(stream);
  return result.arrayBuffer();
}

async function buffer(stream) {
  return Buffer.from(await arrayBuffer(stream));
}

async function text(stream) {
  const decoder = new TextDecoder();
  let result = "";
  const resume = internal.captureForAwait();
  for await (const chunk of stream) {
    resume?.();
    result += typeof chunk === "string" ? chunk : decoder.decode(chunk, { stream: true });
  }
  return result + decoder.decode();
}

module.exports = {
  arrayBuffer,
  blob,
  buffer,
  text,
  json: async (stream) => JSON.parse(await text(stream)),
};
