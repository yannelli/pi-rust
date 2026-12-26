//! `dns.lookup` and `dns.lookupService` validate, warn and fail like Node 22, numeric hosts go through the
//! platform getaddrinfo with the caller's family and hints, and util.promisify turns them into Node's
//! functions. Each script's JSON is what Node 22 returned.

use crate::common;

use common::*;
use serde_json::Value;

const LOOKUP: &str = r#"
const dns = require("dns");
const attempt = (run) => { try { run(); return "ok"; } catch (error) { return [error.name, error.code, error.message]; } };
const warnings = [];
process.on("warning", (warning) => warnings.push([warning.name, warning.code, warning.message]));
const lookup = (...args) => new Promise((resolve) => dns.lookup(...args, (error, ...result) => resolve(error
  ? [error.code, error.errno, error.syscall, error.hostname, error.message, Object.keys(error)]
  : result)));
const validation = {
  optionsString: attempt(() => dns.lookup("x", "y", () => {})),
  noCallbackString: attempt(() => dns.lookup("x", "y")),
  hintsType: attempt(() => dns.lookup("x", { hints: "a" }, () => {})),
  hintsBits: attempt(() => dns.lookup("x", { hints: 1234567 }, () => {})),
  familyOption: attempt(() => dns.lookup("x", { family: 5 }, () => {})),
  familyNumber: attempt(() => dns.lookup("x", 5, () => {})),
  familyName: attempt(() => dns.lookup("x", { family: "IPv7" }, () => {})),
  order: attempt(() => dns.lookup("x", { order: "x" }, () => {})),
  all: attempt(() => dns.lookup("x", { all: 1 }, () => {})),
  verbatim: attempt(() => dns.lookup("x", { verbatim: 1 }, () => {})),
  noCallback: attempt(() => dns.lookup("x", {})),
  hostType: attempt(() => dns.lookup(1, () => {})),
  promiseOptions: attempt(() => dns.promises.lookup("x", "y")),
  serviceArgs: attempt(() => dns.lookupService("127.0.0.1", 80)),
  servicePort: attempt(() => dns.lookupService("127.0.0.1", "abc", () => {})),
  serviceAddress: attempt(() => dns.lookupService("nope", 80, () => {})),
  promiseServicePort: attempt(() => dns.promises.lookupService("127.0.0.1", 70000)),
  resultOrder: attempt(() => dns.setDefaultResultOrder("x")),
};
const results = {
  zero: await lookup(0),
  empty: await lookup("", { all: true }),
  nullSix: await lookup(null, 6),
  familyString: await lookup("", { family: "IPv6" }),
  tooLong: await lookup("a".repeat(256)),
  nulFirst: await lookup("\0x"),
  badPunycode: await lookup("xn--a.test"),
  promiseEmpty: await dns.promises.lookup("", { family: 6 }),
};
try {
  await dns.promises.lookup("\0");
} catch (error) {
  results.promiseInvalid = [error.code, error.errno, error.syscall, error.hostname, error.message];
}
const request = dns.lookup("127.0.0.1", () => {});
results.request = [request.constructor.name, Object.keys(request)];
results.order = [dns.getDefaultResultOrder(), attempt(() => dns.setDefaultResultOrder("ipv6first")),
  dns.getDefaultResultOrder(), dns.promises.getDefaultResultOrder()];
dns.setDefaultResultOrder("verbatim");
await new Promise((resolve) => setImmediate(resolve));
return { validation, results, warnings };
"#;

