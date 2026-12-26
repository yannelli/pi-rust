// internal/intl_default_locale: the locale V8 falls back to when no requested locale matches.
// ICU reads the user locale on Windows and the startup locale environment elsewhere
// and canonicalizes it as a legacy locale ID (uloc.cpp); V8 turns that into a tag with
// Locale::toLanguageTag, and ResolveLocale parses the tag back with forLanguageTag and drops its
// extensions (uloc_tag.cpp). The functions below port those steps on ASCII locale IDs.
const { pairs } = require("internal/intl_locale");

// U_ILLEGAL_ARGUMENT_ERROR from ICU, such as a language field of 12 or more characters. Node
// aborts on it; pi uses "und".
class IcuFailure extends Error {}

const lower = (text) => text.replace(/[A-Z]+/g, (letters) => letters.toLowerCase());
const upper = (text) => text.replace(/[a-z]+/g, (letters) => letters.toUpperCase());
const title = (text) => upper(text.slice(0, 1)) + lower(text.slice(1));
const isSeparator = (char) => char === "_" || char === "-";
const isTerminator = (char) => char === "." || char === "@";
const isAlnum = (text, min, max) => text.length >= min && text.length <= max && /^[A-Za-z0-9]*$/.test(text);
const isLanguageSubtag = (text) => /^[A-Za-z]{2,8}$/.test(text);
const isRegionSubtag = (text) => /^(?:[A-Za-z]{2}|[0-9]{3})$/.test(text);
const isVariantSubtag = (text) => isAlnum(text, 5, 8) || /^[0-9][A-Za-z0-9]{3}$/.test(text);
const isBcp47Extension = (text) => text.length >= 3 && text[0] === "-" && "tTuUxX".includes(text[1]) && text[2] === "-";

let tables;
function load() {
  if (tables !== undefined) return tables;
  const data = require("internal/intl_default_locale_data");
  const ordered = (text) => text.split(" ").map((entry) => entry.split(":"));
  tables = {
    languages3: pairs(data.languages3),
    regions3: pairs(data.regions3),
    canonicalIds: pairs(data.canonicalIds),
    deprecatedLanguages: pairs(data.deprecatedLanguages),
    deprecatedRegions: pairs(data.deprecatedRegions),
    legacyTags: ordered(data.legacyTags),
    redundantTags: ordered(data.redundantTags),
  };
  return tables;
}

/** ICU's _getVariant after a separator: the uppercase variant fields and the length used. */
function variantField(text) {
  let used = 0;
  let variant = "";
  let first = true;
  let rest = text;
  if (rest === "") return ["", 0];
  for (;;) {
    const next = rest.search(/[.@_-]/);
    // A trailing separator stays part of the variant, as in ICU.
    const finished = next < 0 || next + 1 === rest.length;
    const limit = finished ? rest.length : next;
    used += limit;
    if (used > 179) throw new IcuFailure();
    variant += (first ? "" : "_") + upper(rest.slice(0, limit));
    first = false;
    if (finished) return [variant, used];
    rest = rest.slice(next);
    if (isTerminator(rest[0]) || isBcp47Extension(rest)) return [variant, used];
    rest = rest.slice(1);
    used++;
  }
}

/** ICU's ulocimp_getSubtags: the fields of a legacy locale ID and the text after them. */
function subtags(id) {
  let rest = id;
  if (rest.length === 4 && lower(rest) === "root") rest = "";
  else if (lower(rest.slice(0, 3)) === "und" && (rest.length === 3 || "-_@".includes(rest[3]))) rest = rest.slice(3);
  let length = rest.length >= 2 && "xXiI".includes(rest[0]) && isSeparator(rest[1]) ? 2 : 0;
  while (length < rest.length && !isTerminator(rest[length]) && !isSeparator(rest[length])) {
    if (length === 11) throw new IcuFailure();
    length++;
  }
  let language = lower(rest.slice(0, length));
  if (length >= 2 && isSeparator(rest[1])) language = `${language[0]}-${language.slice(2)}`;
  if (length === 3) language = load().languages3.get(language) ?? language;
  rest = rest.slice(length);
  let script = "";
  if (isSeparator(rest[0] ?? "") && /^[A-Za-z]{4}(?![A-Za-z])/.test(rest.slice(1))) {
    script = title(rest.slice(1, 5));
    rest = rest.slice(5);
  }
  let region = "";
  const field = isSeparator(rest[0] ?? "") ? /^[^._@-]*/.exec(rest.slice(1))[0] : "";
  if (field.length === 2 || field.length === 3) {
    region = upper(field);
    if (region.length === 3) region = load().regions3.get(region) ?? region;
    rest = rest.slice(1 + field.length);
  }
  let variant = "";
  if (isSeparator(rest[0] ?? "") && !isBcp47Extension(rest)) {
    const skip = region === "" && rest.length > 1 && isSeparator(rest[1]) ? 2 : 1;
    const field = variantField(rest.slice(skip));
    if (field[1] > 0) {
      variant = field[0];
      rest = rest.slice(skip + field[1]);
    }
  }
  return { language, script, region, variant, rest };
}

