const { Resolver } = require("node:dns/promises");
const { start } = require("./dns_server.cjs");
const answer = (query) => {
  if (query.name === "noqr.test") {
    return { raw: (q) => { const reply = Buffer.from([q.id >> 8, q.id & 255, 0x01, 0x80, 0, 1, 0, 1, 0, 0, 0, 0]); return Buffer.concat([reply, q.question, Buffer.from([0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 192, 0, 2, 18])]); } };
  }
  if (query.name === "wrongid.test") {
    return { raw: (q) => { const id = (q.id + 1) & 0xffff; const reply = Buffer.from([id >> 8, id & 255, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0]); return Buffer.concat([reply, q.question, Buffer.from([0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 192, 0, 2, 19])]); } };
  }
  if (query.type === "A") return { answers: [["@", "A", 60, "192.0.2.17"]] };
  if (query.type === "AAAA") return { answers: [["@", "AAAA", 60, "2001:db8::17"]] };
  if (query.type === "PTR") return { answers: [["@", "PTR", 60, "from-dns.test"]] };
  return { answers: [] };
};
const server = await start(answer);
try {
  const r = new Resolver({ tries: 1, timeout: 500 });
  r.setServers([server.address]);
  const result = (p) => p.catch((error) => error.code);
  const out = {};
  const seen = () => server.log.filter((entry) => entry.type).map((entry) => `${entry.type} ${JSON.stringify(entry.name)}`);
  out.localhost = [await result(r.resolve4("api.LOCALHOST.", { ttl: true })), await result(r.resolve6("localhost")), await result(r.resolveMx("localhost"))];
  out.loopbackPtr = [await result(r.resolvePtr("12.0.0.127.in-addr.arpa")), await result(r.resolvePtr("1.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.ip6.arpa"))];
  out.reserved = [await result(r.resolve4("onion")), await result(r.resolve4("host.onion")), await result(r.resolve4(String.raw`host.\111nion`)), await result(r.resolve4("host.invalid"))];
  out.idna = [await result(r.resolve4("\uFFFD")), await result(r.resolve4("a\u200db.test")), await result(r.resolve4("xn--a.test")), await result(r.resolve4("M\u00dcNCHEN.test"))];
  out.reverse = [await result(r.reverse("127.0.0.2")), await result(r.reverse("10.9.8.7"))];
  out.noqr = await result(r.resolve4("noqr.test"));
  out.wrongid = await result(r.resolve4("wrongid.test"));
  out.queries = seen();
  r.setServers([]);
  out.noServers = [await result(r.resolve4("localhost")), await result(r.resolve4("ordinary.test")), r.getServers()];
  return out;
} finally { await server.close(); }
