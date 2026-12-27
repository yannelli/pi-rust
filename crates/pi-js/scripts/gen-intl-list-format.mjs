// Writes crates/pi-js/src/js/intl_list_data.js and intl_locale_data.js from Node 22 with full ICU:
// the Intl.ListFormat patterns of every locale V8 matches (read back through formatToParts), the
// patterns ICU falls back to for other locales, and the alias, keyword, and likely-region data
// that locale canonicalization uses (read from the ICU data built into the node binary).
//
//   node crates/pi-js/scripts/gen-intl-list-format.mjs
//
// Check the result against Node with check-intl-list-format.mjs.
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { readBundle, readIcuPackage } from "./icu-bundles.mjs";
import { cPairs, cStrings, icuSource } from "./icu-source.mjs";

const OUT = new URL("../src/js/", import.meta.url);
const icu = readIcuPackage(process.execPath);
const COMBOS = [];
for (const type of ["conjunction", "disjunction", "unit"]) {
  for (const style of ["long", "short", "narrow"]) COMBOS.push({ type, style });
}
// Hebrew letters trigger none of ICU's contextual patterns (Spanish e/u, Hebrew vav).
const ITEMS = ["\u05d0", "\u05d1", "\u05d2", "\u05d3"];

const isAvailable = (tag) => {
  try {
    return new Intl.ListFormat(tag, { localeMatcher: "lookup" }).resolvedOptions().locale === tag;
  } catch {
    return false;
  }
};

/** The tag V8 makes of an ICU locale ID in its available locale list. */
function tagOf(id) {
  const tag = id.replaceAll("_", "-");
  try {
    return Intl.getCanonicalLocales(tag === "en-US-POSIX" ? "en-US-u-va-posix" : tag)[0];
  } catch {
    return null;
  }
}

const index = readBundle(icu, "res_index");
const bundleIds = [...Object.keys(index.InstalledLocales), ...Object.keys(index.AliasLocales)];
const candidates = new Set();
for (const id of bundleIds) {
  const tag = tagOf(id);
  if (tag === null) continue;
  candidates.add(tag);
  const locale = new Intl.Locale(tag);
  if (locale.script && locale.region) candidates.add(`${locale.language}-${locale.region}`);
}
const available = [...candidates].filter(isAvailable).sort();

/** The literal text around each element of a formatted list of `count` items. */
function literals(format, count) {
  const out = [];
  let text = "";
  let next = 0;
  for (const part of format.formatToParts(ITEMS.slice(0, count))) {
    if (part.type === "literal") {
      text += part.value;
      continue;
    }
    if (part.value !== ITEMS[next++]) throw new Error("list elements out of order");
    out.push(text);
    text = "";
  }
  out.push(text);
  return out;
}

/** [two, start, middle, end] patterns of one locale, type, and style. */
function patternsOf(locale, combo) {
  const format = new Intl.ListFormat(locale, combo);
  const [two, three, four] = [2, 3, 4].map((count) => literals(format, count));
  if (two[0] || three[0] || four[0] || four[1] !== three[1] || four[3] !== three[2] || four[4] !== three[3]) {
    throw new Error(`${locale} ${combo.type} ${combo.style}: a pattern with a prefix or a start suffix`);
  }
  return [`{0}${two[1]}{1}${two[2]}`, `{0}${three[1]}{1}`, `{0}${four[2]}{1}`, `{0}${three[2]}{1}${three[3]}`];
}

const patterns = new Map();
const sets = new Map();
const records = new Map();
const intern = (map, key) => {
  if (!map.has(key)) map.set(key, map.size);
  return map.get(key);
};
const recordOf = (rows) => intern(records, rows.map((row) => intern(sets, row.map((p) => intern(patterns, p)).join())).join());
const recordByTag = new Map(available.map((tag) => [tag, recordOf(COMBOS.map((combo) => patternsOf(tag, combo)))]));

// Root patterns: what ICU uses for a default locale without data, such as zz_ZZ.
const rootScript = `const combos = ${JSON.stringify(COMBOS)}; const items = ${JSON.stringify(ITEMS)};
const lit = (f, n) => { const o = []; let t = ""; for (const p of f.formatToParts(items.slice(0, n))) { if (p.type === "literal") t += p.value; else { o.push(t); t = ""; } } o.push(t); return o; };
console.log(JSON.stringify(combos.map((c) => { const f = new Intl.ListFormat(undefined, c); const [a, b, d] = [2, 3, 4].map((n) => lit(f, n));
  return ["{0}" + a[1] + "{1}" + a[2], "{0}" + b[1] + "{1}", "{0}" + d[2] + "{1}", "{0}" + b[2] + "{1}" + b[3]]; })));`;
const rootRows = JSON.parse(execFileSync(process.execPath, ["-e", rootScript], { env: { LANG: "zz_ZZ" } }).toString());
const rootRecord = recordOf(rootRows);

