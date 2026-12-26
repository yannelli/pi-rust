// Intl.ListFormat cases for tests/intl_list_format.rs. Each function returns JSON; with Node 22.22.2
// (ICU 78.2) this file writes node.json next to it, the expected results:
//   LANG=en_US.UTF-8 node crates/pi-js/tests/fixtures/intl_list_format/cases.cjs
// The default-locale results come from Node started with each environment in ENVIRONMENTS.
"use strict";

function patterns() {
  const locales = ["en", "en-GB", "en-IN", "en-AU", "en-150", "en-US-u-va-posix", "de", "de-CH", "de-AT-u-co-phonebk", "fr", "fr-CA", "es", "es-MX",
    "es-419", "es-US", "it", "pt", "pt-PT", "pt-AO", "nl", "sv", "da", "nb", "nn", "no", "fi", "is", "pl", "cs", "sk", "sl", "hr", "sr", "sr-Latn",
    "sr-ME", "bs-Cyrl", "ru", "uk", "be", "bg", "mk", "el", "tr", "az", "kk", "ka", "hy", "he", "iw", "ar", "fa", "ur", "hi", "bn", "ta", "te",
    "th", "vi", "id", "ms", "ja", "zh", "zh-Hant", "zh-TW", "zh-HK", "yue", "ko", "mn", "my", "km", "lo", "am", "sw", "zu", "yo", "ha", "ga",
    "cy", "eu", "ca", "gl", "lt", "lv", "et", "hu", "ro", "sq", "af", "fil", "ps", "ne", "si", "ff-Adlm", "ks-Deva", "pa-Arab", "uz-Cyrl", "vai",
    "ii", "chr", "haw", "ceb", "kok-Latn", "sat"];
  const items = ["A", "B", "C", "D"];
  const lists = {};
  for (const locale of locales) {
    const texts = [];
    for (const type of ["conjunction", "disjunction", "unit"]) {
      for (const style of ["long", "short", "narrow"]) {
        const format = new Intl.ListFormat(locale, { type, style });
        texts.push([2, 4].map((count) => format.format(items.slice(0, count))).join("|"));
      }
    }
    lists[locale] = texts.join(" / ");
  }
  const parts = [
    new Intl.ListFormat("de").formatToParts(["", "b", ""]),
    new Intl.ListFormat("de").formatToParts(["a", "", "c"]),
    new Intl.ListFormat("zh", { type: "unit", style: "narrow" }).formatToParts(["a", "b", "c"]),
    new Intl.ListFormat("ar", { type: "disjunction" }).formatToParts(["a", "b", "c", "d"]),
    new Intl.ListFormat("th").formatToParts(["a", "b", "c"]),
    new Intl.ListFormat("ja", { style: "short" }).formatToParts(["x"]),
  ];
  return { lists, parts, empty: new Intl.ListFormat("fr").format([]) };
}

function contextual() {
  const words = ["iglesia", "Iglesia", "hielo", "Hiato", "hi", "hie", "ostra", "Oso", "8", "80", "11", "11 de", "110", "horno", "Hotel", "y"];
  const spanish = {};
  for (const type of ["conjunction", "disjunction", "unit"]) {
    for (const style of ["long", "short", "narrow"]) {
      const format = new Intl.ListFormat("es", { type, style });
      spanish[`${type} ${style}`] = words.map((word) => `${format.format(["a", word])} / ${format.format(["a", "b", word])}`).join(" | ");
    }
  }
  const hebrew = new Intl.ListFormat("he");
  return {
    spanish,
    spanishParts: new Intl.ListFormat("es-MX", { type: "disjunction" }).formatToParts(["a", "b", "ostra"]),
    spanishFirst: new Intl.ListFormat("es").format(["iglesia", "b"]),
    hebrew: ["\u05d1", "b", "1", "", " ", "\u05b0", "\ufb1d", "\u{10900}", "\u05d1x", "x\u05d1"].map((word) => hebrew.format(["\u05d0", word])),
    hebrewEnd: hebrew.format(["\u05d0", "\u05d1", "c"]),
    hebrewParts: hebrew.formatToParts(["\u05d0", "c"]),
    hebrewOr: new Intl.ListFormat("iw", { type: "disjunction" }).format(["\u05d0", "c"]),
  };
}

