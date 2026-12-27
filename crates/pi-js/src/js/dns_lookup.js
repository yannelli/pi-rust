// dns.lookup and dns.lookupService as lib/dns.js and lib/internal/dns/promises.js run them, over
// cares_wrap's getaddrinfo and getnameinfo.
const { codeError, describe, errnoOf, getSystemErrorName, invalidArgType, invalidArgValue, validate } = require("internal/errors");
const { isIP } = require("internal/net_address");
const nativeDns = native.dns;

const linux = internal.config.platform === "linux";
const AI_ADDRCONFIG = linux ? 32 : 1024;
const AI_V4MAPPED = linux ? 8 : 2048;
const AI_ALL = linux ? 16 : 256;
const DNS_ORDER_VERBATIM = 0;
const DNS_ORDER_IPV4_FIRST = 1;
const DNS_ORDER_IPV6_FIRST = 2;
const UV_EAI_NODATA = -3007;
const UV_EAI_NONAME = -3008;
const VALID_FAMILIES = [0, 4, 6];
const VALID_ORDERS = ["verbatim", "ipv4first", "ipv6first"];
let dnsOrder = "verbatim";
let invalidHostnameWarned = false;

function oneOf(value, name, allowed) {
  if (allowed.includes(value)) return;
  const list = allowed.map((item) => (typeof item === "string" ? `'${item}'` : String(item))).join(", ");
  throw invalidArgValue(name, value, `must be one of: ${list}`);
}

function validatePort(port) {
  if ((typeof port !== "number" && typeof port !== "string") || (typeof port === "string" && port.trim().length === 0) ||
    +port !== +port >>> 0 || port > 0xffff) {
    throw codeError(RangeError, "ERR_SOCKET_BAD_PORT", `Port should be >= 0 and < 65536. Received ${describe(port)}.`);
  }
}

function DNSException(code, syscall, hostname) {
  let errno;
  if (typeof code === "number") {
    errno = code;
    code = code === UV_EAI_NODATA || code === UV_EAI_NONAME ? "ENOTFOUND" : getSystemErrorName(code);
  }
  const error = new Error(`${syscall} ${code}${hostname ? ` ${hostname}` : ""}`);
  error.errno = errno;
  error.code = code;
  error.syscall = syscall;
  if (hostname) error.hostname = hostname;
  return error;
}

// The natives report a libuv error name or a negative errno.
function uvCode(error) {
  return typeof error === "string" ? errnoOf(error) : error;
}

class GetAddrInfoReqWrap {}
class GetNameInfoReqWrap {}

// getaddrinfo's results are formatted addresses, so a colon marks IPv6 as Node's isIP would.
const familyOf = (address) => (address.includes(":") ? 6 : 4);

function getaddrinfo(req, hostname, family, hints, order) {
  // Node reads the name as UTF-8, which turns lone surrogates into U+FFFD.
  const pending = nativeDns.lookup(`${hostname}`.toWellFormed(), family, hints | 0);
  if (typeof pending !== "object") return uvCode(pending);
  // Callbacks throw into the event loop, not into the native operation's promise.
  pending.then(([error, list]) => process.nextTick(() => {
    if (error !== null) return req.oncomplete(uvCode(error), null);
    const v6 = (address) => familyOf(address) === 6;
    let addresses = list;
    if (order === DNS_ORDER_IPV4_FIRST) addresses = [...list.filter((a) => !v6(a)), ...list.filter(v6)];
    else if (order === DNS_ORDER_IPV6_FIRST) addresses = [...list.filter(v6), ...list.filter((a) => !v6(a))];
    req.oncomplete(addresses.length ? 0 : UV_EAI_NODATA, addresses);
  }));
  return 0;
}

function getnameinfo(req, ip, port) {
  nativeDns.lookupService(`${ip}`, port).then(([error, hostname, service]) => {
    process.nextTick(() => req.oncomplete(error === null ? 0 : uvCode(error), hostname, service));
  });
  return 0;
}

function emitInvalidHostnameWarning(hostname) {
  if (invalidHostnameWarned) return;
  process.emitWarning(`The provided hostname "${hostname}" is not a valid hostname, and is supported in the dns module solely for compatibility.`,
    "DeprecationWarning", "DEP0118");
  invalidHostnameWarned = true;
}

