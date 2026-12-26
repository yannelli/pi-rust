// internal/intl_locale: locale lists as V8 canonicalizes and matches them for Intl (ECMA-402
// CanonicalizeLocaleList, LookupMatcher, and BestAvailableLocale; V8 runs best fit as lookup).
// Tags go through ICU 78's parser checks and Locale::canonicalize with its alias data.

const LEGACY_LANGUAGES = ["in", "iw", "ji", "jw", "mo", "sh", "tl", "no"];
const BAD_LOCALE = "Incorrect locale information provided";
let tables;

/** A map from "key:value" entries separated by spaces (keys may hold ":"), "+" standing for a space in values. */
function pairs(text) {
  const map = new Map();
  text.split(" ").forEach((entry) => {
    const at = entry.lastIndexOf(":");
    map.set(entry.slice(0, at), entry.slice(at + 1).replaceAll("+", " "));
  });
  return map;
}

function load() {
  if (tables !== undefined) return tables;
  const data = require("internal/intl_locale_data");
  tables = {
    languages: pairs(data.languages),
    scripts: pairs(data.scripts),
    territories: pairs(data.territories),
    variants: pairs(data.variants),
    subdivisions: pairs(data.subdivisions),
    keywords: pairs(data.keywords),
    likely: pairs(data.likely),
  };
  return tables;
}

const isAlpha = (text, min, max) => text.length >= min && text.length <= max && /^[A-Za-z]+$/.test(text);
const isAlnum = (text, min, max) => text.length >= min && text.length <= max && /^[A-Za-z0-9]+$/.test(text);
const isLanguage = (text) => isAlpha(text, 2, 3) || isAlpha(text, 5, 8);
const isScript = (text) => isAlpha(text, 4, 4);
const isRegion = (text) => isAlpha(text, 2, 2) || /^[0-9]{3}$/.test(text);
const isVariant = (text) => isAlnum(text, 5, 8) || /^[0-9][A-Za-z0-9]{3}$/.test(text);
const isSingleton = (text) => isAlnum(text, 1, 1);

// V8's JSLocale::StartsWithUnicodeLanguageId, splitting like std::getline (no trailing empty part).
function startsWithLanguageId(tag) {
  const tokens = tag === "" ? [] : tag.split("-");
  if (tokens.at(-1) === "") tokens.pop();
  if (tokens.length === 0 || !isLanguage(tokens[0])) return false;
  if (tokens.length === 1 || isSingleton(tokens[1])) return true;
  let index = 1;
  if (isScript(tokens[index]) && ++index === tokens.length) return true;
  if (isRegion(tokens[index])) index++;
  for (; index < tokens.length; index++) {
    if (isSingleton(tokens[index])) return true;
    if (!isVariant(tokens[index])) return false;
  }
  return true;
}

const title = (text) => text[0].toUpperCase() + text.slice(1);

// ICU stores the variant field in at most 179 ASCII bytes including separators.
function addVariant(locale, variant) {
  if (locale.variants.includes(variant)) return false;
  locale.variants.push(variant);
  return locale.variants.join("_").length <= 179;
}

// ICU promotes the tail of -x-...-lvariant to sorted locale variants.
function privateVariants(locale, subtags, start) {
  if (start === subtags.length) return false;
  for (let i = start; i < subtags.length; i++) {
    if (!isAlnum(subtags[i], 1, 8) || !addVariant(locale, subtags[i])) return false;
  }
  const variants = locale.variants.sort();
  const first = variants.findIndex((part) => part.length === 1);
  if (first < 0 || first === variants.length - 1) return variants.every(isVariant);
  // ICU reparses a locale ID with a singleton as BCP 47 unless it already has keywords.
  if (locale.keywords.size || locale.attributes.length || locale.transform || locale.others.size) return false;
  if (!locale.language) {
    // With no language the legacy ID parser only recognizes -t-, -u- and -x-.
    if ((!locale.script && !locale.region) || !first || !"tux".includes(variants[first])) return false;
    variants.length = first;
    return variants.every(isVariant);
  }
  const head = locale.language + (locale.script ? "-" + locale.script : "");
  const id = head + "-" + (locale.region ?? "") + "-" + variants.join("-");
  const parsed = require("internal/intl_default_locale").forLanguageTag(id);
  locale.variants = parsed.variants.map((part) => part.toLowerCase());
  locale.privateUse = parsed.privateUse || null;
  for (const entry of parsed.extensions) {
    const key = entry[0], value = entry[1];
    if (key === "u") {
      if (!parseUnicode(locale, value.split("-"))) return false;
    } else if (key === "t") {
      if (!parseTransform(locale, value.split("-"))) return false;
    } else locale.others.set(key, value);
  }
  return true;
}

