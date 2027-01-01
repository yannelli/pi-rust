//! Port of the upstream `paths.test.ts` cases for `resolveLinkUrl`.

use crate::resources::paths::resolve_link_url;

#[test]
fn keeps_urls_a_terminal_can_open() {
    let repo = std::path::Path::new("/repo");
    assert_eq!(resolve_link_url("https://pi.dev/", repo).as_deref(), Some("https://pi.dev/"));
    assert_eq!(resolve_link_url("mailto:a@b.c", repo).as_deref(), Some("mailto:a@b.c"));
}

#[test]
fn resolves_existing_file_paths_against_cwd_and_drops_line_suffixes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("notes.md");
    std::fs::write(&file, "").unwrap();
    let url = url::Url::from_file_path(&file).unwrap().to_string();
    for href in ["notes.md", "notes.md:12", "notes.md:12:3", "notes.md#L3-L5"] {
        assert_eq!(resolve_link_url(href, dir.path()).as_deref(), Some(url.as_str()), "{href}");
    }
    let elsewhere = std::path::Path::new("/elsewhere");
    assert_eq!(resolve_link_url(&file.to_string_lossy(), elsewhere).as_deref(), Some(url.as_str()));
}

#[test]
fn returns_none_for_links_that_point_nowhere() {
    let dir = tempfile::tempdir().unwrap();
    for href in ["missing.md", "\u{2026}", "#section", "vscode://file/x"] {
        assert_eq!(resolve_link_url(href, dir.path()), None, "{href}");
    }
}

// `native:` identifiers are names: they match exactly, also on Windows where file paths ignore case.
#[test]
fn source_lookup_matches_native_identifiers_exactly() {
    use crate::resources::source_info::{PathMetadata, SourceOrigin, SourceScope};
    use crate::resources::sources::SourceLookup;
    use std::path::Path;

    let metadata = |base: &str| PathMetadata {
        source: "local".into(),
        scope: SourceScope::User,
        origin: SourceOrigin::TopLevel,
        base_dir: Some(base.into()),
        changelog_path: None,
        package_root: None,
    };
    let mut lookup = SourceLookup::new(Path::new("/work"), Path::new("/agent"));
    lookup.record(Path::new("native:pkg/Run"), &metadata("/a"));
    lookup.record(Path::new("native:pkg/run"), &metadata("/b"));
    let base = |id: &str| lookup.find(Path::new(id), &[]).and_then(|info| info.base_dir);
    assert_eq!(base("native:pkg/Run").as_deref(), Some("/a"));
    assert_eq!(base("native:pkg/run").as_deref(), Some("/b"));
    assert_eq!(base("native:pkg/RUN"), None);
}
