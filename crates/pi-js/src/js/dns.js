// node:dns and dns/promises: lookup (internal/dns_lookup) and the resolve family through native
// DNS channels (one per Resolver).
const { codeError, errnoOf, invalidArgType, invalidArgValue, validate } = require("internal/errors");
const { isIP } = require("internal/net_address");
const lookups = require("internal/dns_lookup");
const nativeDns = native.dns;

const CODES = ["NODATA", "FORMERR", "SERVFAIL", "NOTFOUND", "NOTIMP", "REFUSED", "BADQUERY", "BADNAME", "BADFAMILY", "BADRESP", "CONNREFUSED", "TIMEOUT", "EOF", "FILE", "NOMEM", "DESTRUCTION", "BADSTR", "BADFLAGS", "NONAME", "BADHINTS", "NOTINITIALIZED", "LOADIPHLPAPI", "ADDRGETNETWORKPARAMS", "CANCELLED"];

function dnsError(code, syscall, hostname) {
  return Object.assign(new Error(`${syscall} ${code} ${hostname}`), { errno: undefined, code, syscall, hostname });
}

function parseServer(server, index) {
  validate.string(server, `servers[${index}]`);
  let match = server.match(/^\[([^\]]+)\](?::(\d+))?$/);
  if (!match && isIP(server)) match = [server, server, undefined];
  if (!match) match = server.match(/^([^:]+):(\d+)$/);
  if (!match || !isIP(match[1])) throw codeError(TypeError, "ERR_INVALID_IP_ADDRESS", `Invalid IP address: ${server}`);
  return [match[1], (Number(match[2]) & 0xffff) || 53];
}

const RECORD_TYPES = { A: "resolve4", AAAA: "resolve6", ANY: "resolveAny", CAA: "resolveCaa", CNAME: "resolveCname", MX: "resolveMx", NAPTR: "resolveNaptr", NS: "resolveNs", PTR: "resolvePtr", SOA: "resolveSoa", SRV: "resolveSrv", TLSA: "resolveTlsa", TXT: "resolveTxt" };

function validateName(value, name) {
  validate.string(value, name);
  if (value.includes("\0")) throw invalidArgValue(name, value, "must be a string without null bytes");
}

function methodFor(rrtype) {
  if (typeof rrtype !== "string") throw invalidArgType("rrtype", "of type string", rrtype);
  if (!Object.hasOwn(RECORD_TYPES, rrtype)) throw invalidArgValue("rrtype", rrtype);
  return RECORD_TYPES[rrtype];
}