function resolution() {
  const requests = ["en-US", "en-ZZ", "EN-gb", "de-CH-1996", "de-DE-u-co-phonebk", "en-US-u-va-posix", "en-u-va-posix", "en-US-posix",
    "en-u-ca-gregory-va-posix", "en-u-va-posix-ca-gregory", "sr-Latn-ME", "sr-Cyrl-BA", "zh-Hant-MO", "zh-Hans-HK", "zh-CN", "zh-TW", "zh-SG",
    "pa-PK", "uz-AF", "az-IR", "iw", "in", "ji", "mo", "sh", "tl", "no", "no-bok", "nb-SJ", "fil", "art-lojban", "zh-min-nan", "i-klingon",
    "sgn-be-fr", "en-GB-oed", "ja-Latn-hepburn-heploc", "hy-arevela", "und-SU", "ru-SU", "en-x-private", "x-private", "en-a-bc-u-ca-x",
    "es-ES-u-tz-aqams", "en-u-ms-imperial", "de-u-kn-true", "qaa", "tlh", "cmn", "yue-Hans", "ks-Arab-IN", "ff-Latn-SN", "kok-Latn-IN"];
  const resolve = (tag, localeMatcher) => {
    try {
      return new Intl.ListFormat(tag, { localeMatcher }).resolvedOptions().locale;
    } catch (error) {
      return `${error.name}: ${error.message}`;
    }
  };
  const resolved = {};
  for (const localeMatcher of ["lookup", "best fit"]) resolved[localeMatcher] = requests.map((tag) => resolve(tag, localeMatcher));
  return {
    resolved,
    lists: [
      new Intl.ListFormat(["zz", "fr-CA", "de"]).resolvedOptions().locale,
      new Intl.ListFormat({ length: 2, 0: "zz", 1: { toString: () => "ja-JP" } }).resolvedOptions().locale,
      new Intl.ListFormat("de", { localeMatcher: "lookup", type: "unit", style: "narrow" }).resolvedOptions(),
    ],
    supported: [
      Intl.ListFormat.supportedLocalesOf(["zz", "fr-CA", "fr-CA", "de-u-ca-buddhist", "EN-us", "en-US-u-va-posix", "iw", "und"]),
      Intl.ListFormat.supportedLocalesOf("sr-Latn-ME", { localeMatcher: "lookup" }),
      Intl.ListFormat.supportedLocalesOf([]),
      Intl.ListFormat.supportedLocalesOf(),
    ],
  };
}

