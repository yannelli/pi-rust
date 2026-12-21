//! The ranker behind tool discovery (upstream `ranking.ts`): Okapi BM25 over a tool's name, its description and
//! parameters, and its namespace's text, with Unicode word segmentation. Hosts search through
//! [`search_catalog`](crate::discovery::search_catalog).

use std::collections::{HashMap, HashSet};

use serde_json::Value;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;
use unicode_segmentation::UnicodeSegmentation;

use crate::js::js_trim;
use crate::schema::resolve_schema_ref;

/// A tool as the ranker sees it: its name, its text, and the text of its namespace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchDocument {
    pub name: String,
    /// Description and parameter names and descriptions; not the name, which the ranker reads from `name`.
    pub text: String,
    /// Name, description, and instructions of the tool's namespace.
    pub namespace_text: Option<String>,
}

impl SearchDocument {
    pub fn new(name: impl Into<String>, text: impl Into<String>) -> Self {
        Self { name: name.into(), text: text.into(), namespace_text: None }
    }

    pub fn with_namespace_text(mut self, text: impl Into<String>) -> Self {
        self.namespace_text = Some(text.into());
        self
    }
}

/// A ranked document and its score.
#[derive(Clone, Debug, PartialEq)]
pub struct RankedDocument {
    pub name: String,
    pub score: f64,
}

pub(crate) const K1: f64 = 1.2;
pub(crate) const B: f64 = 0.75;

/// A query term in the name counts this many times its IDF. The text part of a term is at most `K1 + 1` (2.2) times
/// its IDF and about 1 for a single mention, so a name match beats any number of mentions in the text.
const NAME_WEIGHT: f64 = 3.0;

/// A query term in the namespace text counts this many times its IDF. Every tool of the namespace shares it, so it
/// helps find the namespace but not the tool in it.
const NAMESPACE_WEIGHT: f64 = 0.5;

/// Okapi BM25 over `text`, with the name and the namespace as separate fields: the best matches, best first; ties
/// keep document order.
/// - A tool that matches more of the query's terms, in any field, ranks above one that matches fewer, whatever their
///   scores.
/// - A query term in the name scores more than any number of mentions in the text.
/// - A tool whose whole local name (after the last `__`) is in the query gets a bonus worth one more match of every
///   query term.
/// - A query that is exactly a tool's name, or its name after a `__`, ranks that tool first, before coverage.
///
/// Only `text` is length-normalized. Leave `namespace_text` out when every document shares one namespace.
pub fn rank_documents(query: &str, documents: &[SearchDocument], limit: usize) -> Vec<RankedDocument> {
    rank_documents_with(query, documents, limit, K1, B)
}