// ICU's forLanguageTag on a lowercase tag: the parts of a structurally valid tag, or null.
function parse(tag) {
  const subtags = tag.split("-");
  if (subtags.includes("")) return null;
  const locale = { language: subtags[0], script: null, region: null, variants: [], keywords: new Map(),
    attributes: [], transform: null, others: new Map(), privateUse: null };
  if (locale.language === "und") locale.language = null;
  let index = 1;
  if (index < subtags.length && isScript(subtags[index])) locale.script = title(subtags[index++]);
  if (index < subtags.length && isRegion(subtags[index])) locale.region = subtags[index++].toUpperCase();
  while (index < subtags.length && isVariant(subtags[index])) {
    if (!addVariant(locale, subtags[index++])) return null;
  }
  const seen = new Set();
  while (index < subtags.length) {
    const singleton = subtags[index++];
    if (!isSingleton(singleton) || seen.has(singleton)) return null;
    seen.add(singleton);
    const start = index;
    if (singleton === "x") {
      while (index < subtags.length) {
        if (subtags[index].startsWith("lvariant")) return privateVariants(locale, subtags, index + 1) ? locale : null;
        if (!isAlnum(subtags[index++], 1, 8)) return null;
      }
      if (index === start) return null;
      locale.privateUse = subtags.slice(start).join("-");
      break;
    }
    while (index < subtags.length && subtags[index].length > 1) {
      if (!isAlnum(subtags[index], 2, 8)) return null;
      index++;
    }
    const parts = subtags.slice(start, index);
    if (parts.length === 0) return null;
    if (singleton === "u" ? !parseUnicode(locale, parts) : singleton === "t" ? !parseTransform(locale, parts) : false) return null;
    if (singleton !== "u" && singleton !== "t") locale.others.set(singleton, parts.join("-"));
  }
  return locale;
}

function parseUnicode(locale, parts) {
  let index = 0;
  for (; index < parts.length && parts[index].length > 2; index++) {
    if (!locale.attributes.includes(parts[index])) locale.attributes.push(parts[index]);
  }
  while (index < parts.length) {
    const key = parts[index++];
    if (!/^[a-z0-9][a-z]$/.test(key)) return false;
    const start = index;
    while (index < parts.length && parts[index].length > 2) index++;
    if (!locale.keywords.has(key)) locale.keywords.set(key, parts.slice(start, index).join("-"));
  }
  return true;
}

function parseTransform(locale, parts) {
  let index = 0;
  let language = null;
  if (isLanguage(parts[0])) {
    index = 1;
    if (index < parts.length && isScript(parts[index])) index++;
    if (index < parts.length && isRegion(parts[index])) index++;
    while (index < parts.length && isVariant(parts[index])) index++;
    language = parts.slice(0, index).join("-");
  }
  const fields = [];
  while (index < parts.length) {
    const key = parts[index++];
    if (!/^[a-z][0-9]$/.test(key)) return false;
    const start = index;
    while (index < parts.length && isAlnum(parts[index], 3, 8)) index++;
    if (index === start) return false;
    fields.push([key, parts.slice(start, index).join("-")]);
  }
  locale.transform = { language, fields };
  return true;
}