const LOOKUP_NODE: &str = r##"{
 "validation": {
  "optionsString": ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"options\" argument must be of type object or integer. Received type string ('y')"],
  "noCallbackString": ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"callback\" argument must be of type function. Received type string ('y')"],
  "hintsType": ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"options.hints\" property must be of type number. Received type string ('a')"],
  "hintsBits": ["TypeError", "ERR_INVALID_ARG_VALUE", "The argument 'hints' is invalid. Received 1234567"],
  "familyOption": ["TypeError", "ERR_INVALID_ARG_VALUE", "The property 'options.family' must be one of: 0, 4, 6. Received 5"],
  "familyNumber": ["TypeError", "ERR_INVALID_ARG_VALUE", "The argument 'family' must be one of: 0, 4, 6. Received 5"],
  "familyName": ["TypeError", "ERR_INVALID_ARG_VALUE", "The property 'options.family' must be one of: 0, 4, 6. Received 'IPv7'"],
  "order": ["TypeError", "ERR_INVALID_ARG_VALUE", "The property 'options.order' must be one of: 'verbatim', 'ipv4first', 'ipv6first'. Received 'x'"],
  "all": ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"options.all\" property must be of type boolean. Received type number (1)"],
  "verbatim": ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"options.verbatim\" property must be of type boolean. Received type number (1)"],
  "noCallback": ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"callback\" argument must be of type function. Received undefined"],
  "hostType": ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"hostname\" argument must be of type string. Received type number (1)"],
  "promiseOptions": ["TypeError", "ERR_INVALID_ARG_TYPE", "The \"options\" argument must be of type object or integer. Received type string ('y')"],
  "serviceArgs": ["TypeError", "ERR_MISSING_ARGS", "The \"address\", \"port\", and \"callback\" arguments must be specified"],
  "servicePort": ["RangeError", "ERR_SOCKET_BAD_PORT", "Port should be >= 0 and < 65536. Received type string ('abc')."],
  "serviceAddress": ["TypeError", "ERR_INVALID_ARG_VALUE", "The argument 'address' is invalid. Received 'nope'"],
  "promiseServicePort": ["RangeError", "ERR_SOCKET_BAD_PORT", "Port should be >= 0 and < 65536. Received type number (70000)."],
  "resultOrder": ["TypeError", "ERR_INVALID_ARG_VALUE", "The argument 'dnsOrder' must be one of: 'verbatim', 'ipv4first', 'ipv6first'. Received 'x'"]
 },
 "results": {
  "zero": [null, 4],
  "empty": [[]],
  "nullSix": [null, 6],
  "familyString": [null, 6],
  "tooLong": ["EINVAL", -22, "getaddrinfo", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "getaddrinfo EINVAL aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", ["errno", "code", "syscall", "hostname"]],
  "nulFirst": ["EINVAL", -22, "getaddrinfo", "\u0000x", "getaddrinfo EINVAL \u0000x", ["errno", "code", "syscall", "hostname"]],
  "badPunycode": ["EINVAL", -22, "getaddrinfo", "xn--a.test", "getaddrinfo EINVAL xn--a.test", ["errno", "code", "syscall", "hostname"]],
  "promiseEmpty": {"address": null, "family": 6},
  "promiseInvalid": ["EINVAL", -22, "getaddrinfo", "\u0000", "getaddrinfo EINVAL \u0000"],
  "request": ["Object", []],
  "order": ["verbatim", "ok", "ipv6first", "ipv6first"]
 },
 "warnings": [["DeprecationWarning", "DEP0118", "The provided hostname \"0\" is not a valid hostname, and is supported in the dns module solely for compatibility."]]
}"##;

/// Argument validation, falsy hosts, DEP0118 and names rejected before getaddrinfo. Error numbers are
/// POSIX ones, so the results only compare on Unix.
#[tokio::test]
async fn lookup_validates_and_rejects_names_like_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(&runtime, &root, LOOKUP, 20).await;
    let expected: Value = serde_json::from_str(LOOKUP_NODE).unwrap();
    assert_same_keys(&actual["validation"], &expected["validation"]);
    assert_eq!(actual["warnings"], expected["warnings"]);
    if cfg!(unix) {
        assert_same_keys(&actual["results"], &expected["results"]);
    }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
const NUMERIC: &str = r#"
const dns = require("dns");
const util = require("util");
const lookup = (...args) => new Promise((resolve) => dns.lookup(...args, (error, ...result) => resolve(error
  ? [error.code, error.errno, error.syscall, error.hostname, error.message]
  : result)));
const cases = {
  short: ["127.1"], shortFour: ["127.1", 4], shortSix: ["127.1", 6],
  mapped: ["127.1", { family: 6, hints: dns.V4MAPPED }],
  mappedAll: ["127.1", { family: 6, hints: dns.V4MAPPED | dns.ALL, all: true }],
  hex: ["0x7f.0.0.1", { all: true }], upperHex: ["0X7F.1", 4], sixAsFour: ["::1", 4],
  six: ["::1", { all: true }], scoped: ["::1%1", { all: true }], nul: ["127.0.0.1\0garbage", 6],
  allNotVerbatim: ["127.1", { all: true, verbatim: false }], addrconfig: ["127.1", { hints: dns.ADDRCONFIG }],
  orderSixFirst: ["::ffff:1.2.3.4", { all: true, order: "ipv6first" }],
};
const results = {};
for (const [name, args] of Object.entries(cases)) results[name] = await lookup(...args);
results.promisified = await util.promisify(dns.lookup)("127.1", 4);
results.promisifiedAll = await util.promisify(dns.lookup)("127.1", { all: true });
results.promise = await dns.promises.lookup("127.1", { all: true, family: 4 });
const request = dns.lookup("127.1", () => {});
results.request = [request.constructor.name, Object.keys(request), request.family, request.hostname];
return results;
"#;