pub(crate) fn rank_documents_with(
    query: &str,
    documents: &[SearchDocument],
    limit: usize,
    k1: f64,
    b: f64,
) -> Vec<RankedDocument> {
    let mut seen = HashSet::new();
    let query_terms: Vec<String> = tokenize(query).into_iter().filter(|term| seen.insert(term.clone())).collect();
    if query_terms.is_empty() || documents.is_empty() || limit == 0 {
        return Vec::new();
    }
    let indexed: Vec<IndexedDocument> = documents.iter().map(index_document).collect();
    let total = indexed.len() as f64;
    let average = indexed.iter().map(|document| document.text_length as f64).sum::<f64>() / total;
    let average = if average == 0.0 || average.is_nan() { 1.0 } else { average };
    let idf: HashMap<&str, f64> = query_terms
        .iter()
        .map(|term| {
            let frequency = indexed
                .iter()
                .filter(|document| {
                    document.name_terms.contains(term)
                        || document.text_counts.contains_key(term)
                        || document.namespace_terms.contains(term)
                })
                .count() as f64;
            (term.as_str(), (1.0 + (total - frequency + 0.5) / (frequency + 0.5)).ln())
        })
        .collect();
    let full_name_bonus: f64 = query_terms.iter().map(|term| idf[term.as_str()]).sum();
    let exact_query = normalize_name(query);
    struct Match {
        index: usize,
        score: f64,
        covered: usize,
        exact: bool,
    }
    let mut matches = Vec::new();
    for (index, document) in indexed.iter().enumerate() {
        let norm = k1 * (1.0 - b + b * document.text_length as f64 / average);
        let mut score = 0.0;
        let mut covered = 0;
        for term in &query_terms {
            let count = document.text_counts.get(term).copied().unwrap_or(0) as f64;
            let weight = if document.name_terms.contains(term) { NAME_WEIGHT } else { 0.0 }
                + if document.namespace_terms.contains(term) { NAMESPACE_WEIGHT } else { 0.0 }
                + (count * (k1 + 1.0)) / (count + norm);
            if weight > 0.0 {
                covered += 1;
            }
            score += idf[term.as_str()] * weight;
        }
        if score == 0.0 {
            continue;
        }
        let local = &document.local_name_terms;
        if !local.is_empty() && local.iter().all(|term| query_terms.contains(term)) {
            score += full_name_bonus;
        }
        matches.push(Match { index, score, covered, exact: is_exact_name_query(&exact_query, &document.name) });
    }
    // A stable sort keeps document order for ties.
    matches.sort_by(|left, right| {
        right
            .exact
            .cmp(&left.exact)
            .then_with(|| right.covered.cmp(&left.covered))
            .then_with(|| right.score.partial_cmp(&left.score).unwrap_or(std::cmp::Ordering::Equal))
    });
    matches
        .into_iter()
        .take(limit)
        .map(|found| RankedDocument { name: indexed[found.index].name.clone(), score: found.score })
        .collect()
}

/// A document split into the fields the ranker weighs differently.
struct IndexedDocument {
    name: String,
    /// Terms of the name: `mcp`, `app`, `thread`, `read` for `mcp__app__thread_read`.
    name_terms: HashSet<String>,
    /// Terms of the name after its last `__`, the part models say: `thread`, `read`.
    local_name_terms: Vec<String>,
    text_counts: HashMap<String, usize>,
    text_length: usize,
    namespace_terms: HashSet<String>,
}

fn index_document(document: &SearchDocument) -> IndexedDocument {
    let mut text_counts = HashMap::new();
    for term in tokenize(&document.text) {
        *text_counts.entry(term).or_insert(0) += 1;
    }
    let local = document.name.rsplit("__").next().unwrap_or("");
    let mut seen = HashSet::new();
    IndexedDocument {
        name: document.name.clone(),
        name_terms: tokenize(&document.name).into_iter().collect(),
        local_name_terms: tokenize(local).into_iter().filter(|term| seen.insert(term.clone())).collect(),
        text_length: text_counts.values().sum(),
        text_counts,
        namespace_terms: tokenize(document.namespace_text.as_deref().unwrap_or("")).into_iter().collect(),
    }
}

const STOP_WORDS: [&str; 21] = [
    "a", "an", "and", "are", "as", "at", "be", "by", "for", "from", "in", "is", "it", "of", "on", "or", "that", "the",
    "this", "to", "with",
];

/// Insert a space wherever `split(prev, current, next)` holds, like a global regex replace.
fn split_case(text: &str, split: impl Fn(char, char, Option<char>) -> bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 8);
    for (index, &c) in chars.iter().enumerate() {
        if index > 0 && split(chars[index - 1], c, chars.get(index + 1).copied()) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// `\p{L}`, `\p{M}` or `\p{N}`.
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || is_combining_mark(c)
}

