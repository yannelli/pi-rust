// Compares pi's Intl.ListFormat (src/js/intl_list.js and the modules and data it requires, loaded
// into this Node) with Node's own: every available locale's patterns, locale matching under both
// matchers, errors, and the default locale and data Node takes from LC_ALL/LC_MESSAGES/LANG.
//
// Run with the Node that gen-intl-list-format.mjs ran with (same ICU version):
//   node crates/pi-js/scripts/check-intl-list-format.mjs [--full | --no-spawn]
// --full adds every bundle language with common scripts and regions as LANG (about 45,000 Node
// processes); --no-spawn skips the default-locale checks, which start a Node per environment.
// Prints each difference and exits 1 when there is one.
import { execFile } from "node:child_process";
import { readFileSync } from "node:fs";
import { availableParallelism } from "node:os";
import { types } from "node:util";

// Mirror the native proxy lookup for the proxies created by this checker.
const targets = new WeakMap();
function proxyFor(value) {
  const proxy = new Proxy(value, {});
  targets.set(proxy, value);
  return proxy;
}

const SOURCE = new URL("../src/js/", import.meta.url);
const TYPES = ["conjunction", "disjunction", "unit"];
const STYLES = ["long", "short", "narrow"];
const full = process.argv.includes("--full");
const spawn = !process.argv.includes("--no-spawn");
let differences = 0;

function differ(what, node, pi) {
  if (differences++ < 30) console.log(`${what}\n  node: ${node}\n  pi:   ${pi}`);
}

/** pi's `require` for internal modules, with `internal.localeEnv` as bootstrap.js sets it. */
function loadPi(localeEnv) {
  const cache = new Map();
  const internal = { localeEnv, config: { platform: process.platform } };
  const native = {
    os: { userLocale: () => new Intl.NumberFormat().resolvedOptions().locale },
    util: { isProxy: types.isProxy, proxyTarget: (value) => targets.get(value) },
  };
  const require = (name) => {
    if (cache.has(name)) return cache.get(name).exports;
    const module = { exports: {} };
    cache.set(name, module);
    const text = readFileSync(new URL(`${name.replace(/^internal\//, "")}.js`, SOURCE), "utf8");
    new Function("module", "exports", "require", "native", "internal", `"use strict";\n${text}`)(module, module.exports, require, native, internal);
    return module.exports;
  };
  return require;
}

const outcome = (fn) => {
  try {
    return JSON.stringify(fn());
  } catch (error) {
    return `${error.constructor.name}: ${error.message}`;
  }
};

const environment = { LC_ALL: process.env.LC_ALL, LC_MESSAGES: process.env.LC_MESSAGES, LANG: process.env.LANG };
const pi = loadPi(environment);
const { ListFormat } = pi("internal/intl_list");
const data = pi("internal/intl_list_data");
const available = data.locales.split(" ").map((entry) => entry.split(":")[0]);

if (data.icu !== process.versions.icu) {
  console.log(`skip: the data is from ICU ${data.icu}, this Node has ICU ${process.versions.icu}`);
  process.exit(0);
}

function checkAvailableLocales() {
  const node = Intl.ListFormat.supportedLocalesOf(available, { localeMatcher: "lookup" });
  if (node.join(" ") !== available.join(" ")) differ("supportedLocalesOf(every available locale)", node.join(" "), available.join(" "));
}

const LETTERS = ["A", "B", "C", "D", "E", "F", "G"];
const PROBES = ["iglesia", "Hierro", "hielo", "hia", "hie", "hi", "o", "Ostra", "8", "80", "11", "11 x", "110", "horno", "ho", "אב", "\u05b0", "x", "", " ", "1", "ü"];

function checkPatterns() {
  const lists = [];
  for (let length = 0; length <= LETTERS.length; length++) lists.push(LETTERS.slice(0, length));
  for (const probe of PROBES) lists.push(["a", probe], ["a", "b", probe], [probe, "b", "c"], ["", probe], [probe]);
  for (const tag of available) {
    for (const type of TYPES) {
      for (const style of STYLES) {
        const node = new Intl.ListFormat(tag, { type, style });
        const mine = new ListFormat(tag, { type, style });
        for (const list of [...lists, undefined]) {
          const expected = outcome(() => node.formatToParts(list));
          const actual = outcome(() => mine.formatToParts(list));
          if (expected !== actual) differ(`${tag} ${type} ${style} ${JSON.stringify(list)}`, expected, actual);
        }
        const expected = outcome(() => node.resolvedOptions());
        const actual = outcome(() => mine.resolvedOptions());
        if (expected !== actual) differ(`${tag} ${type} ${style} resolvedOptions`, expected, actual);
      }
    }
  }
}

