//! Path comparison that ignores case on Windows (upstream `getPathComparisonKey`, `pathsEqual`,
//! `isPathWithin`, and `shortenHomePath` in `utils/paths.ts`). Use it only to compare and display
//! paths; stored paths and filesystem access keep the original casing.
//!
//! The rules work on text in either platform's style, so tests on any host check Windows paths
//! (drive letters, UNC shares).

use std::borrow::Cow;
use std::path::Path;

/// Whose path rules apply: `/` only and exact case, or `\` and `/` with case folding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PathStyle {
    Posix,
    Windows,
}

impl PathStyle {
    pub(crate) const CURRENT: Self = if cfg!(windows) { Self::Windows } else { Self::Posix };

    fn separator(self) -> char {
        match self {
            Self::Posix => '/',
            Self::Windows => '\\',
        }
    }

    fn is_separator(self, c: char) -> bool {
        c == '/' || (self == Self::Windows && c == '\\')
    }
}

/// A path resolved like Node `path.resolve`: its root (`/`, `C:\`, `\\server\share\`), which
/// ends with a separator, and its segments without `.` and `..`.
struct Resolved {
    root: String,
    segments: Vec<String>,
}

impl Resolved {
    fn text(&self, style: PathStyle) -> String {
        let sep = style.separator().to_string();
        format!("{}{}", self.root, self.segments.join(&sep))
    }
}

/// How a path starts.
enum Root {
    /// `/`, `C:\`, `\\server\share\`, or `\` alone (the current drive).
    Absolute(String),
    /// `C:name`: relative to the current directory of drive `C`.
    DriveRelative(char),
    Relative,
}

/// The root of `path` and the rest of it.
fn split_root(style: PathStyle, path: &str) -> (Root, &str) {
    if style == PathStyle::Posix {
        return match path.strip_prefix('/') {
            Some(rest) => (Root::Absolute("/".to_string()), rest),
            None => (Root::Relative, path),
        };
    }
    let mut chars = path.chars();
    let (first, second) = match (chars.next(), chars.next()) {
        (Some(first), second) => (first, second),
        (None, _) => return (Root::Relative, path),
    };
    if first.is_ascii_alphabetic() && second == Some(':') {
        let rest = &path[2..];
        return match rest.strip_prefix(|c| style.is_separator(c)) {
            Some(rest) => (Root::Absolute(format!("{first}:\\")), rest),
            None => (Root::DriveRelative(first), rest),
        };
    }
    if !style.is_separator(first) {
        return (Root::Relative, path);
    }
    let after_first = &path[1..];
    if let Some(unc) = after_first.strip_prefix(|c| style.is_separator(c)) {
        // Like Node, separators repeated between the server and the share still make a UNC root.
        let (server, after_server) = unc.split_once(|c| style.is_separator(c)).unwrap_or((unc, ""));
        let after_server = after_server.trim_start_matches(|c| style.is_separator(c));
        let (share, rest) = after_server.split_once(|c| style.is_separator(c)).unwrap_or((after_server, ""));
        if !server.is_empty() && !share.is_empty() {
            return (Root::Absolute(format!("\\\\{server}\\{share}\\")), rest);
        }
    }
    (Root::Absolute("\\".to_string()), after_first)
}

pub(crate) fn is_absolute_in(style: PathStyle, path: &str) -> bool {
    matches!(split_root(style, path).0, Root::Absolute(_))
}

fn resolve(style: PathStyle, path: &str) -> Resolved {
    let (root, rest) = split_root(style, path);
    if let Root::Absolute(root) = root {
        return Resolved { root, segments: resolve_segments(style, Vec::new(), rest) };
    }
    let cwd = std::env::current_dir().map(|cwd| comparison_text(&cwd).into_owned()).unwrap_or_default();
    let cwd = match split_root(style, &cwd) {
        (Root::Absolute(root), cwd_rest) => {
            Some(Resolved { root, segments: resolve_segments(style, Vec::new(), cwd_rest) })
        }
        _ => None,
    };
    let base = match (root, cwd) {
        // Node uses the drive's own current directory, which only the process's current drive has here.
        (Root::DriveRelative(drive), Some(cwd)) if cwd.root.eq_ignore_ascii_case(&format!("{drive}:\\")) => cwd,
        (Root::DriveRelative(drive), _) => Resolved { root: format!("{drive}:\\"), segments: Vec::new() },
        (_, Some(cwd)) => cwd,
        (_, None) => Resolved { root: style.separator().to_string(), segments: Vec::new() },
    };
    Resolved { segments: resolve_segments(style, base.segments, rest), root: base.root }
}

fn resolve_segments(style: PathStyle, mut segments: Vec<String>, rest: &str) -> Vec<String> {
    for segment in rest.split(|c| style.is_separator(c)) {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            _ => segments.push(segment.to_string()),
        }
    }
    segments
}