/// Unicode word segmentation with identifier boundaries and English stop words and singular forms: lowercase terms,
/// split at camelCase boundaries and at everything but letters, marks and numbers.
pub fn tokenize(text: &str) -> Vec<String> {
    let composed: String = text.nfc().collect();
    let lower_upper = split_case(&composed, |prev, c, _| {
        (prev.is_ascii_lowercase() || prev.is_ascii_digit()) && c.is_ascii_uppercase()
    });
    let acronym = split_case(&lower_upper, |prev, c, next| {
        prev.is_ascii_uppercase() && c.is_ascii_uppercase() && next.is_some_and(|next| next.is_ascii_lowercase())
    });
    let mut normalized = String::with_capacity(acronym.len());
    for c in acronym.to_lowercase().chars() {
        if is_word_char(c) {
            normalized.push(c);
        } else if !normalized.ends_with(' ') {
            normalized.push(' ');
        }
    }
    // Plain ASCII splits into the same words at spaces; other text, such as Chinese written without spaces, goes
    // through the word segmenter.
    let words: Vec<&str> =
        if normalized.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b' ') {
            normalized.split(' ').collect()
        } else {
            normalized.unicode_words().collect()
        };
    words
        .into_iter()
        .filter(|word| !word.is_empty() && !STOP_WORDS.contains(word))
        .map(|word| if word.bytes().all(|byte| byte.is_ascii_alphanumeric()) { stem(word) } else { word.to_owned() })
        .collect()
}

/// Naive singular form, so `issues` matches `issue` and `searches` matches `search`.
fn stem(term: &str) -> String {
    let len = term.len();
    if len > 4 && term.ends_with("ies") {
        return format!("{}y", &term[..len - 3]);
    }
    if len > 4 && ["ches", "shes", "sses", "xes", "zes"].iter().any(|suffix| term.ends_with(suffix)) {
        return term[..len - 2].into();
    }
    if len > 3 && term.ends_with('s') && !term.ends_with("ss") {
        return term[..len - 1].into();
    }
    term.into()
}

/// Lowercase with characters invalid in script identifiers as `_`, so `dev-radius` matches `dev_radius`.
fn normalize_name(name: &str) -> String {
    let mut normalized = String::new();
    for c in js_trim(name).to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '$' {
            normalized.push(c);
        } else {
            // One `_` per UTF-16 unit, like the upstream regex replace.
            normalized.extend(std::iter::repeat_n('_', c.len_utf16()));
        }
    }
    normalized
}

/// Whether the whole query is the tool's name: its full name or a suffix after a `__` separator, so `thread_read`
/// and `app__thread_read` both name `mcp__app__thread_read`.
fn is_exact_name_query(query: &str, name: &str) -> bool {
    let normalized = normalize_name(name);
    normalized == query || normalized.ends_with(&format!("__{query}"))
}

/// Search text of a tool: its description and its parameters' names and descriptions, following local `$ref`s. The
/// ranker reads the name from the document's `name`.
pub fn tool_search_text(description: &str, input_schema: &Value) -> String {
    let mut parts = vec![description.to_owned()];
    let mut seen: HashSet<*const Value> = HashSet::from([input_schema as *const Value]);
    schema_text(input_schema, input_schema, &mut parts, &mut seen);
    parts.into_iter().filter(|part| !js_trim(part).is_empty()).collect::<Vec<_>>().join(" ")
}

/// Schema descriptions and property names, recursively, following local `$ref`s into `root`. `seen` holds the
/// subschemas already reached through a reference, so recursive and shared definitions are read once.
fn schema_text<'a>(schema: &'a Value, root: &'a Value, parts: &mut Vec<String>, seen: &mut HashSet<*const Value>) {
    let Some(object) = schema.as_object() else { return };
    if let Some(Value::String(reference)) = object.get("$ref")
        && let Some(target) = resolve_schema_ref(reference, root)
        && target.is_object()
        && seen.insert(target as *const Value)
    {
        schema_text(target, root, parts, seen);
    }
    if let Some(Value::String(description)) = object.get("description") {
        parts.push(description.clone());
    }
    if let Some(Value::Object(properties)) = object.get("properties") {
        for (name, property) in properties {
            parts.push(name.clone());
            schema_text(property, root, parts, seen);
        }
    }
    if let Some(items) = object.get("items") {
        schema_text(items, root, parts, seen);
    }
    for key in ["anyOf", "oneOf", "allOf"] {
        if let Some(Value::Array(variants)) = object.get(key) {
            for variant in variants {
                schema_text(variant, root, parts, seen);
            }
        }
    }
}
