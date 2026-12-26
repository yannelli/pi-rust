//! Path resolution shared by the file tools.

use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use tokio_util::sync::CancellationToken;
use unicode_normalization::UnicodeNormalization;

use super::check_aborted;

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

/// One spelling of a path a tool was given, and where it places.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathCandidate {
    /// The spelling, relative or absolute as given (the path as written, or one varied from it).
    pub spelling: String,
    pub absolute_path: PathBuf,
}

/// Where a path given to a tool that needs an existing entry may name one, in the order tried: the path as written,
/// then its variants, then the path with its Unicode spaces as plain ones and that path's variants. Only the given
/// spelling is varied, never the cwd or home folder it is placed in. Deduplicated by place; the first is the path as
/// written. A name that really holds U+3000 or U+00A0 is found as written; a model that typed a plain space where the
/// name has U+202F, or the reverse, still finds the file.
pub fn read_candidates(input: &str, cwd: &Path) -> Vec<PathCandidate> {
    let spaced: String = input.chars().map(|c| if is_unicode_space(c) { ' ' } else { c }).collect();
    let mut spellings = variants(input);
    if spaced != input {
        spellings.extend(variants(&spaced));
    }
    let mut candidates: Vec<PathCandidate> = Vec::new();
    for spelling in spellings {
        let absolute_path = resolve_to_cwd(&spelling, cwd);
        if !candidates.iter().any(|candidate| candidate.absolute_path == absolute_path) {
            candidates.push(PathCandidate { spelling, absolute_path });
        }
    }
    candidates
}

static AM_PM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i) (AM|PM)\.").expect("valid regex"));

/// `path` and the spellings macOS gives names a model types otherwise: a narrow no-break space before AM/PM in
/// screenshot names, decomposed (NFD) accents, and a curly apostrophe (`Capture d’écran`). NFD is only looked up,
/// never written.
fn variants(path: &str) -> Vec<String> {
    let decomposed: String = path.nfd().collect();
    vec![
        path.to_string(),
        AM_PM.replace_all(path, format!("{NARROW_NO_BREAK_SPACE}$1.").as_str()).into_owned(),
        decomposed.clone(),
        path.replace('\'', "\u{2019}"),
        decomposed.replace('\'', "\u{2019}"),
    ]
}

/// What [`find_existing`] found: `Unchecked` for a path with one spelling, which nothing was asked about (the tool's
/// own check answers); `Found` with the probe's answer; `Missing` when no spelling names an entry, with the path as
/// written and the first absence the probe reported, if it failed.
#[derive(Debug)]
pub enum PathLookup<T> {
    Unchecked { candidate: PathCandidate },
    Found { candidate: PathCandidate, answer: T },
    Missing { candidate: PathCandidate, absence: Option<anyhow::Error> },
}

impl<T> PathLookup<T> {
    pub fn candidate(&self) -> &PathCandidate {
        match self {
            Self::Unchecked { candidate } | Self::Found { candidate, .. } | Self::Missing { candidate, .. } => {
                candidate
            }
        }
    }
}

/// The first of `candidates` (from [`read_candidates`]) that `probe` says names an entry, asked one at a time in
/// order. A probe answers `Ok(Some(answer))` if its place names an entry, `Ok(None)` or an absence (see
/// [`is_absence`]) if it names nothing; any other failure (denied, offline) ends the lookup. Fails with "Operation
/// aborted" once `cancel` fires, before and after every probe.
pub async fn find_existing<T, F, Fut>(
    candidates: &[PathCandidate],
    mut probe: F,
    cancel: &CancellationToken,
) -> anyhow::Result<PathLookup<T>>
where
    F: FnMut(PathBuf) -> Fut,
    Fut: Future<Output = anyhow::Result<Option<T>>>,
{
    let written = candidates[0].clone();
    if candidates.len() == 1 {
        return Ok(PathLookup::Unchecked { candidate: written });
    }
    let mut absence = None;
    for candidate in candidates {
        check_aborted(cancel)?;
        let answer = match probe(candidate.absolute_path.clone()).await {
            Ok(answer) => answer,
            Err(error) if is_absence(&error) => {
                absence.get_or_insert(error);
                None
            }
            Err(error) => return Err(error),
        };
        check_aborted(cancel)?;
        if let Some(answer) = answer {
            return Ok(PathLookup::Found { candidate: candidate.clone(), answer });
        }
    }
    Ok(PathLookup::Missing { candidate: written, absence })
}

/// A failure saying the path names nothing: an I/O error `ENOENT` or `ENOTDIR`, or a JavaScript error with that
/// `code` from custom operations.
pub fn is_absence(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            return matches!(io.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory);
        }
        cause
            .downcast_ref::<pi_js::JsError>()
            .is_some_and(|js| matches!(js.code.as_deref(), Some("ENOENT" | "ENOTDIR")))
    })
}

/// What [`local_entry`] answers: an entry is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry;

/// What the probe of `read` and `edit` answered: an entry is there (by `lstat`), or custom operations' `access`
/// check passed, so the tool need not ask again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probed {
    Entry,
    Accessible,
}

/// A probe of the local file system: whether an entry is there by `lstat`, so a folder or a dangling link named as
/// written wins over another spelling and the tool then reports why it can't open it.
pub async fn local_entry(absolute_path: PathBuf) -> anyhow::Result<Option<Entry>> {
    tokio::fs::symlink_metadata(&absolute_path).await?;
    Ok(Some(Entry))
}

/// [`find_existing`] with [`local_entry`], blocking: for edit's preview, which renders synchronously.
pub fn find_local_entry_blocking(candidates: &[PathCandidate]) -> anyhow::Result<PathLookup<Entry>> {
    let written = candidates[0].clone();
    if candidates.len() == 1 {
        return Ok(PathLookup::Unchecked { candidate: written });
    }
    let mut absence = None;
    for candidate in candidates {
        match std::fs::symlink_metadata(&candidate.absolute_path) {
            Ok(_) => return Ok(PathLookup::Found { candidate: candidate.clone(), answer: Entry }),
            Err(error) => {
                let error = anyhow::Error::from(error);
                if !is_absence(&error) {
                    return Err(error);
                }
                absence.get_or_insert(error);
            }
        }
    }
    Ok(PathLookup::Missing { candidate: written, absence })
}

/// The first place of `input` in `cwd` that names a local entry (see [`read_candidates`]), else the path as written.
/// For the CLI's `@file` arguments, which then check it themselves.
pub fn resolve_read_path(input: &str, cwd: &Path) -> PathBuf {
    let mut candidates = read_candidates(input, cwd);
    let found = candidates.iter().position(|candidate| match std::fs::symlink_metadata(&candidate.absolute_path) {
        Ok(_) => true,
        // Denied or failing: not absent, so the caller's own check reports it.
        Err(error) => !is_absence(&error.into()),
    });
    candidates.swap_remove(found.unwrap_or(0)).absolute_path
}