/** ICU's test for an ID that _canonicalize parses as a language tag: a one-character subtag. */
function hasBcp47Extension(id) {
  if (id.includes("@")) return false;
  let shortest = id.length;
  let current = 0;
  let reset = true;
  for (const char of id) {
    if (!isSeparator(char)) {
      if (reset) current = 0;
      reset = false;
      current++;
    } else {
      if (current !== 0 && current < shortest) shortest = current;
      reset = true;
    }
  }
  return shortest === 1;
}

/** ICU's _canonicalize: uloc_canonicalize when `canonicalize`, else uloc_getName. */
function canonicalizeId(id, canonicalize) {
  let source = id;
  if (hasBcp47Extension(id)) {
    const tag = id.length >= 2 && id.includes("_") && id[1] !== "-" && id[1] !== "_" ? id.replaceAll("_", "-") : id;
    source = icuId(forLanguageTag(tag)) || tag;
  }
  const { language, script, region, variant, rest } = subtags(source);
  let name = language;
  if (script) name += `_${script}`;
  if (region) name += `_${region}`;
  if (variant) name += `${region ? "" : "_"}_${variant}`;
  const at = rest.indexOf("@");
  const keywords = at >= 0 && rest.includes("=", at) ? rest.slice(at) : "";
  if (canonicalize) name = load().canonicalIds.get(name) ?? name;
  return name + keywords;
}

const LANG = 1, EXTL = 2, SCRT = 4, REGN = 8, VART = 16, EXTS = 32, EXTV = 64, PRIV = 128;

/**
 * ICU's lenient ultag_parse: the parts of the well-formed start of `input`, and whether that
 * start is all of it.
 */
function forLanguageTag(input) {
  const locale = { language: "", script: "", region: "", variants: [], extensions: new Map(), privateUse: "", complete: false };
  if (input.length < 2) return locale;
  const { legacyTags, redundantTags } = load();
  const prefixed = (entry) => {
    const from = entry[0];
    return lower(input.slice(0, from.length)) === from && (input.length === from.length || input[from.length] === "-");
  };
  const swap = legacyTags.find(prefixed) ?? redundantTags.find(prefixed);
  const fields = (swap ? swap[1] + input.slice(swap[0].length) : input).split("-");
  const extlangs = [];
  let next = LANG | PRIV;
  let privateVariants = false;
  let extension = null;
  let parsed = 0;
  const closeExtension = (end) => {
    const complete = extension.values.length > 0 && !locale.extensions.has(extension.key);
    if (complete) locale.extensions.set(extension.key, extension.values.join("-"));
    if (complete) parsed = end;
    extension = null;
    return complete;
  };
  for (let index = 0; index < fields.length; index++) {
    const field = fields[index];
    if (next & LANG && isLanguageSubtag(field)) {
      locale.language = lower(field);
      parsed = index + 1;
      next = SCRT | REGN | VART | EXTS | PRIV | (field.length <= 3 ? EXTL : 0);
    } else if (next & EXTL && /^[A-Za-z]{3}$/.test(field)) {
      extlangs.push(lower(field));
      parsed = index + 1;
      next = (extlangs.length < 3 ? EXTL : 0) | SCRT | REGN | VART | EXTS | PRIV;
    } else if (next & SCRT && /^[A-Za-z]{4}$/.test(field)) {
      locale.script = title(field);
      parsed = index + 1;
      next = REGN | VART | EXTS | PRIV;
    } else if (next & REGN && isRegionSubtag(field)) {
      locale.region = upper(field);
      parsed = index + 1;
      next = VART | EXTS | PRIV;
    } else if (next & VART && (isVariantSubtag(field) || (privateVariants && isAlnum(field, 1, 8)))) {
      if (locale.variants.includes(upper(field))) break;
      locale.variants.push(upper(field));
      parsed = index + 1;
      next = VART | EXTS | PRIV;
    } else if (next & EXTS && /^[A-WYZa-wyz0-9]$/.test(field)) {
      if (extension !== null && !closeExtension(index)) break;
      extension = { key: lower(field), values: [] };
      next = EXTV;
    } else if (next & EXTV && isAlnum(field, 2, 8)) {
      extension.values.push(lower(field));
      next = EXTS | EXTV | PRIV;
    } else if (next & PRIV && lower(field) === "x") {
      if (extension !== null && !closeExtension(index)) break;
      let good = index;
      let lvariant = false;
      for (let end = index + 1; end < fields.length; end++) {
        // ICU's "-x-lvariant-" carries variants that are not BCP 47 variants.
        if (fields[end].startsWith("lvariant")) {
          lvariant = true;
          index = end;
          break;
        }
        if (!isAlnum(fields[end], 1, 8)) break;
        good = end;
      }
      if (lvariant) {
        next = VART;
        privateVariants = true;
        continue;
      }
      if (good > index) {
        locale.privateUse = lower(fields.slice(index + 1, good + 1).join("-"));
        parsed = good + 1;
      }
      break;
    } else {
      break;
    }
  }
  if (extension !== null) closeExtension(fields.length);
  locale.complete = parsed === fields.length;
  if (extlangs.length > 0) locale.language = extlangs[0];
  if (locale.language === "und") locale.language = "";
  locale.variants.sort();
  return locale;
}

