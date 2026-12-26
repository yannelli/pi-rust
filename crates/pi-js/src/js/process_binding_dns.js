// process.binding('cares_wrap'): Node's cares_wrap.cc helpers and the getaddrinfo and getnameinfo
// requests dns.lookup and dns.lookupService run on.
const lookups = require("internal/dns_lookup");
const nativeDns = native.dns;

// ares_strerror, indexed by c-ares status code.
const ARES_ERRORS = ["Successful completion", "DNS server returned answer with no data",
  "DNS server claims query was misformatted", "DNS server returned general failure", "Domain name not found",
  "DNS server does not implement requested operation", "DNS server refused query", "Misformatted DNS query",
  "Misformatted domain name", "Unsupported address family", "Misformatted DNS reply", "Could not contact DNS servers",
  "Timeout while contacting DNS servers", "End of file", "Error reading file", "Out of memory",
  "Channel is being destroyed", "Misformatted string", "Illegal flags specified", "Given hostname is not numeric",
  "Illegal hints flags specified", "c-ares library initialization not yet performed", "Error loading iphlpapi.dll",
  "Could not find GetNetworkParams function", "DNS query cancelled", "Invalid service name or number"];

function named(name, fn) {
  return () => Object.defineProperty(fn, "name", { value: name });
}

const AF = { linux: 10, android: 10, darwin: 30, win32: 23 };

module.exports = {
  getaddrinfo: () => lookups.getaddrinfo,
  getnameinfo: () => lookups.getnameinfo,
  canonicalizeIP: named("canonicalizeIP", (ip) => nativeDns.canonicalIp(`${ip}`) ?? undefined),
  convertIpv6StringToBuffer: named("convertIpv6StringToBuffer", (ip) => {
    const bytes = nativeDns.ipv6Bytes(`${ip}`);
    if (!bytes) throw new Error("Invalid IPv6 address");
    return require("buffer").Buffer.from(bytes);
  }),
  strerror: named("strerror", (code) => ARES_ERRORS[code] ?? "unknown"),
  AF_INET: () => 2,
  AF_INET6: () => AF[process.platform] ?? 28,
  AF_UNSPEC: () => 0,
  AI_ADDRCONFIG: () => lookups.AI_ADDRCONFIG,
  AI_ALL: () => lookups.AI_ALL,
  AI_V4MAPPED: () => lookups.AI_V4MAPPED,
  DNS_ORDER_VERBATIM: () => lookups.DNS_ORDER_VERBATIM,
  DNS_ORDER_IPV4_FIRST: () => lookups.DNS_ORDER_IPV4_FIRST,
  DNS_ORDER_IPV6_FIRST: () => lookups.DNS_ORDER_IPV6_FIRST,
  GetAddrInfoReqWrap: () => lookups.GetAddrInfoReqWrap,
  GetNameInfoReqWrap: () => lookups.GetNameInfoReqWrap,
};
