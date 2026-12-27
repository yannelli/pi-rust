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
        // As upstream's `fileURLToPath`: `file:///C:/x` is `C:\x` on Windows, not `/C:/x`.
        if let Some(path) = url::Url::parse(&normalized).ok().and_then(|url| url.to_file_path().ok()) {
            return path;
        }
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
/// spelling is varied, never the cwd or home folder it is placed in; a `file://` URL's decoded path is varied, each
/// spelling written back as a URL. Deduplicated by place; the first is the path as written. A name that really holds
/// U+3000 or U+00A0 is found as written; a model that typed a plain space where the name has U+202F, or the reverse,
/// still finds the file.
pub fn read_candidates(input: &str, cwd: &Path) -> Vec<PathCandidate> {
    let mut candidates: Vec<PathCandidate> = Vec::new();
    for spelling in spellings(input) {
        let absolute_path = resolve_to_cwd(&spelling, cwd);
        if !candidates.iter().any(|candidate| candidate.absolute_path == absolute_path) {
            candidates.push(PathCandidate { spelling, absolute_path });
        }
    }
    candidates
}

/// `input`'s spellings in the order tried, the path as written first; a file URL as given, then its forms.
fn spellings(input: &str) -> Vec<String> {
    if input.starts_with("file://") {
        return std::iter::once(input.to_string()).chain(url_forms(input)).collect();
    }
    forms(input)
}

/// The changed spellings of file URL `href`: the forms of its decoded path, name by name, each name written back
/// percent-encoded, so its `%`, `\`, `?`, `#`, tab or an encoded `/` stays part of it, and the host and a drive
/// (`C:`) stay as they are. None for a malformed URL, which placing reports as before.
fn url_forms(href: &str) -> Vec<String> {
    let Ok(url) = url::Url::parse(href) else {
        return Vec::new();
    };
    let names: Option<Vec<Vec<String>>> =
        url.path().split('/').map(|name| decode_uri_component(name).map(|name| forms(&name))).collect();
    let Some(names) = names else {
        return Vec::new();
    };
    let mut changed: Vec<String> = Vec::new();
    for form in 1..names[0].len() {
        if names.iter().all(|name| name[form] == name[0]) {
            continue;
        }
        let mut varied = url.clone();
        let path: Vec<String> =
            names.iter().map(|name| encode_uri_component(&name[form]).replace("%3A", ":")).collect();
        varied.set_path(&path.join("/"));
        let varied = varied.to_string();
        if !changed.contains(&varied) {
            changed.push(varied);
        }
    }
    changed
}

/// `path`'s variants, then those of `path` with its Unicode spaces as plain ones: as many for every path, in that
/// order (repeats included), so a file URL's names are varied alike, form by form. Callers drop the repeats.
fn forms(path: &str) -> Vec<String> {
    let spaced: String = path.chars().map(|c| if is_unicode_space(c) { ' ' } else { c }).collect();
    let mut forms = variants(path);
    forms.extend(variants(&spaced));
    forms
}

/// `text` percent-encoded as JavaScript's `encodeURIComponent` does: everything but ASCII letters, digits and
/// `-_.!~*'()`.
fn encode_uri_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `text` percent-decoded as JavaScript's `decodeURIComponent` does: `None` for a `%` without two hex digits after
/// it, or bytes that are not UTF-8.
fn decode_uri_component(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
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
/// written and the first absence the probe failed with, if it did; `Failed` with the spelling whose probe failed
/// otherwise.
#[derive(Debug)]
pub enum PathLookup<T> {
    Unchecked { candidate: PathCandidate },
    Found { candidate: PathCandidate, answer: T },
    Missing { candidate: PathCandidate, absence: Option<anyhow::Error> },
    Failed { candidate: PathCandidate, error: anyhow::Error },
}

impl<T> PathLookup<T> {
    pub fn candidate(&self) -> &PathCandidate {
        match self {
            Self::Unchecked { candidate }
            | Self::Found { candidate, .. }
            | Self::Missing { candidate, .. }
            | Self::Failed { candidate, .. } => candidate,
        }
    }
}

/// The first of `candidates` (from [`read_candidates`]) that `probe` says names an entry, asked one at a time in
/// order. A probe answers `Ok(Some(answer))` if its place names an entry, `Ok(None)` or an absence (see
/// [`is_absence`]) if it names nothing; any other failure (`ENOTDIR`, denied, offline) ends the lookup. Fails with
/// "Operation aborted" once `cancel` fires, before and after every probe.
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
            Err(error) => {
                check_aborted(cancel)?;
                if !is_absence(&error) {
                    return Ok(PathLookup::Failed { candidate: candidate.clone(), error });
                }
                absence.get_or_insert(error);
                None
            }
        };
        check_aborted(cancel)?;
        if let Some(answer) = answer {
            return Ok(PathLookup::Found { candidate: candidate.clone(), answer });
        }
    }
    Ok(PathLookup::Missing { candidate: written, absence })
}

