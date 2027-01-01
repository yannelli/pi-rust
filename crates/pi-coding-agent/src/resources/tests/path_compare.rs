//! `path_compare`, ported from upstream `test/paths.test.ts`, plus Windows rules upstream leaves to Node.

use crate::resources::path_compare::PathStyle::{Posix, Windows};
use crate::resources::path_compare::*;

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

// NTFS's upcase table is not Unicode case mapping, so only ASCII letters fold.
#[test]
fn folds_only_ascii_letters_on_windows() {
    let key = |path: &str| comparison_key_in(Windows, path);
    assert_eq!(key(r"c:\team\docs"), key(r"C:\Team\DOCS"));
    for (left, right) in
        [("\u{131}", "I"), ("\u{131}", "i"), ("\u{17F}", "S"), ("\u{3C2}", "\u{3A3}"), ("\u{212A}", "k")]
    {
        assert_ne!(key(&format!(r"C:\Team\{left}")), key(&format!(r"C:\Team\{right}")), "{left} {right}");
    }
    assert_ne!(key("C:\\Team\\\u{130}"), key("C:\\Team\\i\u{307}"));
    assert_ne!(key(r"C:\Team\é"), key(r"C:\Team\É"));
}

#[test]
fn treats_drive_relative_paths_as_relative_and_keeps_unc_roots() {
    assert!(!is_absolute_in(Windows, r"C:work\src"));
    assert!(is_absolute_in(Windows, r"C:\work"));
    assert_eq!(shorten_home_in(Windows, r"C:work\src", r"C:\Work"), r"C:work\src");
    let there = |drive: char| (drive == 'Q').then(|| r"Q:\There".to_string());
    let none = |_: char| None;
    assert_eq!(resolved_text_from(Windows, r"Q:work", r"C:\Here", &there), r"Q:\There\work");
    assert_eq!(resolved_text_from(Windows, r"Q:work", r"C:\Here", &none), r"Q:\work");
    assert_eq!(resolved_text_from(Windows, r"q:work", r"Q:\Here", &there), r"Q:\Here\work");
    assert_eq!(comparison_key_in(Windows, r"\\server\\share\foo"), comparison_key_in(Windows, r"\\server\share\foo"));
    assert!(is_within_in(Windows, r"\\server\share", r"\\server\\share\foo"));
}

// Node `path.win32.resolve` takes the drive or share of the cwd for a path rooted without one.
#[test]
fn roots_paths_without_a_drive_on_the_cwd_drive() {
    let none = |_: char| None;
    assert!(is_absolute_in(Windows, r"\foo"));
    assert_eq!(resolved_text_from(Windows, r"\foo", r"C:\Here", &none), r"C:\foo");
    assert_eq!(resolved_text_from(Windows, "/foo/bar", r"C:\Here", &none), r"C:\foo\bar");
    assert_eq!(resolved_text_from(Windows, r"\\foo", r"C:\Here", &none), r"C:\foo");
    assert_eq!(resolved_text_from(Windows, r"\foo", r"\\server\share\Here", &none), r"\\server\share\foo");
    assert_eq!(resolved_text_from(Windows, r"\foo", "", &none), r"\foo");
    assert_eq!(resolved_text_from(Windows, "project", "/tmp/Here", &none), r"\tmp\Here\project");
    assert_eq!(resolved_text_from(Windows, r"\foo", "/tmp/Here", &none), r"\foo");
}

#[test]
fn recognizes_absolute_paths_without_parent_segments() {
    for path in ["/home/me", "/", "/home/me/", "/home/./me"] {
        assert!(is_absolute_without_parent_in(Posix, path), "{path:?}");
    }
    for path in ["home/me", "", "/home/me/..", "/home/../me"] {
        assert!(!is_absolute_without_parent_in(Posix, path), "{path:?}");
    }
    for path in [r"C:\Users\Me", "C:/Users/Me", r"\\server\share\dir"] {
        assert!(is_absolute_without_parent_in(Windows, path), "{path:?}");
    }
    for path in [r"C:\Users\Me\..\You", "C:/Users/..", r"C:Users", r"Users\Me", r"\Users\Me", r"\\Users"] {
        assert!(!is_absolute_without_parent_in(Windows, path), "{path:?}");
    }
}

#[cfg(unix)]
#[test]
fn keeps_names_that_are_not_utf8_distinct() {
    use std::os::unix::ffi::OsStrExt;
    let path = |bytes: &[u8]| std::path::PathBuf::from(std::ffi::OsStr::from_bytes(bytes));
    let (first, second) = (path(b"/home/a\xff"), path(b"/home/a\xfe"));
    assert!(!paths_equal(&first, &second));
    assert!(paths_equal(&first, &path(b"/home/./a\xff")));
    assert!(!is_path_within(&first, &second.join("x")));
    assert!(is_path_within(&first, &first.join("x")));
    assert_ne!(path_comparison_key(&first), path_comparison_key(&second));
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