const LANGUAGES = ["in", "iw", "ji", "jw", "mo", "sh", "tl", "no", "fil", "und", "root", "zz", "art", "cmn", "zh-min-nan", "i-klingon", "sgn-be-fr",
  "x-foo", "en-gb-oed", "zh-guoyu", "aar", "heb", "deu", "qaa", "abcdefgh", "toolongxx", "", "-", "en_US", "é", "EN", "Zh-hANT-tw"];
const SUBTAGS = ["Latn", "Cyrl", "Hant", "Hans", "Arab", "US", "GB", "419", "001", "DE", "CN", "TW", "HK", "MO", "BU", "DD", "SU", "YU", "AN", "1994",
  "1996", "posix", "valencia", "polyton", "hepburn", "heploc", "u-va-posix", "u-ca-gregory", "u-co-phonebk", "u-nu-latn", "u-va-posiy", "u-attr-va-posix",
  "u-ca-va-posix", "t-en", "x-private", "u-kn", "u-kn-true", "u-ms-imperial", "a-bc", "x-u-va-posix", "-", "1", "", "U-VA-POSIX", "u-va-POSIX",
  "u-va-posix-ca-buddhist", "u-ca-buddhist-va-posix", "u-va-posix-kk", "u-ca-ethiopic-amete-alem", "u-ca-islamicc", "u-kb-true", "u-kb-yes", "u-kb",
  "u-ks-primary", "u-ks-tertiary", "t-d0-name", "t-m0-beta-m", "u-tz-aqams", "u-tz-est5edt", "u-rg-gbzzzz", "u-sd-usca", "u-sd-no23", "t-en-us-d0-name",
  "u-yes", "u-true", "t-iw-m0-names", "x-lvariant-posix", "x-lvariant-foo", "x-lvariant", "1994-posix", "t-de-posix",
  "u-ca-gregory-_-bar", "a-foo-!-xx", "u-ca", "u-ca-gregory-ca-buddhist", "t", "u"];

/** A deterministic pseudo-random source, so a failure reproduces. */
function random(seed) {
  let state = seed;
  return (bound) => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return Math.floor((state / 0x100000000) * bound);
  };
}

function checkMatching() {
  const languages = [...new Set(available.map((tag) => tag.split("-")[0])), ...LANGUAGES];
  const tags = [];
  for (const tag of available) tags.push(tag, tag.toUpperCase(), `${tag}-u-va-posix`, `${tag}-x-a`);
  for (const language of languages) for (const subtag of SUBTAGS) tags.push(`${language}-${subtag}`);
  const next = random(12345);
  for (let index = 0; index < 20000; index++) {
    let tag = languages[next(languages.length)];
    for (let count = next(4); count > 0; count--) tag += `-${SUBTAGS[next(SUBTAGS.length)]}`;
    tags.push(next(5) === 0 ? tag.toUpperCase() : tag);
  }
  for (const tag of tags) {
    for (const localeMatcher of ["lookup", "best fit"]) {
      for (const locales of [tag, [tag, "de"], ["zz", tag]]) {
        for (const [what, run] of [
          ["resolvedOptions", (constructor) => new constructor(locales, { localeMatcher }).resolvedOptions().locale],
          ["supportedLocalesOf", (constructor) => constructor.supportedLocalesOf(locales, { localeMatcher })],
        ]) {
          const expected = outcome(() => run(Intl.ListFormat));
          const actual = outcome(() => run(ListFormat));
          if (expected !== actual) differ(`${what} ${JSON.stringify(locales)} ${localeMatcher}`, expected, actual);
        }
      }
    }
  }
}

