//! Path comparison that ignores case on Windows (upstream `getPathComparisonKey`, `pathsEqual`,
//! `isPathWithin`, and `shortenHomePath` in `utils/paths.ts`). Use it only to compare and display
//! paths; stored paths and filesystem access keep the original casing.
//!
//! The rules work on text in either platform's style, so tests on any host check Windows paths
//! (drive letters, UNC shares).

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

/// The root of an absolute `path` and the rest of it, or `None` for a relative path.
fn split_root(style: PathStyle, path: &str) -> Option<(String, &str)> {
    if style == PathStyle::Posix {
        return path.strip_prefix('/').map(|rest| ("/".to_string(), rest));
    }
    let mut chars = path.chars();
    let (first, second) = (chars.next()?, chars.next());
    if first.is_ascii_alphabetic() && second == Some(':') {
        let rest = &path[2..];
        let rest = rest.strip_prefix(|c| style.is_separator(c)).unwrap_or(rest);
        return Some((format!("{first}:\\"), rest));
    }
    if !style.is_separator(first) {
        return None;
    }
    let after_first = &path[1..];
    if let Some(unc) = after_first.strip_prefix(|c| style.is_separator(c)) {
        let mut parts = unc.splitn(3, |c| style.is_separator(c));
        if let (Some(server), Some(share)) = (parts.next(), parts.next())
            && !server.is_empty()
            && !share.is_empty()
        {
            return Some((format!("\\\\{server}\\{share}\\"), parts.next().unwrap_or("")));
        }
    }
    Some(("\\".to_string(), after_first))
}

fn resolve(style: PathStyle, path: &str) -> Resolved {
    let (root, rest, base) = match split_root(style, path) {
        Some((root, rest)) => (root, rest, None),
        None => {
            let cwd = std::env::current_dir().map(|cwd| cwd.to_string_lossy().into_owned()).unwrap_or_default();
            match split_root(style, &cwd) {
                Some((root, cwd_rest)) => (root, path, Some(resolve_segments(style, Vec::new(), cwd_rest))),
                None => (style.separator().to_string(), path, None),
            }
        }
    };
    Resolved { root, segments: resolve_segments(style, base.unwrap_or_default(), rest) }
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

fn fold_case(style: PathStyle, text: String) -> String {
    if style == PathStyle::Windows { text.to_lowercase() } else { text }
}

/// The key two paths share when they name the same location: the resolved absolute path,
/// lowercased on Windows, where `c:\Users` and `C:\Users` are one directory. NTFS can make a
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
    if home.is_empty() || split_root(style, path).is_none() || !is_within_in(style, home, path) {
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
    comparison_key_in(PathStyle::CURRENT, &path.to_string_lossy())
}

/// Whether both paths name the same location (upstream `pathsEqual`).
pub fn paths_equal(left: &Path, right: &Path) -> bool {
    path_comparison_key(left) == path_comparison_key(right)
}

/// Whether `child` is `parent` or inside it (upstream `isPathWithin`).
pub fn is_path_within(parent: &Path, child: &Path) -> bool {
    is_within_in(PathStyle::CURRENT, &parent.to_string_lossy(), &child.to_string_lossy())
}

/// `path` with a leading `home` replaced by `~`, for display (upstream `shortenHomePath`).
pub fn shorten_home_path(path: &str, home: &str) -> String {
    shorten_home_in(PathStyle::CURRENT, path, home)
}

#[cfg(test)]
mod tests {
    use super::PathStyle::{Posix, Windows};
    use super::*;

    // Upstream #10488.
    #[test]
    fn treats_drive_letters_and_path_components_case_insensitively_on_windows() {
        assert_eq!(
            comparison_key_in(Windows, r"c:\Users\me\.agents\skills"),
            comparison_key_in(Windows, r"C:\Users\Me\.agents\skills")
        );
        assert_eq!(comparison_key_in(Windows, r"c:\Users\me"), comparison_key_in(Windows, "C:/Users/Me/"));
        assert_ne!(comparison_key_in(Windows, r"C:\Users\me"), comparison_key_in(Windows, r"D:\Users\me"));
        assert!(is_within_in(Windows, r"C:\Users\Me", r"c:\users\me\project"));
        assert!(!is_within_in(Windows, r"C:\Users\Me", r"C:\Users\Me2"));
        assert!(is_within_in(Windows, r"C:\", r"c:\Users"));
        assert!(is_within_in(Windows, r"\\server\share", r"\\SERVER\Share\folder"));
    }

    #[test]
    fn keeps_casing_on_case_sensitive_platforms() {
        assert_ne!(comparison_key_in(Posix, "/home/me"), comparison_key_in(Posix, "/home/Me"));
        assert!(!is_within_in(Posix, "/home/me", "/home/Me/project"));
    }

    #[test]
    fn is_path_within_matches_whole_path_segments() {
        assert!(is_within_in(Posix, "/home/me", "/home/me"));
        assert!(is_within_in(Posix, "/home/me", "/home/me/project"));
        assert!(is_within_in(Posix, "/home/me/", "/home/me/project"));
        assert!(!is_within_in(Posix, "/home/me", "/home/me2"));
        assert!(is_within_in(Posix, "/", "/home"));
        assert!(is_within_in(Posix, "/home/me/a/..", "/home/me/./b"));
    }

    #[test]
    fn shorten_home_path_replaces_only_a_leading_home_directory() {
        assert_eq!(shorten_home_in(Posix, "/home/me", "/home/me"), "~");
        assert_eq!(shorten_home_in(Posix, "/home/me/project", "/home/me"), "~/project");
        assert_eq!(shorten_home_in(Posix, "/home/me2/project", "/home/me"), "/home/me2/project");
        assert_eq!(shorten_home_in(Posix, "/home/Me/project", "/home/me"), "/home/Me/project");
        assert_eq!(shorten_home_in(Posix, "/etc/passwd", "/"), "~/etc/passwd");
        assert_eq!(shorten_home_in(Posix, "home/me/project", "/home/me"), "home/me/project");
        assert_eq!(shorten_home_in(Posix, "/home/me/project", ""), "/home/me/project");
    }

    #[test]
    fn shorten_home_path_ignores_casing_and_keeps_separators_on_windows() {
        assert_eq!(shorten_home_in(Windows, r"c:\users\me\project", r"C:\Users\Me"), r"~\project");
        assert_eq!(shorten_home_in(Windows, r"\\server\share\folder", r"\\server\share"), r"~\folder");
        assert_eq!(shorten_home_in(Windows, r"C:\Users\Me\", r"C:\Users\Me"), "~");
    }

    #[test]
    fn shorten_home_path_keeps_the_separators_after_home() {
        assert_eq!(shorten_home_in(Windows, r"C:\Users\runner/src/main.rs", r"C:\Users\runner"), "~/src/main.rs");
        assert_eq!(shorten_home_in(Windows, "c:/users/me/project", r"C:\Users\Me"), "~/project");
        assert_eq!(shorten_home_in(Windows, r"C:\Users\Me\a/b", r"C:\Users\Me\"), r"~\a/b");
        assert_eq!(shorten_home_in(Posix, "/home/me/", "/home/me"), "~");
        assert_eq!(shorten_home_in(Posix, "/home/me/../me/x", "/home/me"), "~/../me/x");
        assert_eq!(shorten_home_in(Posix, "/home/./me/x", "/home/me"), "~/x");
    }
}
