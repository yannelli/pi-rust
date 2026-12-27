const { Resolver } = require("node:dns/promises");
const { start } = require("./dns_server.cjs");
const raws = {
  "one.test": () => Buffer.from([7]),
  "badother.test": (q) => Buffer.from([(q.id + 1) >> 8 & 255, (q.id + 1) & 255, 0x81, 0x80, 0, 1, 0, 0, 0, 0, 0, 0, 5]),
  "badsame.test": (q) => Buffer.from([q.id >> 8, q.id & 255, 0x81, 0x80, 0, 1, 0, 0, 0, 0, 0, 0, 5]),
  "header.test": (q) => Buffer.from([(q.id + 1) >> 8 & 255, (q.id + 1) & 255, 0x81, 0x80, 0, 0, 0, 0, 0, 0, 0, 0]),
};
const server = await start((query) => raws[query.name] ? { raw: raws[query.name] } : { answers: [["@", "A", 60, "192.0.2.17"]] });
try {
  const out = {};
  for (const name of Object.keys(raws)) {
    const r = new Resolver({ tries: 2, timeout: 300 });
    r.setServers([server.address]);
    const before = server.log.length;
    out[name] = [await r.resolve4(name).catch((error) => error.code), server.log.slice(before).filter((e) => e.type).map((e) => e.transport || "udp").length];
  }
  return out;
} finally { await server.close(); }