/// A failure saying a path names nothing: an I/O `NotFound` (`ENOENT`), or a JavaScript error with code `ENOENT`
/// from custom operations. `ENOTDIR` is not: a file where a folder was expected is an entry, and the lookup stops
/// there.
pub fn is_absence(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            return io.kind() == std::io::ErrorKind::NotFound;
        }
        cause.downcast_ref::<pi_js::JsError>().is_some_and(|js| js.code.as_deref() == Some("ENOENT"))
    })
}

/// What [`local_entry`] answers: an entry is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry;

/// What a file tool's probe answered: an entry is there (by `lstat`), or custom operations' `access` or `exists`
/// check passed, so the tool need not ask again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probed {
    Entry,
    Accessible,
    Exists,
}

/// A probe of the local file system: whether an entry is there by `lstat`, so a folder or a dangling link named as
/// written wins over another spelling and the tool then reports why it can't use it.
pub async fn local_entry(absolute_path: PathBuf) -> anyhow::Result<Option<Entry>> {
    tokio::fs::symlink_metadata(&absolute_path).await?;
    Ok(Some(Entry))
}

/// The file a tool that opens one works on, or what failed, and on which spelling (see [`find_file`]).
#[derive(Debug)]
pub enum FileLookup {
    Ok { candidate: PathCandidate },
    Failed { candidate: PathCandidate, error: anyhow::Error },
}

impl FileLookup {
    pub fn candidate(&self) -> &PathCandidate {
        match self {
            Self::Ok { candidate } | Self::Failed { candidate, .. } => candidate,
        }
    }
}

/// The file `read`, `edit` and edit's preview work on: the first of `candidates` that names an entry, asked of the
/// local file system by `lstat` (`custom` false) or of custom operations through `access`, then checked with
/// `access` unless that was the probe. On a failure, the error and the spelling it happened on: the path as written
/// when no spelling names an entry. Fails with "Operation aborted" once `cancel` fires.
pub async fn find_file<F, Fut>(
    candidates: &[PathCandidate],
    access: F,
    custom: bool,
    cancel: &CancellationToken,
) -> anyhow::Result<FileLookup>
where
    F: Fn(PathBuf) -> Fut,
    Fut: Future<Output = anyhow::Result<()>>,
{
    let lookup = if custom {
        let probe = |candidate: PathBuf| {
            let checked = access(candidate);
            async move { checked.await.map(|()| Some(Probed::Accessible)) }
        };
        find_existing(candidates, probe, cancel).await?
    } else {
        let probe = |candidate| async { local_entry(candidate).await.map(|entry| entry.map(|_| Probed::Entry)) };
        find_existing(candidates, probe, cancel).await?
    };
    check_aborted(cancel)?;
    let candidate = match lookup {
        PathLookup::Failed { candidate, error } => return Ok(FileLookup::Failed { candidate, error }),
        PathLookup::Missing { candidate, absence } => {
            let error = absence.unwrap_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound).into());
            return Ok(FileLookup::Failed { candidate, error });
        }
        PathLookup::Found { candidate, answer: Probed::Accessible } => return Ok(FileLookup::Ok { candidate }),
        PathLookup::Found { candidate, .. } | PathLookup::Unchecked { candidate } => candidate,
    };
    match access(candidate.absolute_path.clone()).await {
        Ok(()) => Ok(FileLookup::Ok { candidate }),
        Err(error) => Ok(FileLookup::Failed { candidate, error }),
    }
}

/// The error a tool reports when asking about `candidate` failed for another reason than its absence.
pub fn lookup_failure(candidate: &PathCandidate, error: &anyhow::Error) -> anyhow::Error {
    let reason = match (error.downcast_ref::<std::io::Error>(), error.downcast_ref::<pi_js::JsError>()) {
        // Node's form: the code, then the message.
        (Some(io), _) => format!("{}: {io}", super::operations::io_error_code(io.kind())),
        (None, Some(js)) => js.message.clone(),
        (None, None) => error.to_string(),
    };
    anyhow::anyhow!("Could not check {}: {reason}", candidate.absolute_path.display())
}

/// [`find_existing`] with [`local_entry`], blocking: for edit's preview, which renders synchronously.
pub fn find_local_entry_blocking(candidates: &[PathCandidate]) -> PathLookup<Entry> {
    let written = candidates[0].clone();
    if candidates.len() == 1 {
        return PathLookup::Unchecked { candidate: written };
    }
    let mut absence = None;
    for candidate in candidates {
        match std::fs::symlink_metadata(&candidate.absolute_path) {
            Ok(_) => return PathLookup::Found { candidate: candidate.clone(), answer: Entry },
            Err(error) => {
                let error = anyhow::Error::from(error);
                if !is_absence(&error) {
                    return PathLookup::Failed { candidate: candidate.clone(), error };
                }
                absence.get_or_insert(error);
            }
        }
    }
    PathLookup::Missing { candidate: written, absence }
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
