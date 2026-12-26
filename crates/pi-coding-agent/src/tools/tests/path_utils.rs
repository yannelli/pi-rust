//! Upstream `path-utils.test.ts` and the "tool paths with Unicode spaces" cases of `tools.test.ts`.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::json;

use super::{run, text};
use crate::tools::path_utils::{expand_path, resolve_read_path, resolve_read_path_async, resolve_to_cwd};

async fn local_exists(candidate: PathBuf) -> bool {
    candidate.exists()
}

// ERNDL-1783: a name may really hold a Unicode space (U+3000 in Japanese and Chinese names)
#[test]
fn expand_path_keeps_unicode_spaces_as_written() {
    assert_eq!(expand_path("file\u{00A0}name.txt"), PathBuf::from("file\u{00A0}name.txt"));
    assert_eq!(expand_path("会議\u{3000}メモ.md"), PathBuf::from("会議\u{3000}メモ.md"));
}

// ERNDL-1783: what `write` creates, never rewritten
#[test]
fn resolve_to_cwd_resolves_unicode_spaces_as_written() {
    let cwd = std::env::temp_dir().join("pi-path-utils-cwd");
    assert_eq!(resolve_to_cwd("会議\u{3000}メモ.md", &cwd), cwd.join("会議\u{3000}メモ.md"));
    assert_eq!(resolve_to_cwd("my\u{00A0}notes.md", &cwd), cwd.join("my\u{00A0}notes.md"));
}

// ERNDL-1783: the path as written comes first, the space-normalized one only as a fallback
#[tokio::test]
async fn finds_a_unicode_space_name_as_written_not_its_plain_space_sibling() {
    for (name, plain) in [
        ("会議\u{3000}メモ.md", "会議 メモ.md"),
        ("my\u{00A0}notes.md", "my notes.md"),
        ("Screenshot 2024-01-01 at 10.00.00\u{202F}AM.png", "Screenshot 2024-01-01 at 10.00.00 AM.png"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(name), "real").unwrap();
        std::fs::write(dir.path().join(plain), "sibling").unwrap();
        assert_eq!(resolve_read_path(name, dir.path()), dir.path().join(name), "{name}");
        assert_eq!(resolve_read_path_async(name, dir.path(), local_exists).await, dir.path().join(name), "{name}");
    }
}

#[tokio::test]
async fn finds_a_plain_space_name_from_a_no_break_or_ideographic_space() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("my notes.md"), "notes").unwrap();
    std::fs::write(dir.path().join("会議 メモ.md"), "memo").unwrap();
    assert_eq!(resolve_read_path("my\u{00A0}notes.md", dir.path()), dir.path().join("my notes.md"));
    assert_eq!(
        resolve_read_path_async("会議\u{3000}メモ.md", dir.path(), local_exists).await,
        dir.path().join("会議 メモ.md")
    );
}

#[test]
fn finds_a_plain_space_names_variant_from_a_no_break_space() {
    let dir = tempfile::tempdir().unwrap();
    let curly = "Capture d\u{2019}\u{00e9}cran 2024-01-01.png";
    std::fs::write(dir.path().join(curly), "capture").unwrap();
    assert_eq!(resolve_read_path("Capture d'\u{00e9}cran\u{00A0}2024-01-01.png", dir.path()), dir.path().join(curly));
}

#[tokio::test]
async fn returns_the_path_as_written_when_nothing_matches() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(resolve_read_path("会議\u{3000}メモ.md", dir.path()), dir.path().join("会議\u{3000}メモ.md"));
    assert_eq!(
        resolve_read_path_async("my\u{00A0}notes.md", dir.path(), local_exists).await,
        dir.path().join("my\u{00A0}notes.md")
    );
}

#[tokio::test]
async fn asks_the_given_check_instead_of_the_local_file_system() {
    let dir = tempfile::tempdir().unwrap();
    let asked = Mutex::new(Vec::new());
    let plain = dir.path().join("my notes.md");
    let found = resolve_read_path_async("my\u{00A0}notes.md", dir.path(), |candidate| {
        asked.lock().unwrap().push(candidate.clone());
        let hit = candidate == plain;
        async move { hit }
    })
    .await;
    assert_eq!(found, plain);
    assert_eq!(asked.lock().unwrap()[0], dir.path().join("my\u{00A0}notes.md"));
}

// ERNDL-1783: a name holding a Unicode space is read, edited and written as written; a plain space typed for a
// macOS screenshot's U+202F still finds the file
const CJK: &str = "会議\u{3000}メモ.md";
const SCREENSHOT: &str = "Screenshot 2024-01-01 at 10.00.00\u{202F}AM.txt";

fn read_to_string(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[tokio::test]
async fn reads_and_edits_a_u3000_name_not_its_plain_space_sibling() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(CJK), "before: real").unwrap();
    std::fs::write(dir.path().join("会議 メモ.md"), "before: sibling").unwrap();
    let result = run("read", dir.path(), json!({ "path": CJK })).await.unwrap();
    assert_eq!(text(&result), "before: real");
    run("edit", dir.path(), json!({ "path": CJK, "edits": [{ "oldText": "before", "newText": "after" }] }))
        .await
        .unwrap();
    assert_eq!(read_to_string(&dir.path().join(CJK)), "after: real");
    assert_eq!(read_to_string(&dir.path().join("会議 メモ.md")), "before: sibling");
}

#[tokio::test]
async fn writes_a_u3000_or_u00a0_name_exactly() {
    let dir = tempfile::tempdir().unwrap();
    for name in [CJK, "my\u{00A0}notes.md"] {
        run("write", dir.path(), json!({ "path": name, "content": "written" })).await.unwrap();
        assert_eq!(read_to_string(&dir.path().join(name)), "written");
    }
    assert!(!dir.path().join("会議 メモ.md").exists());
    assert!(!dir.path().join("my notes.md").exists());
}

#[tokio::test]
async fn edits_a_macos_screenshot_name_typed_with_a_plain_space_and_writes_that_spelling_as_a_new_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(SCREENSHOT), "before: shot").unwrap();
    let plain = SCREENSHOT.replace('\u{202F}', " ");
    run("edit", dir.path(), json!({ "path": plain, "edits": [{ "oldText": "before", "newText": "after" }] }))
        .await
        .unwrap();
    assert_eq!(read_to_string(&dir.path().join(SCREENSHOT)), "after: shot");
    run("write", dir.path(), json!({ "path": plain, "content": "new" })).await.unwrap();
    assert_eq!(read_to_string(&dir.path().join(SCREENSHOT)), "after: shot");
    assert_eq!(read_to_string(&dir.path().join(&plain)), "new");
}

#[tokio::test]
async fn lists_a_folder_whose_name_holds_u3000() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("会議\u{3000}資料")).unwrap();
    std::fs::write(dir.path().join("会議\u{3000}資料").join("a.txt"), "a").unwrap();
    let result = run("ls", dir.path(), json!({ "path": "会議\u{3000}資料" })).await.unwrap();
    assert_eq!(text(&result), "a.txt");
}
