// The locale data part of gen-intl-list-format.mjs: ICU's alias tables (metadata.res), the
// keyword values ICU rewrites (keyTypeData.res, applied as V8 does), the likely regions that
// choose among the replacements of a deprecated region such as SU, and the legacy locale ID tables
// ICU uses for the default locale it reads from the environment.
import { readBundle } from "./icu-bundles.mjs";
import { cArray, cPairs } from "./icu-source.mjs";

const WELL_FORMED_VALUE = /^[a-z0-9]{3,8}(?:-[a-z0-9]{3,8})*$/;

const joined = (entries) => entries.map(([key, value]) => `${key}:${value.replaceAll(" ", "+")}`).join(" ");

/** Language alias keys AliasReplacer can build: language[_REGION][_variant] or und_variant. */
function matchableLanguageKey(key) {
  const [language, ...rest] = key.split("_");
  if (!/^(?:[a-z]{2,3}|[a-z]{5,8})$/.test(language)) return false;
  let index = 0;
  if (index < rest.length && /^(?:[A-Z]{2}|[0-9]{3})$/.test(rest[index])) index++;
  if (index < rest.length && /^[a-z0-9]{4,8}$/.test(rest[index])) index++;
  return index === rest.length && (language !== "und" || (rest.length === 1 && !/^[A-Z0-9]/.test(rest[0])));
}

/** The canonical value Node gives `value` of key `key` (an extension "u" or "t" key). */
function canonicalValue(singleton, key, value) {
  try {
    const tag = Intl.getCanonicalLocales(`und-${singleton}-${key}-${value}`)[0];
    const rest = tag.slice(`und-${singleton}-${key}`.length);
    return rest === "" ? "" : rest.slice(1);
  } catch {
    return null;
  }
}

/** keyTypeData with its "/ICUDATA/bundle/path" alias tables (the timezone ones) followed. */
function keyTypeTables(icu) {
  const keyTypes = readBundle(icu, "keyTypeData");
  const resolve = (table) => {
    const resolved = {};
    for (const [key, value] of Object.entries(table)) {
      if (typeof value?.alias !== "string") resolved[key] = value;
      else {
        const [, , bundle, ...path] = value.alias.split("/");
        resolved[key] = path.reduce((node, name) => node[name], readBundle(icu, bundle));
      }
    }
    return resolved;
  };
  return { keyMap: keyTypes.keyMap, typeMap: resolve(keyTypes.typeMap), typeAlias: resolve(keyTypes.typeAlias), bcpTypeAlias: resolve(keyTypes.bcpTypeAlias) };
}

function keywordValues(keyTypes) {
  const { keyMap, typeMap, typeAlias, bcpTypeAlias } = keyTypes;
  const entries = new Map();
  for (const [legacyKey, bcp] of Object.entries(keyMap)) {
    const key = bcp || legacyKey;
    const singleton = /^[a-z][0-9]$/.test(key) ? "t" : "u";
    // "true" and "yes" drop out of every key, which intl_locale.js does without the table.
    const candidates = new Set(["no", "false"]);
    for (const [legacy, value] of Object.entries(typeMap[legacyKey] ?? {})) {
      candidates.add(legacy.toLowerCase());
      if (value) candidates.add(value.toLowerCase());
    }
    for (const alias of Object.keys(typeAlias[legacyKey] ?? {})) candidates.add(alias.toLowerCase());
    for (const alias of Object.keys(bcpTypeAlias[key] ?? {})) candidates.add(alias.toLowerCase());
    for (const value of candidates) {
      if (!WELL_FORMED_VALUE.test(value)) continue;
      const result = canonicalValue(singleton, key, value);
      if (result !== null && result !== value) entries.set(`${singleton === "t" ? "t." : ""}${key}:${value}`, result);
    }
  }
  return [...entries].sort();
}

const maximizedRegion = (tag) => {
  try {
    return new Intl.Locale(tag).maximize().region ?? "";
  } catch {
    return "";
  }
};

function* letters(length) {
  const codes = new Array(length).fill(0);
  for (;;) {
    yield String.fromCharCode(...codes.map((code) => 97 + code));
    let index = length - 1;
    while (index >= 0 && ++codes[index] === 26) codes[index--] = 0;
    if (index < 0) return;
  }
}

