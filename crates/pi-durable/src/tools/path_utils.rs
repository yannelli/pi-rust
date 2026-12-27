//! How the file tools turn a model's path into the file they touch: writes take the path as written; reads try it
//! first, then the spellings a model commonly gets wrong (macOS screenshot and accent forms, Unicode spaces typed as
//! plain ones or the reverse).

use std::collections::HashSet;
use std::fmt::Write as _;

use pi_chord::Context;
use unicode_normalization::UnicodeNormalization;

use super::thrown;
use crate::env::ExecutionEnv;
use crate::errors::DurableResult;

/// A file a tool works on: the spelling that names it (the path as written, or one varied from it) and its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolPath {
    pub spelling: String,
    pub absolute_path: String,
}

/// `path` placed in the environment exactly as written: what `write` creates or replaces. A leading `@` that models
/// add is dropped.
pub async fn resolve_write_tool_path(env: &dyn ExecutionEnv, path: &str, context: &Context) -> DurableResult<String> {
    let path = path.strip_prefix('@').unwrap_or(path);
    env.absolute_path(path, context).await.map_err(thrown)
}

/// The existing file `path` names, for tools that need one (`read`, `edit`): the path as written, then its variants,
/// then the path with its Unicode spaces as plain ones and that path's variants; the first that exists wins. Only the
/// given spelling is varied (a `file://` URL's decoded path), never the working folder or home folder it is placed
/// in; each is placed only once the ones before it named nothing. A name that really holds U+3000 or U+00A0 is found
/// as written; a model that typed a plain space where the name has U+202F, or the reverse, still finds the file.
/// Without a match, or for a path with no other spelling (which is not looked up: opening it reports what is wrong),
/// the path as written.
pub async fn resolve_read_tool_path(env: &dyn ExecutionEnv, path: &str, context: &Context) -> DurableResult<ToolPath> {
    let mut spellings = spellings(path).into_iter();
    let written = spellings.next().unwrap_or_else(|| path.to_owned());
    let absolute_path = resolve_write_tool_path(env, &written, context).await?;
    let written = ToolPath { spelling: written, absolute_path };
    let others: Vec<String> = spellings.collect();
    if others.is_empty() || env.exists(&written.absolute_path, context).await.map_err(thrown)? {
        return Ok(written);
    }
    let mut tried = HashSet::from([written.absolute_path.clone()]);
    for spelling in others {
        let absolute_path = resolve_write_tool_path(env, &spelling, context).await?;
        if !tried.insert(absolute_path.clone()) {
            continue;
        }
        if env.exists(&absolute_path, context).await.map_err(thrown)? {
            return Ok(ToolPath { spelling, absolute_path });
        }
    }
    Ok(written)
}

/// `path`'s spellings in the order tried, each once: the path as written first. A `file://` URL as given, then its
/// changed forms as URLs, so the environment still places each; a malformed one is an ordinary path, as the
/// environment keeps it.
fn spellings(path: &str) -> Vec<String> {
    let urls = if path.starts_with("file://") { url_forms(path) } else { None };
    let all = match urls {
        None => forms(path),
        Some(urls) => std::iter::once(path.to_owned()).chain(urls).collect(),
    };
    let mut seen = HashSet::new();
    all.into_iter().filter(|spelling| seen.insert(spelling.clone())).collect()
}

/// The changed spellings of file URL `href`: the forms of its decoded path, name by name, each name written back
/// percent-encoded, so its `%`, `\`, `?`, `#`, tab or an encoded `/` stays part of it, and the host and a drive (`C:`)
/// stay as they are. `None` for a malformed URL.
fn url_forms(href: &str) -> Option<Vec<String>> {
    let url = url::Url::parse(href).ok()?;
    let names: Vec<Vec<String>> =
        url.path().split('/').map(|name| decode_uri_component(name).map(|name| forms(&name))).collect::<Option<_>>()?;
    let mut changed = Vec::new();
    for form in 1..names[0].len() {
        if names.iter().all(|name| name[form] == name[0]) {
            continue;
        }
        let mut varied = url.clone();
        let names: Vec<String> =
            names.iter().map(|name| encode_uri_component(&name[form]).replace("%3A", ":")).collect();
        varied.set_path(&names.join("/"));
        changed.push(varied.into());
    }
    Some(changed)
}

/// JavaScript's `decodeURIComponent`: every `%XX` decoded; `None` for a malformed escape or bytes that are not UTF-8.
fn decode_uri_component(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = bytes.get(index + 1..index + 3).filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))?;
            decoded.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

/// JavaScript's `encodeURIComponent`: every byte but ASCII letters, digits and `-_.!~*'()` as `%XX`.
fn encode_uri_component(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

fn is_unicode_space(c: char) -> bool {
    matches!(c, '\u{00A0}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}')
}

/// `path`'s variants, then those of `path` with its Unicode spaces as plain ones: as many for every path, in that
/// order (repeats included), so a file URL's names are varied alike, form by form. Callers drop the repeats.
fn forms(path: &str) -> Vec<String> {
    let plain: String = path.chars().map(|c| if is_unicode_space(c) { ' ' } else { c }).collect();
    let mut forms = variants(path);
    forms.extend(variants(&plain));
    forms
}

const NARROW_NO_BREAK_SPACE: char = '\u{202F}';

/// `path` and the spellings macOS gives names a model types otherwise: a narrow no-break space before AM/PM in
/// screenshot names, decomposed (NFD) accents, and a curly apostrophe (`Capture d’écran`). NFD is only looked up,
/// never written.
fn variants(path: &str) -> Vec<String> {
    let decomposed: String = path.nfd().collect();
    vec![
        path.to_owned(),
        narrow_meridiem(path),
        decomposed.clone(),
        path.replace('\'', "\u{2019}"),
        decomposed.replace('\'', "\u{2019}"),
    ]
}

/// ` AM.` and ` PM.` (any case) with a narrow no-break space before them.
fn narrow_meridiem(path: &str) -> String {
    let mut result = String::with_capacity(path.len());
    let mut rest = path;
    while let Some(index) = rest.find(' ') {
        result.push_str(&rest[..index]);
        let after = &rest[index + 1..];
        let meridiem = after.get(..3).filter(|m| {
            let lower = m.to_ascii_lowercase();
            (lower == "am." || lower == "pm.") && m.is_ascii()
        });
        result.push(if meridiem.is_some() { NARROW_NO_BREAK_SPACE } else { ' ' });
        rest = after;
    }
    result.push_str(rest);
    result
}