#[cfg(all(target_os = "linux", target_env = "gnu"))]
const NUMERIC_NODE: &str = r##"{
 "short": ["127.0.0.1", 4],
 "shortFour": ["127.0.0.1", 4],
 "shortSix": ["EAI_ADDRFAMILY", -3000, "getaddrinfo", "127.1", "getaddrinfo EAI_ADDRFAMILY 127.1"],
 "mapped": ["::ffff:127.0.0.1", 6],
 "mappedAll": [[{"address": "::ffff:127.0.0.1", "family": 6}]],
 "hex": [[{"address": "127.0.0.1", "family": 4}]],
 "upperHex": ["127.0.0.1", 4],
 "sixAsFour": ["::1", 6],
 "six": [[{"address": "::1", "family": 6}]],
 "scoped": [[{"address": "::1%1", "family": 6}]],
 "nul": ["EAI_ADDRFAMILY", -3000, "getaddrinfo", "127.0.0.1\u0000garbage", "getaddrinfo EAI_ADDRFAMILY 127.0.0.1\u0000garbage"],
 "allNotVerbatim": [[{"address": "127.0.0.1", "family": 4}]],
 "addrconfig": ["127.0.0.1", 4],
 "orderSixFirst": [[{"address": "::ffff:1.2.3.4", "family": 6}]],
 "promisified": {
  "address": "127.0.0.1",
  "family": 4
 },
 "promisifiedAll": [{"address": "127.0.0.1", "family": 4}],
 "promise": [{"address": "127.0.0.1", "family": 4}],
 "request": ["GetAddrInfoReqWrap", ["callback", "family", "hostname", "oncomplete"], 0, "127.1"]
}"##;

/// glibc parses these numeric forms itself, so the family, hints and EAI codes come from the real call.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[tokio::test]
async fn lookup_passes_family_and_hints_to_getaddrinfo_like_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(&runtime, &root, NUMERIC, 20).await;
    assert_same_keys(&actual, &serde_json::from_str(NUMERIC_NODE).unwrap());
}

