const names = ["async_wrap", "buffer", "cares_wrap", "config", "constants", "contextify", "crypto", "fs", "fs_event_wrap",
  "http_parser", "icu", "inspector", "js_stream", "natives", "os", "pipe_wrap", "process_wrap", "signal_wrap", "spawn_sync",
  "stream_wrap", "tcp_wrap", "tls_wrap", "tty_wrap", "udp_wrap", "url", "util", "uv", "v8", "zlib", "nope", "builtins",
  "timers", "toString", "__proto__", "constructor", "internal/errors"];
const warnings = [];
process.on("warning", (warning) => warnings.push([warning.name, warning.code, warning.message]));
const shape = (binding) => {
  const proto = Object.getPrototypeOf(binding);
  return {
    proto: proto === null ? "null" : proto === Object.prototype ? "Object" : Object.getOwnPropertyNames(proto).join(","),
    keys: Object.getOwnPropertyNames(binding).map((key) => {
      const descriptor = Object.getOwnPropertyDescriptor(binding, key);
      return `${key}:${descriptor.get ? "getter" : typeof descriptor.value}${descriptor.enumerable ? "" : "(ne)"}`;
    }),
  };
};
const bindings = [];
for (const name of names) {
  try {
    const binding = process.binding(name);
    bindings.push([name, { ...shape(binding), same: process.binding(name) === binding }]);
  } catch (error) {
    bindings.push([name, { error: [error.name, error.message, error.code] }]);
  }
}
const coerced = [];
for (const name of [{ toString: () => "os" }, Symbol("s"), 1]) {
  try { coerced.push(Object.keys(process.binding(name)).length > 0); } catch (error) { coerced.push(error.message); }
}
const natives = process.binding("natives");
const util = process.binding("util");
const uv = process.binding("uv");
const constants = process.binding("constants");
const map = uv.getErrorMap();
const values = {
  natives: [natives === process.binding("natives"), "configs" in natives, natives.configs, typeof natives.fs,
  ],
  util: [util === process.binding("util"), util.isDate(new Date()), util.isPromise(Promise.resolve()),
    util.isNativeError(new TypeError("x"))],
  uv: [uv.UV_ENOENT, uv.UV_EOF, uv.UV_UNKNOWN, uv.UV_EAI_NONAME, uv.errname(uv.UV_ENOENT), uv.errname(-4095), uv.errname(-9999),
    map.get(uv.UV_ENOENT), map.size === Object.keys(uv).filter((key) => key.startsWith("UV_")).length,
    uv.getErrorMessage(uv.UV_EACCES), uv.getErrorMessage(-99999)],
  constants: [Object.keys(constants), Object.getPrototypeOf(constants.os), constants.os.signals.SIGINT,
    constants.fs.O_RDONLY, constants.trace.TRACE_EVENT_PHASE_BEGIN, constants.trace.TRACE_EVENT_PHASE_LINK_IDS,
    constants.internal, constants.zlib.Z_OK, constants.crypto.RSA_PKCS1_PADDING],
  config: Object.entries(process.binding("config")).map(([key, value]) => [key, typeof value]),
  tcp: process.binding("tcp_wrap").constants,
  pipe: process.binding("pipe_wrap").constants,
  udp: process.binding("udp_wrap").constants,
  http: [process.binding("http_parser").methods.length, process.binding("http_parser").allMethods.slice(-3)],
  url: [process.binding("url").domainToASCII("bücher.example"), process.binding("url").domainToUnicode("xn--bcher-kva.example"),
    process.binding("url").canParse("http://a"), process.binding("url").canParse("/x", "http://a"),
    process.binding("url").canParse("/x")],
  cares: [process.binding("cares_wrap").AI_ADDRCONFIG, process.binding("cares_wrap").AI_V4MAPPED,
    process.binding("cares_wrap").DNS_ORDER_IPV6_FIRST, process.binding("cares_wrap").canonicalizeIP("::ffff:127.0.0.1"),
    process.binding("cares_wrap").canonicalizeIP("1.2.3"), process.binding("cares_wrap").strerror(-3008)],
  tty: [typeof process.binding("tty_wrap").isTTY(0)],
  zlib: process.binding("zlib").crc32("hello", 0),
};
await new Promise((resolve) => setImmediate(resolve));
return { bindings, coerced, values, warnings };