/** A -u- extension value without its va-posix keyword, or null when it has none. */
function withoutPosixKeyword(value) {
  const subtags = value.split("-");
  let index = 0;
  while (index < subtags.length && subtags[index].length > 2) index++;
  while (index < subtags.length) {
    const start = index++;
    while (index < subtags.length && subtags[index].length > 2) index++;
    if (subtags[start] === "va" && index === start + 2 && subtags[start + 1] === "posix") {
      return subtags.slice(0, start).concat(subtags.slice(index)).join("-");
    }
  }
  return null;
}

/** ICU's forLanguageTag output: the locale ID of parsed tag parts, with "@" keywords. */
function icuId(locale) {
  let id = locale.language;
  if (locale.script) id += `_${locale.script}`;
  if (locale.region) id += `_${locale.region}`;
  if (locale.variants.length > 0) id += `${locale.region ? "" : "_"}_${locale.variants.join("_")}`;
  const keywords = Array.from(locale.extensions);
  const unicode = keywords.find((entry) => entry[0] === "u");
  // u-va-posix becomes the POSIX variant when there is no other variant.
  const rest = unicode && locale.variants.length === 0 ? withoutPosixKeyword(unicode[1]) : null;
  if (rest !== null) {
    id += "_POSIX";
    unicode[1] = rest;
  }
  const kept = keywords.filter((entry) => entry[1] !== "");
  if (locale.privateUse) kept.push(["x", locale.privateUse]);
  if (kept.length === 0) return id;
  if (id === "" && locale.extensions.size > 0) id = "und";
  return `${id}@${kept.sort((a, b) => (a[0] < b[0] ? -1 : 1)).map((entry) => entry.join("=")).join(";")}`;
}