// ICU's likely region for a language and script, reduced to the regions that pick a replacement
// other than the first one in a territory alias.
function likelyRegion(language, script) {
  const { likely } = load();
  if (language === null) return (script && likely.get(`und_${script}`)) || "";
  if (script && likely.has(`${language}_${script}`)) return likely.get(`${language}_${script}`);
  return likely.get(language) || "";
}

// ICU's AliasReplacer over the language, script, region, and variants of `locale`.
function replaceAliases(locale) {
  const { languages, scripts, territories, variants: variantMap } = load();
  const notEmpty = (text) => text !== null && text !== undefined && text !== "";
  const same = (a, b) => (a ?? null) === (b ?? null);
  const pick = (input, type, replacement) => (notEmpty(replacement) ? (input === null ? replacement : input) : type === null ? input : null);
  const variants = locale.variants.sort();
  const replaceLanguage = (checkLanguage, checkRegion, checkVariants) => {
    if ((checkRegion && locale.region === null) || (checkVariants && variants.length === 0)) return false;
    const count = checkVariants ? variants.length : 1;
    for (let index = 0; index < count; index++) {
      let variant = checkVariants ? variants[index] : null;
      if (variant !== null && variant.length < 4) variant = null;
      const region = checkRegion ? locale.region : null;
      let key = checkLanguage ? (locale.language ?? "") : "und";
      if (notEmpty(region)) key += `_${region}`;
      if (notEmpty(variant)) key += `_${variant}`;
      const replacement = languages.get(key);
      if (replacement === undefined) continue;
      const fields = replacement.split("_");
      let language = fields.shift();
      let script = fields[0]?.length === 4 ? fields.shift() : undefined;
      let newRegion = fields[0] !== undefined && fields[0].length <= 3 ? fields.shift() : undefined;
      let newVariant = fields[0];
      language = language === "und" ? locale.language : language;
      script = pick(locale.script, null, script);
      newRegion = pick(locale.region, region, newRegion);
      newVariant = pick(variant, variant, newVariant);
      if (same(locale.language, language) && same(locale.script, script) && same(locale.region, newRegion) &&
        same(variant, newVariant)) continue;
      Object.assign(locale, { language, script, region: newRegion });
      if (variant !== null) {
        if (notEmpty(newVariant)) variants[index] = newVariant;
        else variants.splice(index, 1);
      }
      return true;
    }
    return false;
  };
  const replaceTerritory = () => {
    const replacement = locale.region === null ? undefined : territories.get(locale.region);
    if (replacement === undefined) return false;
    let region = replacement;
    if (replacement.includes(" ")) {
      const likely = likelyRegion(locale.language, locale.script);
      const found = likely ? replacement.indexOf(likely) : -1;
      region = found >= 0 ? replacement.slice(found, found + likely.length) : replacement.slice(0, replacement.indexOf(" "));
    }
    locale.region = region;
    return true;
  };
  const replaceScript = () => {
    const replacement = locale.script === null ? undefined : scripts.get(locale.script);
    if (replacement === undefined || replacement === locale.script) return false;
    locale.script = replacement;
    return true;
  };
  const replaceVariant = () => {
    for (let index = 0; index < variants.length; index++) {
      const replacement = variantMap.get(variants[index]);
      if (replacement === undefined || replacement === variants[index]) continue;
      const old = variants[index];
      variants[index] = replacement;
      // ICU's special case: hepburn-heploc becomes alalc97.
      if (old === "heploc" && variants.includes("hepburn")) variants.splice(variants.indexOf("hepburn"), 1);
      return true;
    }
    return false;
  };
  while (replaceLanguage(true, true, true) || replaceLanguage(true, true, false) || replaceLanguage(true, false, true) ||
    replaceLanguage(true, false, false) || replaceLanguage(false, false, true) || replaceTerritory() ||
    replaceScript() || replaceVariant());
  locale.variants = variants.sort();
}

function canonicalValue(key, value) {
  const replacement = load().keywords.get(`${key}:${value}`);
  return replacement === undefined ? value : replacement;
}

