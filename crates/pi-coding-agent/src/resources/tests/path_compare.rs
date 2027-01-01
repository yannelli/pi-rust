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

// NTFS upcases one UTF-16 unit to one unit. A full Unicode lowercase would merge these.
#[test]
fn folds_case_one_character_at_a_time_on_windows() {
    let key = |path: &str| comparison_key_in(Windows, path);
    assert_eq!(key(r"C:\Team\é"), key(r"c:\team\É"));
    assert_ne!(key("C:\\Team\\\u{130}"), key("C:\\Team\\i\u{307}"));
    assert_ne!(key(r"C:\Team\ß"), key(r"C:\Team\SS"));
    assert_ne!(key("C:\\Team\\\u{212A}"), key(r"C:\Team\k"));
}

#[test]
fn treats_drive_relative_paths_as_relative_and_keeps_unc_roots() {
    assert!(!is_absolute_in(Windows, r"C:work\src"));
    assert!(is_absolute_in(Windows, r"C:\work"));
    assert_eq!(shorten_home_in(Windows, r"C:work\src", r"C:\Work"), r"C:work\src");
    // The test process's cwd is not on drive Q, so `Q:work` resolves from the drive's root.
    if !std::env::current_dir().unwrap().to_string_lossy().to_ascii_uppercase().starts_with("Q:") {
        assert_eq!(comparison_key_in(Windows, "Q:work"), comparison_key_in(Windows, r"q:\WORK"));
    }
    assert_eq!(comparison_key_in(Windows, r"\\server\\share\foo"), comparison_key_in(Windows, r"\\server\share\foo"));
    assert!(is_within_in(Windows, r"\\server\share", r"\\server\\share\foo"));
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
