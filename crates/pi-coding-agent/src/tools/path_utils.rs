//! Path resolution shared by the file tools.

use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use unicode_normalization::UnicodeNormalization;

const NARROW_NO_BREAK_SPACE: char = '\u{202F}';

fn is_unicode_space(c: char) -> bool {
    matches!(c, '\u{00A0}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}')
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

/// Strip a leading `@`, expand `~`, and decode `file://` URLs; otherwise the path as written, Unicode spaces
/// included.
pub fn expand_path(input: &str) -> PathBuf {
    let mut normalized = input.to_string();
    if let Some(rest) = normalized.strip_prefix('@') {
        normalized = rest.to_string();
    }
    if let Some(home) = home_dir() {
        if normalized == "~" {
            return home;
        }
        if let Some(rest) = normalized.strip_prefix("~/") {
            return home.join(rest);
        }
    }
    if let Some(rest) = normalized.strip_prefix("file://") {
        return PathBuf::from(percent_decode(rest));
    }
    PathBuf::from(normalized)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Lexically resolve `.` and `..` components, like Node's `path.resolve`.
fn normalize_lexically(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Resolve a path relative to `cwd`, as written: what `write` creates. Handles `~` expansion and absolute paths.
pub fn resolve_to_cwd(input: &str, cwd: &Path) -> PathBuf {
    let expanded = expand_path(input);
    if expanded.is_absolute() { normalize_lexically(&expanded) } else { normalize_lexically(&cwd.join(expanded)) }
}

static AM_PM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i) (AM|PM)\.").expect("valid regex"));

/// `path` and the spellings macOS gives names a model types otherwise: a narrow no-break space before AM/PM in
/// screenshot names, decomposed (NFD) accents, and a curly apostrophe (`Capture d’écran`). NFD is only looked up,
/// never written.
fn variants(path: &Path) -> Vec<PathBuf> {
    let Some(text) = path.to_str() else {
        return vec![path.to_path_buf()];
    };
    let decomposed: String = text.nfd().collect();
    [
        text.to_string(),
        AM_PM.replace_all(text, format!("{NARROW_NO_BREAK_SPACE}$1.").as_str()).into_owned(),
        decomposed.clone(),
        text.replace('\'', "\u{2019}"),
        decomposed.replace('\'', "\u{2019}"),
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect()
}

/// Where an existing file may be, in the order tried: the path as written, then its variants, then the path with its
/// Unicode spaces as plain ones and that path's variants. A name that really holds U+3000 or U+00A0 is found as
/// written; a model that typed a plain space where the name has U+202F, or the reverse, still finds the file.
fn read_candidates(input: &str, cwd: &Path) -> Vec<PathBuf> {
    let mut candidates = variants(&resolve_to_cwd(input, cwd));
    let spaced: String = input.chars().map(|c| if is_unicode_space(c) { ' ' } else { c }).collect();
    if spaced != input {
        candidates.extend(variants(&resolve_to_cwd(&spaced, cwd)));
    }
    let mut seen = std::collections::HashSet::new();
    candidates.retain(|candidate| seen.insert(candidate.clone()));
    candidates
}

/// The first of the read candidates that exists on the local file system, else the path as written.
pub fn resolve_read_path(input: &str, cwd: &Path) -> PathBuf {
    let mut candidates = read_candidates(input, cwd);
    match candidates.iter().position(|candidate| candidate.exists()) {
        Some(index) => candidates.swap_remove(index),
        None => candidates.swap_remove(0),
    }
}

/// The first of the read candidates that `exists`, else the path as written. Tools with custom operations pass
/// their own check, so a remote file system is asked, not the local one.
pub async fn resolve_read_path_async<F: Future<Output = bool>>(
    input: &str,
    cwd: &Path,
    exists: impl Fn(PathBuf) -> F,
) -> PathBuf {
    let mut candidates = read_candidates(input, cwd);
    for index in 0..candidates.len() {
        if exists(candidates[index].clone()).await {
            return candidates.swap_remove(index);
        }
    }
    candidates.swap_remove(0)
}