function orderCode(order) {
  if (order === "ipv4first") return DNS_ORDER_IPV4_FIRST;
  return order === "ipv6first" ? DNS_ORDER_IPV6_FIRST : DNS_ORDER_VERBATIM;
}

// The options both lookup forms share; `names` maps 'IPv4' and 'IPv6' for the callback form.
function parseOptions(options, names) {
  const parsed = { hints: 0, family: 0, all: false, order: dnsOrder };
  if (options?.hints != null) {
    if (typeof options.hints !== "number") throw invalidArgType("options.hints", "of type number", options.hints);
    parsed.hints = options.hints >>> 0;
    if ((parsed.hints & ~(AI_ADDRCONFIG | AI_ALL | AI_V4MAPPED)) !== 0) throw invalidArgValue("hints", parsed.hints);
  }
  if (options?.family != null) {
    if (names && options.family === "IPv4") parsed.family = 4;
    else if (names && options.family === "IPv6") parsed.family = 6;
    else {
      oneOf(options.family, "options.family", VALID_FAMILIES);
      parsed.family = options.family;
    }
  }
  if (options?.all != null) {
    validate.boolean(options.all, "options.all");
    parsed.all = options.all;
  }
  if (options?.verbatim != null) {
    validate.boolean(options.verbatim, "options.verbatim");
    parsed.order = options.verbatim ? "verbatim" : "ipv4first";
  }
  if (options?.order != null) {
    oneOf(options.order, "options.order", VALID_ORDERS);
    parsed.order = options.order;
  }
  return parsed;
}

function onlookup(err, addresses) {
  if (err) return this.callback(DNSException(err, "getaddrinfo", this.hostname));
  this.callback(null, addresses[0], this.family || familyOf(addresses[0]));
  internal.perfNet?.dnsStop(this, { addresses });
}

function onlookupall(err, addresses) {
  if (err) return this.callback(DNSException(err, "getaddrinfo", this.hostname));
  const family = this.family;
  addresses = addresses.map((address) => ({ address, family: family || familyOf(address) }));
  this.callback(null, addresses);
  internal.perfNet?.dnsStop(this, { addresses });
}

function lookup(hostname, options, callback) {
  let parsed = { hints: 0, family: 0, all: false, order: dnsOrder };
  if (hostname) validate.string(hostname, "hostname");
  if (typeof options === "function") callback = options;
  else if (typeof options === "number") {
    validate.function(callback, "callback");
    oneOf(options, "family", VALID_FAMILIES);
    parsed.family = options;
  } else if (options !== undefined && typeof options !== "object") {
    validate.function(arguments.length === 2 ? options : callback, "callback");
    throw invalidArgType("options", "of type object or integer", options);
  } else {
    validate.function(callback, "callback");
    parsed = parseOptions(options, true);
  }
  const { family, all } = parsed;
  if (!hostname) {
    emitInvalidHostnameWarning(hostname);
    if (all) process.nextTick(callback, null, []);
    else process.nextTick(callback, null, null, family === 6 ? 6 : 4);
    return {};
  }
  const matchedFamily = isIP(hostname);
  if (matchedFamily) {
    if (all) process.nextTick(callback, null, [{ address: hostname, family: matchedFamily }]);
    else process.nextTick(callback, null, hostname, matchedFamily);
    return {};
  }
  const req = new GetAddrInfoReqWrap();
  req.callback = callback;
  req.family = family;
  req.hostname = hostname;
  req.oncomplete = all ? onlookupall : onlookup;
  const err = getaddrinfo(req, hostname, family, parsed.hints, orderCode(parsed.order));
  if (err) {
    process.nextTick(callback, DNSException(err, "getaddrinfo", hostname));
    return {};
  }
  internal.perfNet?.dnsLookup(req, parsed);
  return req;
}