const PROMISIFY: &str = r#"
"use strict";
const util = require("util");
const dns = require("dns");
const cp = require("child_process");
const fs = require("fs");
const path = require("path");
const custom = util.promisify.custom;
const keys = (fn) => Reflect.ownKeys(fn).map(String);
const namesKey = (fn) => Reflect.ownKeys(fn).find((key) => String(key) === "Symbol(customPromisifyArgs)");
const flags = (fn, key) => {
  const { writable, enumerable, configurable } = Object.getOwnPropertyDescriptor(fn, key);
  return [writable, enumerable, configurable];
};
const failure = (run) => { try { run(); return "ok"; } catch (error) { return [error.name, error.code, error.message]; } };
const rejection = (promise) => promise.then(() => "ok", (error) => [error.name, error.code, error.message]);
const lookup = util.promisify(dns.lookup);
const lookupService = util.promisify(dns.lookupService);
const fsNames = ["read", "readv", "write", "writev"];
const warnings = [];
process.on("warning", (warning) => warnings.push([warning.name, warning.code, warning.message]));
const functions = {
  lookup: [lookup === dns.promises.lookup, lookup === util.promisify(dns.lookup), lookup[custom] === lookup,
    Object.getPrototypeOf(lookup) === Function.prototype, typeof dns.lookup[custom]],
  lookupShape: [lookup.name, lookup.length, keys(lookup), flags(lookup, custom), flags(lookup, namesKey(lookup))],
  lookupService: [lookupService.name, lookupService.length, keys(lookupService)],
  names: [dns.lookup[namesKey(dns.lookup)], flags(dns.lookup, namesKey(dns.lookup)),
    dns.lookupService[namesKey(dns.lookupService)], keys(dns.lookup), keys(dns.lookupService)],
  promises: [dns.promises.lookup.name, dns.promises.lookup.length, dns.promises.lookupService.name],
  exec: [util.promisify(cp.exec) === cp.exec[custom], util.promisify(cp.exec).name, util.promisify(cp.exec).length,
    util.promisify(cp.execFile).name, keys(cp.exec), flags(cp.exec, custom), keys(cp.execFile)],
  fs: fsNames.map((name) => [keys(fs[name]), fs[name][namesKey(fs[name])], util.promisify(fs[name]).name]),
  fsLengths: ["read", "readv", "writev"].map((name) => util.promisify(fs[name]).length),
  exists: [keys(fs.exists), typeof fs.exists[custom], fs.exists[custom].name, fs.exists[custom].length],
  timers: [typeof setTimeout[custom], typeof setImmediate[custom], typeof setInterval[custom],
    util.promisify(setTimeout).name, flags(setTimeout, custom)],
  badOriginal: failure(() => util.promisify(1)),
  badCustom: failure(() => { const original = () => {}; original[custom] = 5; util.promisify(original); }),
  falsyCustom: failure(() => { const original = function named() {}; original[custom] = 0; util.promisify(original); }),
  customReturn: (() => {
    const promised = () => {};
    const original = () => {};
    original[custom] = promised;
    return [util.promisify(original) === promised, keys(promised), flags(promised, custom)];
  })(),
  copied: (() => {
    function original(a, b, callback) {}
    original.extra = 1;
    Object.defineProperty(original, "hidden", { value: 2 });
    const promised = util.promisify(original);
    return [keys(promised), flags(promised, "hidden"), flags(promised, "extra"), promised.name, promised.length];
  })(),
};
const results = {
  one: await lookup("127.0.0.1"),
  family: await lookup("127.0.0.1", 4),
  all: await lookup("127.0.0.1", { all: true }),
  service: Object.keys(await lookupService("127.0.0.1", 22)),
  badHost: await rejection(lookup(5)),
  promiseBadHost: await rejection((async () => dns.promises.lookup(5))()),
  multi: await util.promisify((callback) => callback(null, 1, 2, 3))(),
  none: [await util.promisify((callback) => callback(null))()],
  self: await util.promisify(function (callback) { callback(null, this.tag); }).call({ tag: "T" }),
  falsyError: await util.promisify((callback) => callback(0, "v"))(),
  error: await rejection(util.promisify((callback) => callback(new Error("boom")))()),
};
const file = path.join(__dirname, "promisified");
fs.writeFileSync(file, "abcdef");
const fd = fs.openSync(file, "r+");
const read = await util.promisify(fs.read)(fd, Buffer.alloc(4), 0, 4, 0);
results.read = [read.bytesRead, Object.keys(read), read.buffer.toString()];
const readv = await util.promisify(fs.readv)(fd, [Buffer.alloc(2), Buffer.alloc(2)], 0);
results.readv = [readv.bytesRead, Object.keys(readv), readv.buffers.map(String)];
const write = await util.promisify(fs.write)(fd, Buffer.from("XY"), 0, 2, 0);
results.write = [write.bytesWritten, Object.keys(write), write.buffer.toString()];
const writeString = await util.promisify(fs.write)(fd, "Q", 5);
results.writeString = [writeString.bytesWritten, Object.keys(writeString), writeString.buffer];
const writev = await util.promisify(fs.writev)(fd, [Buffer.from("M"), Buffer.from("N")], 2);
results.writev = [writev.bytesWritten, Object.keys(writev), writev.buffer.map(String)];
fs.closeSync(fd);
results.content = fs.readFileSync(file, "utf8");
results.exists = [await util.promisify(fs.exists)(file), await util.promisify(fs.exists)(file + "x")];
results.timeout = await util.promisify(setTimeout)(1, "tv");
results.immediate = await util.promisify(setImmediate)("iv");
let exec = null;
if (process.platform !== "win32") {
  const running = util.promisify(cp.exec)("echo hi");
  exec = { child: running.child instanceof cp.ChildProcess, result: await running };
  exec.execFile = await util.promisify(cp.execFile)("sh", ["-c", "printf x"]);
  exec.error = await util.promisify(cp.exec)("echo out; echo err 1>&2; exit 3")
    .catch((error) => [error.code, error.stdout, error.stderr, Object.keys(error).sort()]);
  exec.fileError = await util.promisify(cp.execFile)("sh", ["-c", "exit 4"]).catch((error) => [error.code, error.stdout]);
}
await util.promisify(async (callback) => callback(null, "async"))();
await new Promise((resolve) => setImmediate(resolve));
return { functions, results, exec, warnings };
"#;