class Custom {}
const VALUES = [5, -0, 1.5, NaN, Infinity, 10n, true, undefined, null, Symbol(), Symbol("q"), {}, [], [1, 2], new Custom(), Object.create(null),
  new Date(0), new Error("m"), new TypeError(""), /re/g, new Map(), new String("s"), new Number(3), new Boolean(false), Object(Symbol("w")),
  Object(10n), { [Symbol.toStringTag]: "Tag" }, proxyFor({}), proxyFor([]), Promise.resolve(), new Uint8Array(2), new ArrayBuffer(2), Math, JSON,
  { constructor: 5 }, { constructor: { name: "X" } }, Object.create(Custom.prototype), new WeakMap(), Intl, { name: "N", message: "M" }];

const iterable = (next, extra = {}) => ({ [Symbol.iterator]: () => ({ next, ...extra }) });
const ERROR_CASES = [
  (L) => L(),
  (L) => new L("en", 5),
  (L) => new L("en", null),
  (L) => new L("en", "x"),
  (L) => new L("en", { type: "foo" }),
  (L) => new L("en", { style: "foo" }),
  (L) => new L("en", { localeMatcher: "foo" }),
  (L) => new L("en", { type: Symbol("t") }),
  (L) => new L("en", { type: { toString: () => "unit" } }).resolvedOptions(),
  (L) => new L(5).resolvedOptions(),
  (L) => new L([5]),
  (L) => new L([null]),
  (L) => new L(null),
  (L) => new L(""),
  (L) => new L("en_US"),
  (L) => new L("de-1996-1996"),
  (L) => new L("en-u-ca-gregory-u-nu-latn"),
  (L) => new L({ length: 2, 0: "fr", 1: "de" }).resolvedOptions(),
  (L) => new L(["zz", { toString: () => "ja-JP" }]).resolvedOptions(),
  (L) => L.supportedLocalesOf("en", null),
  (L) => L.supportedLocalesOf("en", { localeMatcher: "x" }),
  (L) => L.supportedLocalesOf(["zz", "fr-CA", "fr-CA", "de-u-ca-buddhist"]),
  (L) => [L.length, L.name, L.supportedLocalesOf.length, L.prototype.format.length, L.prototype.formatToParts.length, L.prototype.resolvedOptions.length],
  (L) => Object.getOwnPropertyNames(L.prototype),
  (L) => Object.prototype.toString.call(new L()),
  (L) => [L.prototype[Symbol.toStringTag], Object.getOwnPropertyDescriptor(L.prototype, Symbol.toStringTag)],
  (L) => Object.getOwnPropertyDescriptor(L, "prototype"),
  (L) => Object.getOwnPropertyDescriptor(L.prototype, "format"),
  (L) => Object.keys(new L().resolvedOptions()),
  (L) => new L("en").format("abc"),
  (L) => new L("en").format(new Set(["a", "b"])),
  (L) => new L("en").format(["a", , "c"]),
  (L) => new L("en").format({ [Symbol.iterator]: undefined }),
  (L) => new L("en").format({ [Symbol.iterator]: 5 }),
  (L) => new L("en").format({ [Symbol.iterator]: () => 5 }),
  (L) => new L("en").format({ [Symbol.iterator]: () => ({}) }),
  (L) => new L("en").format(iterable(() => 5)),
  (L) => new L("en").format(iterable(() => ({ done: true }))),
  (L) => new L("en").format(iterable(() => ({ get done() { throw new Error("done"); } }))),
  (L) => new L("en").format(iterable(() => ({ done: false, get value() { throw new Error("value"); } }))),
  (L) => {
    const log = [];
    let step = 0;
    const thrown = outcome(() =>
      new L("en").format(iterable(() => ({ done: false, value: step++ === 0 ? "a" : 1 }), { return: () => log.push("return") })));
    return [thrown, log];
  },
  (L) => new L("en").format(iterable(() => ({ done: false, value: 1 }), { return: () => { throw new Error("close"); } })),
  (L) => new L("en").format(iterable(() => ({ done: false, value: 1 }), { return: 5 })),
  (L) => {
    const log = [];
    const proxy = new Proxy(["a", "b"], { get: (target, key, receiver) => (log.push(String(key)), Reflect.get(target, key, receiver)) });
    return [new L("en").format(proxy), log];
  },
  (L) => {
    const saved = Array.prototype[Symbol.iterator];
    Array.prototype[Symbol.iterator] = function* replaced() { yield "x"; };
    try {
      return new L("en").format(["a", "b"]);
    } finally {
      Array.prototype[Symbol.iterator] = saved;
    }
  },
  (L) => {
    const prototype = Object.getPrototypeOf([][Symbol.iterator]());
    const saved = prototype.next;
    prototype.next = function next() {
      const result = saved.call(this);
      if (!result.done) result.value += "!";
      return result;
    };
    try {
      return new L("en").format(["a", "b"]);
    } finally {
      prototype.next = saved;
    }
  },
  (L) => {
    const log = [];
    Object.prototype.return = () => log.push("return");
    try {
      return [outcome(() => new L("en").format(["a", 1])), log];
    } finally {
      delete Object.prototype.return;
    }
  },
  (L) => new L("en").format(Object.defineProperty(["a", "b"], 1, { get() { throw new Error("getter"); } })),
  (L) => {
    const list = ["a", "b", "c"];
    Object.defineProperty(list, 0, { get: () => ((list.length = 1), "x") });
    return new L("en").format(list);
  },
  ...[5, -0, true, 5n, {}, Symbol("x"), null, "", 1.5].map((value) => (L) => new L("en").format(value)),
  ...VALUES.map((value) => (L) => new L("en").format(["x", value])),
  ...VALUES.map((value) => (L) => L.prototype.formatToParts.call(value, [])),
  (L) => L.prototype.resolvedOptions.call(new Intl.DateTimeFormat()),
  (L) => {
    class Sub extends L {}
    const sub = new Sub("de");
    return [sub instanceof L, sub.format(["a", "b"])];
  },
];