function lookupPromise(hostname, options) {
  let parsed = { hints: 0, family: 0, all: false, order: dnsOrder };
  if (hostname) validate.string(hostname, "hostname");
  if (typeof options === "number") {
    oneOf(options, "family", VALID_FAMILIES);
    parsed.family = options;
  } else if (options !== undefined && typeof options !== "object") {
    throw invalidArgType("options", "of type object or integer", options);
  } else parsed = parseOptions(options, false);
  const { family, all } = parsed;
  return new Promise((resolve, reject) => {
    if (!hostname) {
      emitInvalidHostnameWarning(hostname);
      resolve(all ? [] : { address: null, family: family === 6 ? 6 : 4 });
      return;
    }
    const matchedFamily = isIP(hostname);
    if (matchedFamily !== 0) {
      const result = { address: hostname, family: matchedFamily };
      resolve(all ? [result] : result);
      return;
    }
    const req = new GetAddrInfoReqWrap();
    req.family = family;
    req.hostname = hostname;
    req.oncomplete = (err, addresses) => {
      if (err) return reject(DNSException(err, "getaddrinfo", hostname));
      if (all) {
        addresses = addresses.map((address) => ({ address, family: family || familyOf(address) }));
        resolve(addresses);
      } else resolve({ address: addresses[0], family: family || familyOf(addresses[0]) });
      internal.perfNet?.dnsStop(req, { addresses });
    };
    const err = getaddrinfo(req, hostname, family, parsed.hints, orderCode(parsed.order));
    if (err) reject(DNSException(err, "getaddrinfo", hostname));
    else internal.perfNet?.dnsLookup(req, parsed);
  });
}

function onlookupservice(err, hostname, service) {
  if (err) return this.callback(DNSException(err, "getnameinfo", this.hostname));
  this.callback(null, hostname, service);
  internal.perfNet?.dnsStop(this, { hostname, service });
}

function lookupService(address, port, callback) {
  if (arguments.length !== 3) {
    throw codeError(TypeError, "ERR_MISSING_ARGS", 'The "address", "port", and "callback" arguments must be specified');
  }
  if (isIP(address) === 0) throw invalidArgValue("address", address);
  validatePort(port);
  validate.function(callback, "callback");
  port = +port;
  const req = new GetNameInfoReqWrap();
  req.callback = callback;
  req.hostname = address;
  req.port = port;
  req.oncomplete = onlookupservice;
  const err = getnameinfo(req, address, port);
  if (err) throw DNSException(err, "getnameinfo", address);
  internal.perfNet?.dnsStart("lookupService", { host: address, port }, req);
  return req;
}

function lookupServicePromise(address, port) {
  if (arguments.length !== 2) throw codeError(TypeError, "ERR_MISSING_ARGS", 'The "address" and "port" arguments must be specified');
  if (isIP(address) === 0) throw invalidArgValue("address", address);
  validatePort(port);
  return new Promise((resolve, reject) => {
    const req = new GetNameInfoReqWrap();
    req.hostname = address;
    req.port = +port;
    req.oncomplete = (err, hostname, service) => {
      if (err) return reject(DNSException(err, "getnameinfo", address));
      resolve({ hostname, service });
      internal.perfNet?.dnsStop(req, { hostname, service });
    };
    const err = getnameinfo(req, address, req.port);
    if (err) reject(DNSException(err, "getnameinfo", address));
    else internal.perfNet?.dnsStart("lookupService", { host: address, port: req.port }, req);
  });
}

Object.defineProperty(lookup, internal.customPromisifyArgs, { value: ["address", "family"], enumerable: false });
Object.defineProperty(lookupService, internal.customPromisifyArgs, { value: ["hostname", "service"], enumerable: false });
// dns.promises names its functions as the callback ones.
Object.defineProperty(lookupPromise, "name", { value: "lookup" });
Object.defineProperty(lookupServicePromise, "name", { value: "lookupService" });

function setDefaultResultOrder(value) {
  oneOf(value, "dnsOrder", VALID_ORDERS);
  dnsOrder = value;
}

module.exports = {
  AI_ADDRCONFIG, AI_ALL, AI_V4MAPPED, DNS_ORDER_VERBATIM, DNS_ORDER_IPV4_FIRST, DNS_ORDER_IPV6_FIRST,
  GetAddrInfoReqWrap, GetNameInfoReqWrap, getaddrinfo, getnameinfo,
  lookup, lookupPromise, lookupService, lookupServicePromise,
  initialize(order) {
    oneOf(order, "--dns-result-order", VALID_ORDERS);
    dnsOrder = order;
  },
  setDefaultResultOrder, getDefaultResultOrder: () => dnsOrder,
};