function errors() {
  const L = Intl.ListFormat;
  const outcome = (fn) => {
    try {
      return JSON.stringify(fn());
    } catch (error) {
      return `${error.constructor.name}: ${error.message}`;
    }
  };
  const iterable = (next, extra = {}) => ({ [Symbol.iterator]: () => ({ next, ...extra }) });
  class Custom {}
  const values = [5, -0, 1.5, 10n, true, undefined, null, Symbol("q"), {}, [1, 2], new Custom(), Object.create(null), new Date(0),
    new Error("m"), new TypeError(""), /re/g, new Map(), new String("s"), Object(Symbol("w")), { [Symbol.toStringTag]: "Tag" },
    new Proxy({}, {}), Promise.resolve(), new Uint8Array(2), Math, JSON, { constructor: 5 }, { constructor: { name: "X" } },
    Object.create(Custom.prototype), { name: "N", message: "M" }, function named(a) { return a; }];
  let step = 0;
  const closed = [];
  const cases = [
    () => L(),
    () => new L("en", 5),
    () => new L("en", null),
    () => new L("en", { type: "foo" }),
    () => new L("en", { style: "foo" }),
    () => new L("en", { localeMatcher: "foo" }),
    () => new L("en", { type: Symbol("t") }),
    () => new L("en", { type: { toString: () => "unit" } }).resolvedOptions(),
    () => new L(5).resolvedOptions(),
    () => new L([5]),
    () => new L([null]),
    () => new L(null),
    () => new L(""),
    () => new L("en_US"),
    () => new L("de-1996-1996"),
    () => new L("en-u-ca-gregory-u-nu-latn"),
    () => L.supportedLocalesOf("en", null),
    () => L.supportedLocalesOf("en", { localeMatcher: "x" }),
    () => [L.length, L.name, L.supportedLocalesOf.length, L.prototype.format.length, L.prototype.formatToParts.length, L.prototype.resolvedOptions.length],
    () => Object.getOwnPropertyNames(L.prototype),
    () => Object.prototype.toString.call(new L()),
    () => Object.getOwnPropertyDescriptor(L.prototype, Symbol.toStringTag),
    () => Object.getOwnPropertyDescriptor(L, "prototype"),
    () => {
      const descriptor = Object.getOwnPropertyDescriptor(Intl, "ListFormat");
      return [descriptor.value === L, descriptor.writable, descriptor.enumerable, descriptor.configurable];
    },
    () => Object.getOwnPropertyDescriptor(L.prototype, "format"),
    () => Object.keys(new L().resolvedOptions()),
    () => new L("en").format("abc"),
    () => new L("en").format(new Set(["a", "b"])),
    () => new L("en").format(["a", , "c"]),
    () => new L("en").format({ [Symbol.iterator]: undefined }),
    () => new L("en").format({ [Symbol.iterator]: 5 }),
    () => new L("en").format({ [Symbol.iterator]: () => 5 }),
    () => new L("en").format({ [Symbol.iterator]: () => ({}) }),
    () => new L("en").format(iterable(() => 5)),
    () => new L("en").format(iterable(() => ({ done: true }))),
    () => new L("en").format(iterable(() => ({ done: false, get value() { throw new Error("value"); } }))),
    () => new L("en").format(iterable(() => ({ done: false, value: step++ === 0 ? "a" : 1 }), { return: () => closed.push("return") })),
    () => closed,
    () => new L("en").format(iterable(() => ({ done: false, value: 1 }), { return: () => { throw new Error("close"); } })),
    () => {
      const log = [];
      const proxy = new Proxy(["a", "b"], { get: (target, key, receiver) => (log.push(String(key)), Reflect.get(target, key, receiver)) });
      return [new L("en").format(proxy), log];
    },
    () => {
      const saved = Array.prototype[Symbol.iterator];
      Array.prototype[Symbol.iterator] = function* replaced() { yield "x"; };
      try {
        return new L("en").format(["a", "b"]);
      } finally {
        Array.prototype[Symbol.iterator] = saved;
      }
    },
    () => {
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
    () => {
      const log = [];
      Object.prototype.return = () => log.push("return");
      try {
        return [outcome(() => new L("en").format(["a", 1])), log];
      } finally {
        delete Object.prototype.return;
      }
    },
    () => new L("en").format(Object.defineProperty(["a", "b"], 1, { get() { throw new Error("getter"); } })),
    () => {
      const list = ["a", "b", "c"];
      Object.defineProperty(list, 0, { get: () => ((list.length = 1), "x") });
      return new L("en").format(list);
    },
    ...[5, -0, true, 5n, {}, Symbol("x"), null, "", 1.5].map((value) => () => new L("en").format(value)),
    ...values.map((value) => () => new L("en").format(["x", value])),
    ...values.map((value) => () => L.prototype.formatToParts.call(value, [])),
    () => {
      class Sub extends L {}
      const sub = new Sub("de");
      return [sub instanceof L, sub.format(["a", "b"]), Object.getPrototypeOf(sub) === Sub.prototype];
    },
  ];
  return cases.map(outcome);
}

function defaultLocale() {
  const format = new Intl.ListFormat();
  return [format.resolvedOptions().locale, format.format(["A", "B", "C"]), new Intl.ListFormat(undefined, { type: "disjunction" }).format(["A", "B"])];
}

const ENVIRONMENTS = [{ LANG: "de_DE.UTF-8" }, { LANG: "C" }, { LANG: "C.UTF-8" }, { LANG: "POSIX" }, { LANG: "" }, {},
  { LC_ALL: "fr_FR.UTF-8", LANG: "de_DE" }, { LC_MESSAGES: "es_ES", LANG: "de_DE" }, { LC_ALL: "", LANG: "de_DE" }, { LC_CTYPE: "fr_FR" },
  { LANG: "sr_RS@latin" }, { LANG: "zh_TW.Big5" }, { LANG: "zh_Hant" }, { LANG: "pt_FR" }, { LANG: "es_JP" }, { LANG: "pa_PK" },
  { LANG: "zh@guoyu_no" }, { LANG: "iw_IL" }, { LANG: "nn_NO@nynorsk" }, { LANG: "en_US_POSIX" }, { LANG: "ja_JP.eucJP@calendar=japanese" },
  { LANG: "i-klingon" }, { LANG: "de-u-co-phonebk-x-1" }, { LANG: "en_US@va=posix" }, { LANG: "es_ES_8" }, { LANG: "yue_CN" },
  { LANG: "ca_ES@valencia" }, { LANG: "en-a-b" }];

module.exports = { patterns, contextual, resolution, errors, defaultLocale, ENVIRONMENTS };

if (require.main === module) {
  const { execFileSync } = require("node:child_process");
  const { writeFileSync } = require("node:fs");
  const path = require("node:path");
  if (process.argv[2] === "--default-locale") {
    process.stdout.write(JSON.stringify(defaultLocale()));
  } else {
    const run = (env) => JSON.parse(execFileSync(process.execPath, [__filename, "--default-locale"], { env, encoding: "utf8" }));
    const golden = {
      node: process.version,
      icu: process.versions.icu,
      patterns: patterns(),
      contextual: contextual(),
      resolution: resolution(),
      errors: errors(),
      defaultLocale: ENVIRONMENTS.map((env) => [env, run(env)]),
    };
    writeFileSync(path.join(__dirname, "node.json"), `${JSON.stringify(golden, null, "\t")}\n`);
  }
}