function checkErrors() {
  ERROR_CASES.forEach((run, index) => {
    const expected = outcome(() => run(Intl.ListFormat));
    const actual = outcome(() => run(ListFormat));
    if (expected !== actual) differ(`error case ${index}: ${run}`, expected, actual);
  });
}

function checkHebrewScript() {
  const node = new Intl.ListFormat("he");
  const mine = new ListFormat("he");
  for (let code = 0; code <= 0x10ffff; code++) {
    if (code >= 0xd800 && code <= 0xdfff) continue;
    const text = String.fromCodePoint(code);
    const expected = node.format(["a", text]);
    const actual = mine.format(["a", text]);
    if (expected !== actual) differ(`he ["a", U+${code.toString(16)}]`, expected, actual);
  }
}

const PROBE = `(${function probe(make) {
  const lines = [];
  try {
    lines.push(make(undefined).resolvedOptions().locale);
  } catch (error) {
    return `THROW ${error.message}`;
  }
  for (const type of ["conjunction", "disjunction", "unit"]) {
    for (const style of ["long", "short", "narrow"]) {
      const format = make({ type, style });
      for (const list of [["A", "B"], ["A", "B", "C", "D"], ["a", "iglesia"], ["a", "b", "ostra"], ["a", "x"], ["a", "b", "x"]]) {
        lines.push(JSON.stringify(format.formatToParts(list)));
      }
    }
  }
  return lines.join("\n");
}})`;
const probe = (0, eval)(PROBE);

function nodeDefault(env) {
  return new Promise((resolve) => {
    const script = `process.stdout.write(${PROBE}((options) => new Intl.ListFormat(undefined, options)))`;
    execFile(process.execPath, ["-e", script], { env }, (error, stdout, stderr) => resolve(error ? `ERROR ${stderr.split("\n")[0]}` : stdout));
  });
}