/** Likely regions that make AliasReplacer pick a replacement other than the first one. */
function likelyRegions(territories) {
  const relevant = new Set();
  for (const replacement of territories.values()) {
    const regions = replacement.split(" ");
    for (const region of regions.slice(1)) relevant.add(region);
  }
  const keep = (region) => (relevant.has(region) ? region : "");
  const entries = [];
  // A script only changes a known language's likely region when ICU's likely data lists it, and
  // ICU has a name or an und_Script entry for every such script; others fall back to en-Xxxx-US.
  const names = new Intl.DisplayNames(["en"], { type: "script" });
  const scripts = [];
  for (const lower of letters(4)) {
    const script = lower[0].toUpperCase() + lower.slice(1);
    const region = maximizedRegion(`und-${script}`);
    const listed = names.of(script) !== script || new Intl.Locale(`und-${script}`).maximize().toString() !== `en-${script}-US`;
    if (listed) scripts.push(script);
    if (keep(region)) entries.push([`und_${script}`, region]);
  }
  for (const length of [2, 3]) {
    for (const language of letters(length)) {
      const region = maximizedRegion(language);
      if (!region) continue;
      if (keep(region)) entries.push([language, region]);
      for (const script of scripts) {
        const withScript = keep(maximizedRegion(`${language}-${script}`));
        if (withScript !== keep(region)) entries.push([`${language}_${script}`, withScript]);
      }
    }
  }
  return entries.sort((a, b) => (a[0] < b[0] ? -1 : 1));
}

export function localeData(icu) {
  const { alias } = readBundle(icu, "metadata");
  const replacements = (table) => Object.entries(table).map(([key, value]) => [key, value.replacement]);
  const languages = replacements(alias.language).filter(([key]) => matchableLanguageKey(key));
  const territories = replacements(alias.territory).filter(([key]) => /^(?:[A-Z]{2}|[0-9]{3})$/.test(key));
  const keyTypes = keyTypeTables(icu);
  return `// languages, scripts, territories, variants, subdivisions: ICU alias "key:replacement" pairs, "+"
// between several replacements. keywords: "key:value:canonical" for -u- keys (-t- keys as "t.key"),
// an empty canonical value when the value is left out. likely: likely regions, by language,
// language_Script, or und_Script, of the regions that pick a non-first deprecated replacement.
module.exports = {
  languages: ${JSON.stringify(joined(languages))},
  scripts: ${JSON.stringify(joined(replacements(alias.script)))},
  territories: ${JSON.stringify(joined(territories))},
  variants: ${JSON.stringify(joined(replacements(alias.variant)))},
  subdivisions: ${JSON.stringify(joined(replacements(alias.subdivision)))},
  keywords: ${JSON.stringify(joined(keywordValues(keyTypes)))},
  likely: ${JSON.stringify(joined(likelyRegions(new Map(territories))))},
};
`;
}

/** The first `to` entry for each `from` entry that differs from it (ICU's two-pass _findIndex). */
function renames(from, to) {
  const map = new Map();
  from.forEach((code, index) => {
    if (code !== null && !map.has(code)) map.set(code, to[index]);
  });
  return [...map].filter(([code, renamed]) => code !== renamed);
}

/** The tables of uloc.cpp and uloc_tag.cpp that turn a POSIX locale ID into a language tag. */
export function defaultLocaleData(uloc, ulocTag) {
  return `// languages3, regions3: three-letter codes uloc.cpp shortens. canonicalIds: its CANONICALIZE_MAP.
// deprecatedLanguages, deprecatedRegions, legacyTags, redundantTags: the uloc_tag.cpp tables, in
// order (legacy and redundant tags match case-insensitively as prefixes).
module.exports = {
  languages3: ${JSON.stringify(joined(renames(cArray(uloc, "LANGUAGES_3"), cArray(uloc, "LANGUAGES"))))},
  regions3: ${JSON.stringify(joined(renames(cArray(uloc, "COUNTRIES_3"), cArray(uloc, "COUNTRIES"))))},
  canonicalIds: ${JSON.stringify(joined(cPairs(uloc, "CANONICALIZE_MAP")))},
  deprecatedLanguages: ${JSON.stringify(joined(cPairs(ulocTag, "DEPRECATEDLANGS")))},
  deprecatedRegions: ${JSON.stringify(joined(cPairs(ulocTag, "DEPRECATEDREGIONS")))},
  legacyTags: ${JSON.stringify(joined(cPairs(ulocTag, "LEGACY")))},
  redundantTags: ${JSON.stringify(joined(cPairs(ulocTag, "REDUNDANT")))},
};
`;
}