// Data of every ICU bundle, for default locales outside the available list, as ICU's
// loadParentsExceptRoot chains them: an alias bundle uses its target, a bundle without list
// patterns its parent (%%Parent, else the ID without its last field).
const chop = (id) => (id.includes("_") ? id.slice(0, id.lastIndexOf("_")) : "");
const bundleRecord = new Map();
function effectiveRecord(id) {
  if (id === "root" || id === "") return rootRecord;
  if (bundleRecord.has(id)) return bundleRecord.get(id);
  let record;
  const bundle = icu.has(`${id}.res`) ? readBundle(icu, id) : null;
  if (bundle?.["%%ALIAS"]) record = effectiveRecord(bundle["%%ALIAS"]);
  else if (bundle?.listPattern) {
    record = recordByTag.get(tagOf(id));
    if (record === undefined) throw new Error(`${id} has list patterns but V8 does not list it`);
  } else if (bundle?.["%%ParentIsRoot"] !== undefined) record = rootRecord;
  else if (bundle?.["%%Parent"]) record = effectiveRecord(bundle["%%Parent"]);
  else record = effectiveRecord(chop(id));
  bundleRecord.set(id, record);
  return record;
}
for (const id of bundleIds) effectiveRecord(id);

// Available tags with their records; a tag without one inherits from its BestAvailableLocale prefix.
const parentTag = (tag) => {
  let position = tag.lastIndexOf("-");
  if (position < 0) return null;
  if (position >= 2 && tag[position - 2] === "-") position -= 2;
  const parent = tag.slice(0, position);
  return recordByTag.has(parent) ? parent : parentTag(parent);
};
const localeEntries = available.map((tag) => {
  const parent = parentTag(tag);
  return parent !== null && recordByTag.get(parent) === recordByTag.get(tag) ? tag : `${tag}:${recordByTag.get(tag).toString(36)}`;
});

// Every bundle ID, with ":<record>" unless its nearest existing truncation has the same data.
const existing = new Set(bundleIds);
const inherited = (id) => {
  for (let parent = chop(id); parent !== ""; parent = chop(parent)) if (existing.has(parent)) return bundleRecord.get(parent);
  return rootRecord;
};
const bundleEntries = [...bundleIds].sort().map((id) => (inherited(id) === bundleRecord.get(id) ? id : `${id}:${bundleRecord.get(id).toString(36)}`));

// uresbund.cpp's fallback for a missing bundle: CLDR parent locales and default scripts.
const fallbackSource = await icuSource("localefallback_data.h");
const tablePairs = (table, keys, values) => cPairs(fallbackSource, table).map(([key, value]) => [keys(key), values(value)]);
const ids = cStrings(fallbackSource, "parentLocaleChars");
const parents = tablePairs("parentLocaleTable", ids, ids).filter(([id]) => !existing.has(id));
const languages = new Set(bundleIds.map((id) => id.split("_")[0]));
const scripts = tablePairs("defaultScriptTable", cStrings(fallbackSource, "dsLocaleIDChars"), cStrings(fallbackSource, "scriptCodeChars"))
  .filter(([id]) => languages.has(id.split("_")[0]));

const base36 = (numbers) => numbers.map((number) => number.toString(36).padStart(2, "0")).join("");
const { node, icu: icuVersion, cldr } = process.versions;
const header = (what) => `// Generated by crates/pi-js/scripts/gen-intl-list-format.mjs from Node ${node} (ICU ${icuVersion}, CLDR
// ${cldr}): ${what}. Do not edit.
`;
const listData = `${header("Intl.ListFormat patterns and available locales")}
// patterns: "{0}<text>{1}<text>". sets: two, start, middle, and end pattern numbers, two base-36
// digits each. records: nine set numbers (conjunction, disjunction, and unit, each long, short,
// and narrow). locales: tags V8 matches, with ":<record>" unless they share their prefix's record.
// For a default locale V8 does not match, ICU's bundle fallback: bundles: every ICU locale ID, with
// ":<record>" unless it has the data of its nearest existing truncation. parents: parent locales
// of IDs without a bundle. scripts: default scripts of languages and language_REGION IDs.
module.exports = {
  icu: ${JSON.stringify(icuVersion)},
  root: ${rootRecord},
  patterns: ${JSON.stringify([...patterns.keys()])},
  sets: ${JSON.stringify(base36([...sets.keys()].flatMap((key) => key.split(",").map(Number))))},
  records: ${JSON.stringify(base36([...records.keys()].flatMap((key) => key.split(",").map(Number))))},
  locales: ${JSON.stringify(localeEntries.join(" "))},
  bundles: ${JSON.stringify(bundleEntries.join(" "))},
  parents: ${JSON.stringify(parents.map((pair) => pair.join(":")).join(" "))},
  scripts: ${JSON.stringify(scripts.map((pair) => pair.join(":")).join(" "))},
};
`;
writeFileSync(new URL("intl_list_data.js", OUT), listData);

const { defaultLocaleData, localeData } = await import("./gen-intl-locale-data.mjs");
writeFileSync(new URL("intl_locale_data.js", OUT), `${header("locale alias, keyword, and likely-region data")}${localeData(icu)}`);
const [uloc, ulocTag] = await Promise.all([icuSource("uloc.cpp"), icuSource("uloc_tag.cpp")]);
writeFileSync(new URL("intl_default_locale_data.js", OUT), `${header("ICU's legacy locale ID tables")}${defaultLocaleData(uloc, ulocTag)}`);
console.log(`${available.length} locales, ${patterns.size} patterns, ${sets.size} sets, ${records.size} records, ${bundleIds.length} bundles`);