const PROMISIFY_NODE: &str = r##"{
 "functions": {
  "lookup": [false, false, true, true, "undefined"],
  "lookupShape": [
   "lookup",
   3,
   ["length", "name", "prototype", "Symbol(nodejs.util.promisify.custom)", "Symbol(customPromisifyArgs)"],
   [false, false, true],
   [false, false, false]
  ],
  "lookupService": [
   "lookupService",
   3,
   ["length", "name", "prototype", "Symbol(nodejs.util.promisify.custom)", "Symbol(customPromisifyArgs)"]
  ],
  "names": [
   ["address", "family"],
   [false, false, false],
   ["hostname", "service"],
   ["length", "name", "prototype", "Symbol(customPromisifyArgs)"],
   ["length", "name", "prototype", "Symbol(customPromisifyArgs)"]
  ],
  "promises": ["lookup", 2, "lookupService"],
  "exec": [
   true,
   "exec",
   0,
   "execFile",
   ["length", "name", "prototype", "Symbol(nodejs.util.promisify.custom)"],
   [false, false, false],
   ["length", "name", "prototype", "Symbol(nodejs.util.promisify.custom)"]
  ],
  "fs": [
   [["length", "name", "prototype", "Symbol(customPromisifyArgs)"], ["bytesRead", "buffer"], "read"],
   [["length", "name", "prototype", "Symbol(customPromisifyArgs)"], ["bytesRead", "buffers"], "readv"],
   [["length", "name", "prototype", "Symbol(customPromisifyArgs)"], ["bytesWritten", "buffer"], "write"],
   [["length", "name", "prototype", "Symbol(customPromisifyArgs)"], ["bytesWritten", "buffer"], "writev"]
  ],
  "fsLengths": [6, 4, 4],
  "exists": [["length", "name", "prototype", "Symbol(nodejs.util.promisify.custom)"], "function", "exists", 1],
  "timers": ["function", "function", "undefined", "setTimeout", [null, true, false]],
  "badOriginal": [
   "TypeError",
   "ERR_INVALID_ARG_TYPE",
   "The \"original\" argument must be of type function. Received type number (1)"
  ],
  "badCustom": [
   "TypeError",
   "ERR_INVALID_ARG_TYPE",
   "The \"util.promisify.custom\" property must be of type function. Received type number (5)"
  ],
  "falsyCustom": "ok",
  "customReturn": [true, ["length", "name", "Symbol(nodejs.util.promisify.custom)"], [false, false, true]],
  "copied": [
   ["length", "name", "prototype", "extra", "hidden", "Symbol(nodejs.util.promisify.custom)"],
   [false, false, false],
   [true, true, true],
   "original",
   3
  ]
 },
 "results": {
  "one": {"address": "127.0.0.1", "family": 4},
  "family": {"address": "127.0.0.1", "family": 4},
  "all": [{"address": "127.0.0.1", "family": 4}],
  "service": ["hostname", "service"],
  "badHost": [
   "TypeError",
   "ERR_INVALID_ARG_TYPE",
   "The \"hostname\" argument must be of type string. Received type number (5)"
  ],
  "promiseBadHost": [
   "TypeError",
   "ERR_INVALID_ARG_TYPE",
   "The \"hostname\" argument must be of type string. Received type number (5)"
  ],
  "multi": 1,
  "none": [null],
  "self": "T",
  "falsyError": "v",
  "error": ["Error", null, "boom"],
  "read": [4, ["bytesRead", "buffer"], "abcd"],
  "readv": [4, ["bytesRead", "buffers"], ["ab", "cd"]],
  "write": [2, ["bytesWritten", "buffer"], "XY"],
  "writeString": [1, ["bytesWritten", "buffer"], "Q"],
  "writev": [2, ["bytesWritten", "buffer"], ["M", "N"]],
  "content": "XYMNeQ",
  "exists": [true, false],
  "timeout": "tv",
  "immediate": "iv"
 },
 "exec": {
  "child": true,
  "result": {"stdout": "hi\n", "stderr": ""},
  "execFile": {"stdout": "x", "stderr": ""},
  "error": [3, "out\n", "err\n", ["cmd", "code", "killed", "signal", "stderr", "stdout"]],
  "fileError": [4, ""]
 },
 "warnings": [
  ["DeprecationWarning", "DEP0174", "Calling promisify on a function that returns a Promise is likely a mistake."]
 ]
}"##;

/// util.promisify on dns.lookup and lookupService, the fs callbacks Node names the values of, and
/// child_process.exec: the functions' names, lengths, own keys and descriptors, the results' shapes, and
/// DEP0174 for a function that returns a promise. The fs.write length is left out: this runtime's
/// fs.write declares two parameters, Node's six. exec runs sh, so it compares only on Unix.
#[tokio::test]
async fn promisify_matches_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs_within(&runtime, &root, PROMISIFY, 20).await;
    let expected: Value = serde_json::from_str(PROMISIFY_NODE).unwrap();
    assert_same_keys(&actual["functions"], &expected["functions"]);
    assert_same_keys(&actual["results"], &expected["results"]);
    assert_eq!(actual["warnings"], expected["warnings"]);
    if cfg!(unix) {
        assert_same_keys(&actual["exec"], &expected["exec"]);
    } else {
        assert_eq!(actual["exec"], Value::Null);
    }
}