function serializeLanguageId(locale) {
  let text = locale.language ?? "und";
  if (locale.script) text += `-${locale.script}`;
  if (locale.region) text += `-${locale.region}`;
  if (locale.variants.length) text += "-" + locale.variants.join("-");
  return text;
}

// ICU's canonicalize of the transformed extension: the source language through the alias data,
// in lowercase, and the fields sorted.
function canonicalTransform(transform) {
  const parts = [];
  if (transform.language !== null) {
    const language = parse(transform.language);
    if (language === null) return null;
    replaceAliases(language);
    if (language.variants.length === 1 && language.variants[0] === "posix") return "";
    parts.push(serializeLanguageId(language).toLowerCase());
  }
  const fields = transform.fields.map((pair) => pair.join("-")).sort();
  fields.forEach((field) => {
    const key = field.slice(0, 2);
    parts.push(`${key}-${canonicalValue(`t.${key}`, field.slice(3))}`);
  });
  return parts.join("-");
}

function serialize(locale) {
  if (locale.variants.length === 1 && locale.variants[0] === "posix") {
    if (!locale.keywords.has("va")) locale.keywords.set("va", "posix");
    locale.variants.length = 0;
  }
  const extensions = [];
  if (locale.transform !== null) {
    const transform = canonicalTransform(locale.transform);
    if (transform === null) return null;
    if (transform) extensions.push(["t", transform]);
  }
  if (locale.attributes.length > 0 || locale.keywords.size > 0) {
    const parts = locale.attributes.sort();
    Array.from(locale.keywords.keys()).sort().forEach((key) => {
      let value = locale.keywords.get(key);
      if (key === "sd" || key === "rg") value = canonicalSubdivision(value);
      if (value === null) return;
      value = canonicalValue(key, value);
      parts.push(value === "true" || value === "yes" || value === "" ? key : `${key}-${value}`);
    });
    if (parts.length > 0) extensions.push(["u", parts.join("-")]);
  }
  locale.others.forEach((value, singleton) => extensions.push([singleton, value]));
  extensions.sort((a, b) => (a[0] < b[0] ? -1 : 1));
  let text = serializeLanguageId(locale);
  extensions.forEach((pair) => { text += "-" + pair.join("-"); });
  if (locale.privateUse !== null) text += `-x-${locale.privateUse}`;
  return text;
}

// ICU's replaceSubdivision: an alias becomes its first replacement, a region gaining "zzzz".
function canonicalSubdivision(value) {
  const replacement = load().subdivisions.get(value);
  if (replacement === undefined) return value;
  const first = replacement.split(" ")[0];
  if (first.length < 2 || first.length > 8) return null;
  return first.length === 2 ? `${first.toLowerCase()}zzzz` : first;
}

const canonicalTags = new Map();

/** V8's Intl::CanonicalizeLanguageTag, remembering recent tags since parsing one takes microseconds. */
function canonicalizeTag(input) {
  let tag = canonicalTags.get(input);
  if (tag === undefined) {
    tag = canonicalizeUncached(input);
    if (canonicalTags.size >= 256) canonicalTags.clear();
    canonicalTags.set(input, tag);
  }
  return tag;
}

function canonicalizeUncached(input) {
  if (!startsWithLanguageId(input)) throw new RangeError(BAD_LOCALE);
  if ((/^[a-z]{2}$/.test(input) && !LEGACY_LANGUAGES.includes(input)) || input === "fil") return input;
  const tag = input.replace(/[A-Z]+/g, (upper) => upper.toLowerCase());
  const locale = parse(tag);
  if (locale !== null) {
    replaceAliases(locale);
    const text = serialize(locale);
    if (text !== null) return text;
  }
  throw new RangeError(`Invalid language tag: ${tag}`);
}

