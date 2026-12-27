// Reads tables that ICU compiles into its code rather than its data package, from the ICU source
// of the version built into this Node binary.

/** An ICU4C source file in icu4c/source/common, without comments. */
export async function icuSource(file) {
  const url = `https://raw.githubusercontent.com/unicode-org/icu/release-${process.versions.icu}/icu4c/source/common/${file}`;
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
  return response.text();
}

const stripComments = (text) => text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/.*$/gm, "");
const literal = (text) => JSON.parse(`"${text.replaceAll("\\0", "\\u0000")}"`);

/** The elements of the C array `name`: strings, numbers, and null for nullptr. */
export function cArray(source, name) {
  const match = source.match(new RegExp(`\\b${name}\\[\\][^=;]*=\\s*\\{([\\s\\S]*?)\\};`));
  if (!match) throw new Error(`no array ${name} in the ICU source`);
  const tokens = stripComments(match[1]).matchAll(/"((?:[^"\\]|\\.)*)"|(nullptr)|(-?\d+)/g);
  return [...tokens].map(([, text, , number]) => (text !== undefined ? literal(text) : number !== undefined ? Number(number) : null));
}

/** The NUL-separated strings of the C char array `name`, by their offsets. */
export function cStrings(source, name) {
  const match = source.match(new RegExp(`\\b${name}\\[\\]\\s*=([\\s\\S]*?);`));
  if (!match) throw new Error(`no char array ${name} in the ICU source`);
  const text = [...stripComments(match[1]).matchAll(/"((?:[^"\\]|\\.)*)"/g)].map(([, part]) => literal(part)).join("");
  return (offset) => text.slice(offset, text.indexOf("\0", offset));
}

/** Pairs of a C array that lists key, value, key, value. */
export function cPairs(source, name) {
  const items = cArray(source, name);
  const pairs = [];
  for (let index = 0; index + 1 < items.length; index += 2) pairs.push([items[index], items[index + 1]]);
  return pairs;
}