/** ICU's lenient Locale::toLanguageTag of a locale ID. */
function toLanguageTag(id) {
  const canonical = canonicalizeId(id, true);
  const at = canonical.indexOf("@");
  const keywords = at < 0 ? [] : canonical.slice(at + 1).split(";").map((entry) => entry.split("="));
  if (at === 0 && keywords.length === 1 && keywords[0][0] === "x" && /^[a-z0-9]{1,8}(?:-[a-z0-9]{1,8})*$/i.test(keywords[0][1])) {
    return `und-x-${keywords[0][1]}`;
  }
  const { deprecatedLanguages, deprecatedRegions } = load();
  const { language, script, region, variant } = subtags(at < 0 ? canonical : canonical.slice(0, at));
  let tag = language === "" || !isLanguageSubtag(language) ? "und" : (deprecatedLanguages.get(language) ?? language);
  if (script) tag += `-${script}`;
  if (isRegionSubtag(region)) tag += `-${deprecatedRegions.get(region) ?? region}`;
  const pieces = variant.split(/[-_]/).map(lower).filter((piece) => piece !== "");
  const variants = [];
  let posix = false;
  for (let i = 0; i < pieces.length; i++) {
    const piece = pieces[i];
    if (isVariantSubtag(piece)) {
      if (piece === "posix" && variant.length === 5) posix = true;
      else if (!variants.includes(piece)) variants.push(piece);
    } else if (isAlnum(piece, 1, 8)) {
      break;
    }
  }
  if (variants.length) tag += "-" + variants.sort().join("-");
  const extensions = keywords.filter((entry) => entry[0] !== "x");
  const unicode = extensions.find((entry) => entry[0] === "u");
  if (posix && unicode) unicode[1] += "-va-posix";
  else if (posix) extensions.push(["u", "va-posix"]);
  extensions.sort((a, b) => (a[0] < b[0] ? -1 : 1)).forEach((entry) => { tag += "-" + entry.join("-"); });
  const privateUse = keywords.find((entry) => entry[0] === "x");
  if (privateUse) tag += `-x-${privateUse[1]}`;
  let first = true;
  for (let i = 0; i < pieces.length; i++) {
    const piece = pieces[i];
    if (!isAlnum(piece, 1, 8)) break;
    if (first && isVariantSubtag(piece)) continue;
    tag += first ? `-x-lvariant-${piece}` : `-${piece}`;
    first = false;
  }
  return tag;
}

/** uprv_getDefaultLocaleID: the POSIX locale ID with its codeset dropped and @modifier a variant. */
function posixLocaleId(env) {
  const posix = env.LC_ALL ?? env.LC_MESSAGES ?? env.LANG;
  if (posix === undefined || posix === "C" || posix === "POSIX") return "en_US_POSIX";
  let id = posix.split(".")[0].split("@")[0];
  if (id === "C" || id === "POSIX") id = "en_US_POSIX";
  const at = posix.lastIndexOf("@");
  if (at >= 0) {
    const modifier = posix.slice(at + 1);
    id += `${id.includes("_") ? "_" : "__"}${modifier === "nynorsk" ? "NY" : modifier.split(".")[0]}`;
  }
  return id;
}

/** ICU's default locale ID (Locale::getDefault().getName()), or null where ICU fails to make one. */
function icuDefaultId(env) {
  try {
    return canonicalizeId(canonicalizeId(posixLocaleId(env), true), false);
  } catch (error) {
    if (error instanceof IcuFailure) return null;
    throw error;
  }
}

function v8DefaultLocale(name) {
  if (name === null) return "und";
  if (name === "en_US_POSIX" || name === "c") return "en-US";
  return toLanguageTag(name);
}

const icuError = () => new RangeError("Internal error. Icu error.");

/**
 * The default locale as ResolveLocale returns it, with the ICU locale ID whose data ICU loads:
 * Locale::forLanguageTag of V8's default tag, rebuilt without extensions by LocaleBuilder when it
 * has keywords. Node aborts where LocaleBuilder fails; pi throws the error it reports otherwise.
 * defaultId is ICU's own default locale, where ICU looks for data when `id` has none.
 */
function resolveDefaultLocale(env) {
  const defaultId = icuDefaultId(env);
  const locale = forLanguageTag(v8DefaultLocale(defaultId));
  if (!locale.complete) throw icuError();
  let name;
  try {
    name = canonicalizeId(icuId(locale), false);
    const at = name.indexOf("@");
    if (at >= 0) {
      const { language, script, region, variant } = subtags(name.slice(0, at));
      const variants = lower(variant).replaceAll("_", "-");
      const valid = (language === "" || isLanguageSubtag(language)) && (variants === "" || variants.split("-").every(isVariantSubtag));
      if (!valid) throw icuError();
      name = canonicalizeId(language + [script, region, variants].map((field) => (field ? `-${field}` : "")).join(""), false);
    }
  } catch (error) {
    throw error instanceof IcuFailure ? icuError() : error;
  }
  return { tag: toLanguageTag(name), id: name.split("@")[0], defaultId: defaultId ?? "" };
}

let cached;
/** The default locale of this runtime, from the locale variables it started with. */
function defaultLocale() {
  if (cached === undefined) {
    const env = internal.config?.platform === "win32" ? { LANG: native.os.userLocale().replaceAll("_", "-") } : internal.localeEnv;
    cached = resolveDefaultLocale(env);
  }
  return cached;
}

module.exports = { defaultLocale, forLanguageTag, subtags };