/** ECMA-402 CanonicalizeLocaleList as V8 runs it. */
function canonicalizeLocaleList(locales) {
  if (locales === undefined) return [];
  if (locales === null) throw new TypeError("Cannot convert undefined or null to object");
  if (typeof locales === "string") return [canonicalizeTag(locales)];
  const list = Object(locales);
  const length = Math.min(Math.max(Math.trunc(+list.length) || 0, 0), Number.MAX_SAFE_INTEGER);
  const seen = [];
  for (let index = 0; index < length; index++) {
    if (!(index in list)) continue;
    const value = list[index];
    if (typeof value !== "string" && (value === null || (typeof value !== "object" && typeof value !== "function"))) {
      throw new TypeError("Language ID should be string or object.");
    }
    const tag = canonicalizeTag(`${value}`);
    if (!seen.includes(tag)) seen.push(tag);
  }
  return seen;
}

/** V8's BestAvailableLocale: `locale` or its longest prefix in `available`, or undefined. */
function bestAvailableLocale(available, locale) {
  let candidate = locale;
  for (;;) {
    if (available.has(candidate)) return candidate;
    let position = candidate.lastIndexOf("-");
    if (position < 0) return undefined;
    if (position >= 2 && candidate[position - 2] === "-") position -= 2;
    candidate = candidate.slice(0, position);
  }
}

/** V8's ParseBCP47Locale: the tag without its Unicode extension, and that extension. */
function splitUnicodeExtension(locale) {
  if (locale.length > 1 && locale[1] === "-") return [locale, ""];
  const start = locale.indexOf("-u-");
  if (start < 0) return [locale, ""];
  const privateStart = locale.indexOf("-x-");
  if (privateStart >= 0 && privateStart < start) return [locale, ""];
  let end = locale.length;
  for (let index = start + 1; index < locale.length - 2; index++) {
    if (locale[index] !== "-") continue;
    if (locale[index + 2] === "-") {
      end = index;
      break;
    }
    index += 2;
  }
  return [locale.slice(0, start) + locale.slice(end), locale.slice(start, end)];
}

/** Whether a "-u-..." extension sets va to posix, which ICU keeps as the POSIX variant. */
function hasPosixVariant(extension) {
  const subtags = extension.split("-").slice(2);
  let index = 0;
  while (index < subtags.length && subtags[index].length > 2) index++;
  while (index < subtags.length) {
    const key = subtags[index++];
    const start = index;
    while (index < subtags.length && subtags[index].length > 2) index++;
    if (key === "va" && index === start + 1 && subtags[start] === "posix") return true;
  }
  return false;
}

/**
 * The locale ResolveLocale picks from `available` when no extension keys are relevant, or null
 * when none matches and V8 uses its default locale.
 */
function matchLocale(available, requested) {
  // Index loops: an early exit from for-of would call a user-defined Object.prototype.return.
  for (let index = 0; index < requested.length; index++) {
    const parts = splitUnicodeExtension(requested[index]);
    const match = bestAvailableLocale(available, parts[0]);
    if (match !== undefined) return hasPosixVariant(parts[1]) ? `${match}-u-va-posix` : match;
  }
  return null;
}

/** V8's SupportedLocalesOf for a constructor named `name`, such as "Intl.ListFormat". */
function supportedLocalesOf(name, available, locales, options) {
  const requested = canonicalizeLocaleList(locales);
  if (options === null) throw new TypeError(`${name}.supportedLocalesOf called on null or undefined`);
  if (options !== undefined) getOption(Object(options), "localeMatcher", ["best fit", "lookup"], `${name}.supportedLocalesOf`);
  return requested.filter((locale) => bestAvailableLocale(available, splitUnicodeExtension(locale)[0]) !== undefined);
}

/** V8's GetStringOption: the value of `property` when it is one of `values`, else the first value. */
function getOption(options, property, values, name) {
  const value = options[property];
  if (value === undefined) return values[0];
  if (typeof value === "symbol") throw new TypeError("Cannot convert a Symbol value to a string");
  const text = String(value);
  if (!values.includes(text)) throw new RangeError(`Value ${text} out of range for ${name} options property ${property}`);
  return text;
}

module.exports = { canonicalizeTag, canonicalizeLocaleList, matchLocale, supportedLocalesOf, getOption, pairs };