function defaultLocaleEnvironments() {
  const bundles = data.bundles.split(" ").map((entry) => entry.split(":")[0]);
  const values = [...bundles, "", "C", "POSIX", "C.UTF-8", "en_US.UTF-8", "en_US_POSIX", "de_DE@euro", "nn_NO@nynorsk", "sr_RS@latin", "ca_ES@valencia",
    "es_JP", "pt_FR", "ht", "zh_TW", "zh_HK", "zh_Hant", "zh_SG", "pa_PK", "az_IR", "uz_AF", "sr_ME", "yue_CN", "i-klingon", "x-foo", "und", "root",
    "ja_JP.eucJP@calendar=japanese", "en@va=posix", "en_US@va=posix;ca=buddhist", "iw_IL", "in", "no", "mo", "sh", "tl", "fil_PH", "zh@guoyu_no", "zh@hakka_no", "art@lojban_x", "hy@arevela", "zh_TW@guoyu", "zh_Hant@hakka_tw"];
  const tokens = ["en", "de", "zh", "sr", "sgn", "art", "no", "i", "x", "u", "t", "a", "9", "va", "posix", "POSIX", "ca", "buddhist", "lvariant",
    "klingon", "default", "lojban", "bok", "nyn", "hepburn", "heploc", "ja", "Latn", "latn", "Hant", "Cyrl", "US", "us", "BR", "GB", "DE", "419",
    "1996", "euro", "abc", "abcd", "abcdefgh", "yue", "cmn", "guoyu", "hakka", "be", "fr", "nl", "oed", "hy", "arevela", "", ".", "@", "UTF-8",
    "nynorsk", "root", "und", "C", "c", "fil", "PH", "in", "iw", "mo", "aar", "USA", "SUN", "bel"];
  const separators = ["_", "-", "_", "-", "__", "--", ".", "@", "-_"];
  const next = random(999);
  for (let index = 0; index < 1500; index++) {
    let value = tokens[next(tokens.length)];
    for (let count = next(6); count > 0; count--) value += separators[next(separators.length)] + tokens[next(tokens.length)];
    values.push(value);
  }
  const environments = [...new Set(values)].map((value) => ({ LANG: value }));
  environments.push({ LC_ALL: "fr_FR", LANG: "de_DE" }, { LC_MESSAGES: "es_ES", LANG: "de_DE" }, { LC_ALL: "", LANG: "de_DE" },
    { LC_MESSAGES: "", LANG: "de_DE" }, { LC_CTYPE: "fr_FR" }, {});
  if (full) {
    const languages = [...new Set(bundles.map((bundle) => bundle.split("_")[0]))];
    const regions = ["US", "GB", "CN", "TW", "HK", "MO", "IN", "PK", "AF", "IR", "JP", "FR", "BR", "419", "001", "150", "DE", "RU", "MN", "ME", "BA",
      "XK", "SG", "NG", "AQ"];
    const scripts = ["Latn", "Cyrl", "Arab", "Hans", "Hant", "Deva", "Guru", "Adlm", "Mong", "Olck", "Tfng", "Vaii", "Shaw", "Zzzz"];
    for (const language of languages) {
      for (const region of regions) environments.push({ LANG: `${language}_${region}` });
      for (const script of scripts) {
        environments.push({ LANG: `${language}_${script}` });
        for (const region of ["US", "CN", "TW", "IN", "PK", "ME", "419", "BA", "MN", "NG"]) environments.push({ LANG: `${language}_${script}_${region}` });
      }
    }
  }
  return environments;
}

async function checkDefaultLocale() {
  const environments = defaultLocaleEnvironments();
  const width = Math.max(1, Math.min(12, Math.floor(availableParallelism() / 2)));
  for (let start = 0; start < environments.length; start += width) {
    const chunk = environments.slice(start, start + width);
    const results = await Promise.all(chunk.map(nodeDefault));
    chunk.forEach((env, index) => {
      // Node aborts for a language subtag over 11 letters, where pi falls back to "und".
      if (results[index].startsWith("ERROR")) return;
      const localeEnv = { LC_ALL: env.LC_ALL, LC_MESSAGES: env.LC_MESSAGES, LANG: env.LANG };
      const constructor = loadPi(localeEnv)("internal/intl_list").ListFormat;
      const actual = probe((options) => new constructor(undefined, options));
      if (actual !== results[index]) differ(`default locale ${JSON.stringify(env)}`, results[index].replaceAll("\n", " | "), actual.replaceAll("\n", " | "));
    });
  }
  return environments.length;
}

checkAvailableLocales();
checkPatterns();
checkMatching();
checkErrors();
checkHebrewScript();
const spawned = spawn ? await checkDefaultLocale() : 0;
console.log(`${available.length} locales, ${ERROR_CASES.length} error cases, ${spawned} default-locale environments: ${differences} differences`);
process.exit(differences === 0 ? 0 : 1);