class PromiseResolver {
  constructor(options) {
    const { timeout = -1, tries = 4, maxTimeout = 0 } = options || {};
    validate.integer(timeout, "options.timeout", -1, 2 ** 31 - 1);
    validate.integer(tries, "options.tries", 1, 2 ** 31 - 1);
    validate.integer(maxTimeout, "options.maxTimeout", 0, 2 ** 32 - 1);
    this._timeout = timeout;
    this._tries = tries;
    this._maxTimeout = maxTimeout;
    this._handle = null;
    this._pending = new Set();
  }
  _channel(servers) {
    this._handle ??= nativeDns.createChannel(servers, this._timeout, this._tries, this._maxTimeout);
    return this._handle;
  }
  getServers() {
    return this._channel().getServers();
  }
  setServers(servers) {
    validate.array(servers, "servers");
    const parsed = servers.map(parseServer);
    if (this._pending.size) {
      throw codeError(Error, "ERR_DNS_SET_SERVERS_FAILED",
        `c-ares failed to set servers: "There are pending queries." [${require("util").inspect(servers)}]`);
    }
    if (this._handle) this._handle.setServers(parsed);
    else this._channel(parsed);
  }
  setLocalAddress(ipv4, ipv6) {
    validateName(ipv4, "ipv4");
    if (ipv6 !== undefined) validateName(ipv6, "ipv6");
    this._channel().setLocalAddress(ipv4, ipv6);
  }
  cancel() {
    this._handle?.cancel();
    for (const cancel of this._pending) cancel();
    this._pending.clear();
  }
  _query(type, name, ttl, callback) {
    const syscall = type === "REVERSE" ? "getHostByAddr" : `query${type[0]}${type.slice(1).toLowerCase()}`;
    let request;
    try {
      request = this._channel().query(type, name, ttl);
    } catch (error) {
      if (error.code === "EINVAL") throw Object.assign(dnsError("EINVAL", syscall, name), { errno: errnoOf("EINVAL") });
      throw error;
    }
    if (Array.isArray(request)) return callback ? process.nextTick(callback, null, request) : Promise.resolve(request);
    if (typeof request === "string") {
      const error = dnsError(request, syscall, name);
      return callback ? process.nextTick(callback, error) : Promise.reject(error);
    }
    const perf = internal.perfNet?.dnsStart(syscall, { host: name, ttl });
    const pending = (resolve, reject) => {
      const cancel = () => reject(dnsError("ECANCELLED", syscall, name));
      this._pending.add(cancel);
      request.then((value) => {
        if (!this._pending.delete(cancel)) return;
        if (callback) process.nextTick(complete, value);
        else complete(value);
      }, (error) => {
        if (this._pending.delete(cancel)) reject(dnsError(error.code, syscall, name));
      });
      function complete(value) {
        if (type === "TLSA" || type === "ANY") {
          for (let i = 0; i < value.length; i++) {
            const record = value[i];
            if (record === null) delete value[i];
            else if (Array.isArray(record.data)) record.data = Uint8Array.from(record.data).buffer;
          }
        }
        resolve(value);
        if (perf) internal.perfNet.dnsStop(perf, { result: value });
      }
    };
    if (!callback) return new Promise(pending);
    pending((value) => callback(null, value), (error) => process.nextTick(callback, error));
  }
  resolve(hostname, rrtype = "A") {
    return PromiseResolver.prototype[methodFor(rrtype)].call(this, hostname);
  }
}

class Resolver extends PromiseResolver {
  resolve(hostname, rrtype, callback) {
    if (typeof rrtype === "function") return this.resolve4(hostname, rrtype);
    return Resolver.prototype[methodFor(rrtype === undefined ? "A" : rrtype)].call(this, hostname, callback);
  }
}

for (const [type, method] of Object.entries({ ...RECORD_TYPES, REVERSE: "reverse" })) {
  PromiseResolver.prototype[method] = function (name, options) {
    validateName(name, "name");
    try {
      return this._query(type, name, !!options?.ttl);
    } catch (error) {
      return Promise.reject(error);
    }
  };
  Resolver.prototype[method] = function (name, options, callback) {
    validateName(name, "name");
    if (typeof options === "function") {
      callback = options;
      options = undefined;
    }
    validate.function(callback, "callback");
    this._query(type, name, !!options?.ttl, callback);
    return {};
  };
}

const methods = [...Object.values(RECORD_TYPES), "resolve", "reverse", "getServers"];
function bindQueries(target, prototype, resolver) {
  for (const method of methods) target[method] = prototype[method].bind(resolver);
}

const codes = Object.fromEntries(CODES.map((name) => [name, name === "CANCELLED" ? "ECANCELLED" : `E${name}`]));
const { setDefaultResultOrder, getDefaultResultOrder } = lookups;
const order = { setDefaultResultOrder, getDefaultResultOrder };
const promises = { ...codes, ...order, Resolver: PromiseResolver, lookup: lookups.lookupPromise, lookupService: lookups.lookupServicePromise };
const { lookup, lookupService, AI_ADDRCONFIG: ADDRCONFIG, AI_V4MAPPED: V4MAPPED, AI_ALL: ALL } = lookups;
const dns = { ...codes, ...order, ADDRCONFIG, V4MAPPED, ALL, Resolver, lookup, lookupService, promises };
const defaultResolver = new Resolver();
bindQueries(dns, Resolver.prototype, defaultResolver);
bindQueries(promises, PromiseResolver.prototype, defaultResolver);
dns.setServers = (servers) => {
  const resolver = new Resolver();
  resolver.setServers(servers);
  bindQueries(dns, Resolver.prototype, resolver);
  bindQueries(promises, PromiseResolver.prototype, resolver);
};
promises.setServers = (servers) => {
  const resolver = new PromiseResolver();
  resolver.setServers(servers);
  bindQueries(promises, PromiseResolver.prototype, resolver);
};

module.exports = dns;