/// Windows folds case like NTFS's upcase table: one UTF-16 unit to one unit. A character whose
/// uppercase is longer, such as `ß`, or lies outside the BMP keeps its case, so `İ` and `i̇` stay
/// distinct where a full Unicode lowercase would merge them.
fn fold_case(style: PathStyle, text: String) -> String {
    if style == PathStyle::Posix {
        return text;
    }
    text.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(single), None) if c.len_utf16() == 1 && single.len_utf16() == 1 => single,
                _ => c,
            }
        })
        .collect()
}

/// Lossless text of `path` for comparison: bytes that are not UTF-8, which Unix allows in names,
/// become `\0` and two hex digits. No path contains NUL, so distinct paths keep distinct text.
pub(crate) fn comparison_text(path: &Path) -> Cow<'_, str> {
    let bytes = path.as_os_str().as_encoded_bytes();
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Cow::Borrowed(text);
    }
    let mut text = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        for byte in chunk.invalid() {
            text.push_str(&format!("\0{byte:02x}"));
        }
    }
    Cow::Owned(text)
}

/// The key two paths share when they name the same location: the resolved absolute path, with
/// case folded on Windows, where `c:\Users` and `C:\Users` are one directory. NTFS can make a
/// directory case-sensitive, but that is rare outside WSL interop and is ignored. Does not touch
/// the filesystem: canonicalize first when symlinks must compare equal.
pub(crate) fn comparison_key_in(style: PathStyle, path: &str) -> String {
    fold_case(style, resolve(style, path).text(style))
}

/// True when `child` is `parent` or inside it, matching whole segments.
pub(crate) fn is_within_in(style: PathStyle, parent: &str, child: &str) -> bool {
    let parent = comparison_key_in(style, parent);
    let child = comparison_key_in(style, child);
    if child == parent {
        return true;
    }
    let sep = style.separator();
    if parent.ends_with(sep) { child.starts_with(&parent) } else { child.starts_with(&format!("{parent}{sep}")) }
}

/// The text of `path` after a leading `home`, when `path` starts with it segment for segment.
fn text_after_home(style: PathStyle, path: &str, home: &str) -> Option<String> {
    let home = home.trim_end_matches(|c| style.is_separator(c));
    let mut path_chars = path.chars();
    for home_char in home.chars() {
        let path_char = path_chars.next()?;
        let same = if style.is_separator(home_char) {
            style.is_separator(path_char)
        } else if style == PathStyle::Windows {
            home_char.to_lowercase().eq(path_char.to_lowercase())
        } else {
            home_char == path_char
        };
        if !same {
            return None;
        }
    }
    let rest = path_chars.as_str();
    (rest.is_empty() || rest.starts_with(|c| style.is_separator(c))).then(|| rest.to_string())
}

/// `path` with a leading `home` replaced by `~`; relative paths stay as they are.
pub(crate) fn shorten_home_in(style: PathStyle, path: &str, home: &str) -> String {
    if home.is_empty() || !is_absolute_in(style, path) || !is_within_in(style, home, path) {
        return path.to_string();
    }
    // Keep the caller's separators after home, as pi did before the port: upstream rebuilds the
    // rest with `\` on Windows, which rewrites a tool call's `C:/Users/me/src` to `~\src`.
    if let Some(rest) = text_after_home(style, path, home) {
        return if rest.trim_start_matches(|c| style.is_separator(c)).is_empty() {
            "~".to_string()
        } else {
            format!("~{rest}")
        };
    }
    let home_segments = resolve(style, home).segments.len();
    let rest = &resolve(style, path).segments[home_segments..];
    if rest.is_empty() {
        "~".to_string()
    } else {
        format!("~{}{}", style.separator(), rest.join(&style.separator().to_string()))
    }
}

/// [`comparison_key_in`] with this platform's rules (upstream `getPathComparisonKey`).
pub fn path_comparison_key(path: &Path) -> String {
    comparison_key_in(PathStyle::CURRENT, &comparison_text(path))
}

/// Whether both paths name the same location (upstream `pathsEqual`).
pub fn paths_equal(left: &Path, right: &Path) -> bool {
    path_comparison_key(left) == path_comparison_key(right)
}

/// Whether `child` is `parent` or inside it (upstream `isPathWithin`).
pub fn is_path_within(parent: &Path, child: &Path) -> bool {
    is_within_in(PathStyle::CURRENT, &comparison_text(parent), &comparison_text(child))
}

/// `path` with a leading `home` replaced by `~`, for display (upstream `shortenHomePath`).
pub fn shorten_home_path(path: &str, home: &str) -> String {
    shorten_home_in(PathStyle::CURRENT, path, home)
}
