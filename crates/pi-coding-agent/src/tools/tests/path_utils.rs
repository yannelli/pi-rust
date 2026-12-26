//! Upstream `path-utils.test.ts`, the "tool paths with Unicode spaces" cases of `tools.test.ts`, and the lookup cases
//! of `file-mutation-queue.test.ts` and `grep-abort-before-spawn.test.ts`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use pi_agent::SharedTool;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{noop, run, text};
use crate::tools::path_utils::{
    PathCandidate, PathLookup, expand_path, find_existing, local_entry, read_candidates, resolve_read_path,
    resolve_to_cwd,
};
use crate::tools::{
    EditOperations, EditToolOptions, FindGlobOptions, FindOperations, FindToolOptions, GrepOperations, GrepToolOptions,
    LsOperations, LsToolOptions, ReadOperations, ReadToolOptions, ToolsOptions, create_tool_with_options,
};

/// Where the read tools find `name` in `cwd` on the local file system.
async fn look_up(name: &str, cwd: &Path) -> PathBuf {
    let lookup = find_existing(&read_candidates(name, cwd), local_entry, &CancellationToken::new()).await.unwrap();
    lookup.candidate().absolute_path.clone()
}

fn missing() -> anyhow::Error {
    std::io::Error::from(std::io::ErrorKind::NotFound).into()
}

// A name may really hold a Unicode space (U+3000 in Japanese and Chinese names)
#[test]
fn expand_path_keeps_unicode_spaces_as_written() {
    assert_eq!(expand_path("file\u{00A0}name.txt"), PathBuf::from("file\u{00A0}name.txt"));
    assert_eq!(expand_path("会議\u{3000}メモ.md"), PathBuf::from("会議\u{3000}メモ.md"));
}

// What `write` creates, never rewritten
#[test]
fn resolve_to_cwd_resolves_unicode_spaces_as_written() {
    let cwd = std::env::temp_dir().join("pi-path-utils-cwd");
    assert_eq!(resolve_to_cwd("会議\u{3000}メモ.md", &cwd), cwd.join("会議\u{3000}メモ.md"));
    assert_eq!(resolve_to_cwd("my\u{00A0}notes.md", &cwd), cwd.join("my\u{00A0}notes.md"));
}

// The path as written comes first, the space-normalized one only as a fallback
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
        assert_eq!(look_up(name, dir.path()).await, dir.path().join(name), "{name}");
    }
}

#[tokio::test]
async fn finds_a_plain_space_name_from_a_no_break_or_ideographic_space() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("my notes.md"), "notes").unwrap();
    std::fs::write(dir.path().join("会議 メモ.md"), "memo").unwrap();
    assert_eq!(resolve_read_path("my\u{00A0}notes.md", dir.path()), dir.path().join("my notes.md"));
    assert_eq!(look_up("会議\u{3000}メモ.md", dir.path()).await, dir.path().join("会議 メモ.md"));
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
    assert_eq!(look_up("my\u{00A0}notes.md", dir.path()).await, dir.path().join("my\u{00A0}notes.md"));
}

#[tokio::test]
async fn asks_the_given_check_instead_of_the_local_file_system() {
    let dir = tempfile::tempdir().unwrap();
    let asked = Mutex::new(Vec::new());
    let plain = dir.path().join("my notes.md");
    let probe = |candidate: PathBuf| {
        asked.lock().unwrap().push(candidate.clone());
        let hit = candidate == plain;
        async move { Ok(hit.then_some(true)) }
    };
    let found = find_existing(&read_candidates("my\u{00A0}notes.md", dir.path()), probe, &CancellationToken::new())
        .await
        .unwrap();
    let PathLookup::Found { candidate, answer } = found else { panic!("found: {found:?}") };
    assert_eq!(candidate, PathCandidate { spelling: "my notes.md".into(), absolute_path: plain.clone() });
    assert!(answer);
    assert_eq!(*asked.lock().unwrap(), [dir.path().join("my\u{00A0}notes.md"), plain]);
}

/// The spellings of `path` the read tools try, in order: each form of it, then of it with plain spaces.
fn forms(path: &str) -> Vec<String> {
    use unicode_normalization::UnicodeNormalization;
    let decomposed: String = path.nfd().collect();
    vec![
        path.to_string(),
        path.replacen(" AM.", "\u{202F}AM.", 1),
        decomposed.clone(),
        path.replacen('\'', "\u{2019}", 1),
        decomposed.replacen('\'', "\u{2019}", 1),
    ]
}

fn unique(names: Vec<String>) -> Vec<String> {
    let mut seen = Vec::new();
    for name in names {
        if !seen.contains(&name) {
            seen.push(name);
        }
    }
    seen
}

#[tokio::test]
async fn tries_every_spelling_in_order_deduplicated_and_stops_at_the_first_that_names_an_entry() {
    let dir = tempfile::tempdir().unwrap();
    let path = "d'\u{00e9}\u{3000} AM.txt";
    let expected: Vec<PathBuf> = unique([forms(path), forms("d'\u{00e9}  AM.txt")].concat())
        .into_iter()
        .map(|name| dir.path().join(name))
        .collect();
    for hit in 0..=expected.len() {
        let asked = Mutex::new(Vec::new());
        let probe = |candidate: PathBuf| {
            let mut asked = asked.lock().unwrap();
            asked.push(candidate);
            let found = asked.len() == hit + 1;
            async move { Ok(found.then_some(true)) }
        };
        let lookup = find_existing(&read_candidates(path, dir.path()), probe, &CancellationToken::new()).await.unwrap();
        assert_eq!(lookup.candidate().absolute_path, *expected.get(hit).unwrap_or(&expected[0]));
        assert_eq!(matches!(lookup, PathLookup::Found { .. }), hit < expected.len());
        assert_eq!(matches!(lookup, PathLookup::Missing { .. }), hit == expected.len());
        assert_eq!(*asked.lock().unwrap(), expected[..(hit + 1).min(expected.len())]);
    }
}

// On disk, a store that treats NFC and NFD as one name (APFS) removes both forms at once: each step expects the first
// spelling still there. Distinct forms' order is the fake store's test below.
#[tokio::test]
async fn finds_the_first_spelling_still_on_disk_for_every_unicode_space() {
    let dir = tempfile::tempdir().unwrap();
    let on_disk = |name: &String| dir.path().join(name).exists();
    let spaces = [0xa0].into_iter().chain(0x2000..=0x200a).chain([0x202f, 0x205f, 0x3000]);
    for code in spaces {
        let space = char::from_u32(code).unwrap();
        let path = format!("10 AM.d'\u{00e9}{space}memo");
        let names = unique([forms(&path), forms(&path.replace(space, " "))].concat());
        for name in &names {
            std::fs::write(dir.path().join(name), "x").unwrap();
        }
        while let Some(next) = names.iter().find(|name| on_disk(name)) {
            assert_eq!(look_up(&path, dir.path()).await, dir.path().join(next), "U+{code:04X}");
            std::fs::remove_file(dir.path().join(next)).unwrap();
        }
        assert_eq!(look_up(&path, dir.path()).await, dir.path().join(&path));
    }
}

#[tokio::test]
async fn finds_the_first_spelling_a_normalization_insensitive_store_holds() {
    use unicode_normalization::UnicodeNormalization;
    let dir = tempfile::tempdir().unwrap();
    let key = |path: &Path| path.to_string_lossy().nfd().collect::<String>();
    let path = "10 AM.d'\u{00e9}\u{2000}memo";
    let names = unique([forms(path), forms(&path.replace('\u{2000}', " "))].concat());
    let files = Mutex::new(names.iter().map(|name| key(&dir.path().join(name))).collect::<Vec<_>>());
    let held = |name: &String| files.lock().unwrap().contains(&key(&dir.path().join(name)));
    while let Some(next) = names.iter().find(|name| held(name)) {
        let probe = |candidate: PathBuf| {
            let hit = files.lock().unwrap().contains(&key(&candidate));
            async move { Ok(hit.then_some(true)) }
        };
        let lookup = find_existing(&read_candidates(path, dir.path()), probe, &CancellationToken::new()).await.unwrap();
        assert_eq!(lookup.candidate().absolute_path, dir.path().join(next));
        let gone = key(&dir.path().join(next));
        files.lock().unwrap().retain(|file| *file != gone);
    }
}

#[test]
fn varies_only_the_given_spelling_never_the_working_folder_or_home() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().join("O'Brien caf\u{00e9} 10 AM.d");
    let places: Vec<PathBuf> =
        read_candidates("plan.md", &cwd).into_iter().map(|candidate| candidate.absolute_path).collect();
    assert_eq!(places, [cwd.join("plan.md")]);
    let home: Vec<String> =
        read_candidates("~/plan\u{00A0}b.md", &cwd).into_iter().map(|candidate| candidate.spelling).collect();
    assert_eq!(home, ["~/plan\u{00A0}b.md", "~/plan b.md"]);
}

#[tokio::test]
async fn asks_nothing_about_a_path_with_one_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let probe = |_: PathBuf| -> std::future::Ready<anyhow::Result<Option<bool>>> { panic!("asked") };
    let lookup =
        find_existing(&read_candidates("plan.md", dir.path()), probe, &CancellationToken::new()).await.unwrap();
    let PathLookup::Unchecked { candidate } = lookup else { panic!("unchecked: {lookup:?}") };
    assert_eq!(candidate, PathCandidate { spelling: "plan.md".into(), absolute_path: dir.path().join("plan.md") });
}

#[cfg(unix)]
#[tokio::test]
async fn takes_a_folder_or_a_dangling_link_named_as_written_which_lstat_sees() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("a\u{00A0}b")).unwrap();
    std::os::unix::fs::symlink("missing", dir.path().join("c\u{00A0}d")).unwrap();
    std::fs::write(dir.path().join("a b"), "x").unwrap();
    std::fs::write(dir.path().join("c d"), "x").unwrap();
    assert_eq!(look_up("a\u{00A0}b", dir.path()).await, dir.path().join("a\u{00A0}b"));
    assert_eq!(look_up("c\u{00A0}d", dir.path()).await, dir.path().join("c\u{00A0}d"));
    assert_eq!(resolve_read_path("c\u{00A0}d", dir.path()), dir.path().join("c\u{00A0}d"));
}

#[tokio::test]
async fn moves_on_only_for_absence_enoent_any_other_failure_enotdir_too_ends_the_lookup_on_its_spelling() {
    let dir = tempfile::tempdir().unwrap();
    for kind in [std::io::ErrorKind::Other, std::io::ErrorKind::NotADirectory] {
        let asked = Mutex::new(Vec::new());
        let probe = |candidate: PathBuf| {
            let mut asked = asked.lock().unwrap();
            asked.push(candidate);
            let error = if asked.len() == 1 { missing() } else { std::io::Error::new(kind, "not here").into() };
            async move { Err::<Option<bool>, _>(error) }
        };
        let lookup =
            find_existing(&read_candidates("a\u{00A0}b", dir.path()), probe, &CancellationToken::new()).await.unwrap();
        let PathLookup::Failed { candidate, error } = lookup else { panic!("failed: {lookup:?}") };
        assert_eq!(candidate, PathCandidate { spelling: "a b".into(), absolute_path: dir.path().join("a b") });
        assert_eq!(error.downcast_ref::<std::io::Error>().map(std::io::Error::kind), Some(kind));
        assert_eq!(*asked.lock().unwrap(), [dir.path().join("a\u{00A0}b"), dir.path().join("a b")]);
    }
}

fn file_url(path: &Path) -> String {
    url::Url::from_file_path(path).unwrap().to_string()
}

#[test]
fn keeps_a_file_urls_drive_in_its_forms() {
    let dir = tempfile::tempdir().unwrap();
    let spellings: Vec<String> = read_candidates("file:///C:/notes/10%20AM.txt", dir.path())
        .into_iter()
        .map(|candidate| candidate.spelling)
        .collect();
    assert_eq!(spellings[..2], ["file:///C:/notes/10%20AM.txt", "file:///C:/notes/10%E2%80%AFAM.txt"]);
}

#[test]
fn varies_a_file_urls_decoded_path_the_url_as_given_first() {
    let dir = tempfile::tempdir().unwrap();
    let url = file_url(&dir.path().join("caf\u{00e9} 10 AM.txt"));
    let places: Vec<PathBuf> =
        read_candidates(&url, dir.path()).into_iter().map(|candidate| candidate.absolute_path).collect();
    assert_eq!(places[0], dir.path().join("caf\u{00e9} 10 AM.txt"));
    assert!(places.contains(&dir.path().join("caf\u{00e9} 10\u{202F}AM.txt")), "{places:?}");
    assert!(places.contains(&dir.path().join("cafe\u{0301} 10 AM.txt")), "{places:?}");
}

#[tokio::test]
async fn keeps_the_first_absence_when_every_spelling_misses() {
    let dir = tempfile::tempdir().unwrap();
    let lookup = find_existing(&read_candidates("a\u{00A0}b", dir.path()), local_entry, &CancellationToken::new())
        .await
        .unwrap();
    let PathLookup::Missing { candidate, absence: Some(absence) } = lookup else { panic!("missing: {lookup:?}") };
    assert_eq!(candidate.spelling, "a\u{00A0}b");
    assert_eq!(absence.downcast_ref::<std::io::Error>().map(std::io::Error::kind), Some(std::io::ErrorKind::NotFound));
}

#[tokio::test]
async fn stops_once_its_signal_aborts_before_and_between_probes() {
    let dir = tempfile::tempdir().unwrap();
    let aborted = CancellationToken::new();
    aborted.cancel();
    let error = find_existing(&read_candidates("a\u{00A0}b", dir.path()), local_entry, &aborted).await.unwrap_err();
    assert_eq!(error.to_string(), "Operation aborted");
    let cancel = CancellationToken::new();
    let asked = Mutex::new(Vec::new());
    let probe = |candidate: PathBuf| {
        asked.lock().unwrap().push(candidate);
        cancel.cancel();
        async { Ok::<Option<bool>, anyhow::Error>(None) }
    };
    let error = find_existing(&read_candidates("a\u{00A0}b", dir.path()), probe, &cancel).await.unwrap_err();
    assert_eq!(error.to_string(), "Operation aborted");
    assert_eq!(*asked.lock().unwrap(), [dir.path().join("a\u{00A0}b")]);
}

// A name holding a Unicode space is read, edited and written as written; a plain space typed for a macOS
// screenshot's U+202F still finds the file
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

#[tokio::test]
async fn greps_and_finds_in_a_plain_space_folder_named_with_a_no_break_space() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("my dir")).unwrap();
    std::fs::write(dir.path().join("my dir").join("a.txt"), "needle").unwrap();
    let grepped = run("grep", dir.path(), json!({ "pattern": "needle", "path": "my\u{00A0}dir" })).await.unwrap();
    assert!(text(&grepped).contains("a.txt:1: needle"), "{}", text(&grepped));
    let found = run("find", dir.path(), json!({ "pattern": "*.txt", "path": "my\u{00A0}dir" })).await.unwrap();
    assert_eq!(text(&found), "a.txt");
}

/// Custom operations of every file tool that record each place they are asked about.
#[derive(Default)]
struct Probes {
    asked: Mutex<Vec<PathBuf>>,
    /// Places that name an entry; any other is missing (`ENOENT`). `None`: every place names one.
    present: Option<Vec<PathBuf>>,
    /// Places whose check fails for another reason than absence.
    offline: Vec<PathBuf>,
    /// Aborted on the first check.
    cancel: Option<CancellationToken>,
    /// The failure of a check, by place, before any other rule.
    fail: Option<fn(&Path, &Path) -> Option<anyhow::Error>>,
    /// The folder `fail` is given.
    root: PathBuf,
    written: Mutex<Vec<(PathBuf, String)>>,
}

impl Probes {
    fn check(&self, path: &Path) -> anyhow::Result<()> {
        self.asked.lock().unwrap().push(path.to_path_buf());
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
        if let Some(error) = self.fail.and_then(|fail| fail(&self.root, path)) {
            return Err(error);
        }
        if self.offline.iter().any(|offline| offline == path) {
            anyhow::bail!("disk offline");
        }
        if self.present.as_ref().is_some_and(|present| !present.iter().any(|place| place == path)) {
            return Err(missing());
        }
        Ok(())
    }

    fn asked(&self) -> Vec<PathBuf> {
        self.asked.lock().unwrap().clone()
    }
}

#[async_trait]
impl ReadOperations for Probes {
    async fn read_file(&self, path: &Path) -> anyhow::Result<Vec<u8>> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        Ok(format!("read {name}").into_bytes())
    }
    async fn access(&self, path: &Path) -> anyhow::Result<()> {
        self.check(path)
    }
}

#[async_trait]
impl EditOperations for Probes {
    async fn read_file(&self, path: &Path) -> anyhow::Result<Vec<u8>> {
        Ok(std::fs::read(path).unwrap_or_else(|_| b"before".to_vec()))
    }
    async fn write_file(&self, path: &Path, content: &str) -> anyhow::Result<()> {
        self.written.lock().unwrap().push((path.to_path_buf(), content.to_string()));
        Ok(())
    }
    async fn access(&self, path: &Path) -> anyhow::Result<()> {
        self.check(path)
    }
}

#[async_trait]
impl LsOperations for Probes {
    async fn exists(&self, path: &Path) -> anyhow::Result<bool> {
        Ok(self.check(path).is_ok())
    }
    async fn is_directory(&self, _path: &Path) -> anyhow::Result<bool> {
        Ok(true)
    }
    async fn read_dir(&self, _path: &Path) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
}

#[async_trait]
impl FindOperations for Probes {
    async fn exists(&self, path: &Path) -> anyhow::Result<bool> {
        Ok(self.check(path).is_ok())
    }
    async fn glob(&self, _pattern: &str, _cwd: &Path, _options: FindGlobOptions) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
}

#[async_trait]
impl GrepOperations for Probes {
    async fn is_directory(&self, path: &Path) -> anyhow::Result<bool> {
        self.check(path).map(|()| true)
    }
    async fn read_file(&self, path: &Path) -> anyhow::Result<String> {
        Ok(std::fs::read_to_string(path)?)
    }
}

fn custom_tool(name: &str, cwd: &Path, probes: &Arc<Probes>) -> SharedTool {
    let options = ToolsOptions {
        read: ReadToolOptions { operations: Some(probes.clone()), ..ReadToolOptions::default() },
        edit: EditToolOptions::with_operations(probes.clone()),
        ls: LsToolOptions::with_operations(probes.clone()),
        find: FindToolOptions::with_operations(probes.clone()),
        grep: GrepToolOptions::with_operations(probes.clone()),
        ..ToolsOptions::default()
    };
    create_tool_with_options(name, cwd, &options).unwrap()
}

async fn execute(
    tool: &SharedTool,
    args: Value,
    cancel: CancellationToken,
) -> anyhow::Result<pi_agent::AgentToolResult> {
    tool.execute("call-1", args, cancel, noop()).await
}

#[tokio::test]
async fn reads_through_custom_operations_asking_them_about_each_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("my notes.md");
    let probes = Arc::new(Probes { present: Some(vec![plain.clone()]), ..Probes::default() });
    let read = custom_tool("read", dir.path(), &probes);
    let result = execute(&read, json!({ "path": "my\u{00A0}notes.md" }), CancellationToken::new()).await.unwrap();
    assert_eq!(text(&result), "read my notes.md");
    assert_eq!(probes.asked(), [dir.path().join("my\u{00A0}notes.md"), plain]);
}

// An entry named as written wins even when it can't be opened: the tool reports why, never touches a sibling.
const WRITTEN: &str = "my 10.00 AM.md";
const SIBLING: &str = "my 10.00\u{202F}AM.md";

fn edit_args(path: &str) -> Value {
    json!({ "path": path, "edits": [{ "oldText": "before", "newText": "after" }] })
}

#[cfg(unix)]
#[tokio::test]
async fn an_existing_entry_named_as_written_wins_a_read_only_file_or_a_dangling_link_for_edit() {
    use std::os::unix::fs::PermissionsExt;
    for kind in ["read-only", "dangling"] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SIBLING), "before: sibling").unwrap();
        if kind == "read-only" {
            std::fs::write(dir.path().join(WRITTEN), "before: written").unwrap();
            std::fs::set_permissions(dir.path().join(WRITTEN), std::fs::Permissions::from_mode(0o444)).unwrap();
        } else {
            std::os::unix::fs::symlink("missing", dir.path().join(WRITTEN)).unwrap();
        }
        let error = run("edit", dir.path(), edit_args(WRITTEN)).await.unwrap_err();
        assert!(error.to_string().starts_with(&format!("Could not edit file: {WRITTEN}.")), "{kind}: {error}");
        assert_eq!(read_to_string(&dir.path().join(SIBLING)), "before: sibling", "{kind}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn an_existing_entry_named_as_written_wins_an_unreadable_file_for_read() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(SIBLING), "before: sibling").unwrap();
    std::fs::write(dir.path().join(WRITTEN), "before: written").unwrap();
    std::fs::set_permissions(dir.path().join(WRITTEN), std::fs::Permissions::from_mode(0o200)).unwrap();
    if std::fs::File::open(dir.path().join(WRITTEN)).is_ok() {
        return; // Running as root: permissions do not apply.
    }
    let error = run("read", dir.path(), json!({ "path": WRITTEN })).await.unwrap_err();
    assert!(error.to_string().contains("Permission denied"), "{error}");
}

#[tokio::test]
async fn an_existing_entry_named_as_written_wins_a_file_custom_operations_cant_reach_for_edit() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(SIBLING), "before: sibling").unwrap();
    let probes = Arc::new(Probes { offline: vec![dir.path().join(WRITTEN)], ..Probes::default() });
    let edit = custom_tool("edit", dir.path(), &probes);
    let error = execute(&edit, edit_args(WRITTEN), CancellationToken::new()).await.unwrap_err();
    assert!(error.to_string().contains("disk offline"), "{error}");
    assert!(probes.written.lock().unwrap().is_empty());
    assert_eq!(read_to_string(&dir.path().join(SIBLING)), "before: sibling");
}

// The preview half is in `interactive::renderers::tests`.
#[tokio::test]
async fn an_existing_entry_named_as_written_wins_a_folder_for_edit() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(WRITTEN)).unwrap();
    std::fs::write(dir.path().join(SIBLING), "before: sibling").unwrap();
    assert!(run("edit", dir.path(), edit_args(WRITTEN)).await.is_err());
    assert_eq!(read_to_string(&dir.path().join(SIBLING)), "before: sibling");
}

#[tokio::test]
async fn varies_only_the_given_spelling_never_the_working_folder() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().join("O'Brien");
    let other = dir.path().join("O\u{2019}Brien");
    std::fs::create_dir(&cwd).unwrap();
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("plan.md"), "before").unwrap();
    let error = run("edit", &cwd, edit_args("plan.md")).await.unwrap_err();
    assert!(error.to_string().contains("ENOENT"), "{error}");
    assert_eq!(read_to_string(&other.join("plan.md")), "before");
}

#[tokio::test]
async fn names_the_file_a_fallback_edit_changed_in_its_message_and_patch() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("meeting notes.md"), "before").unwrap();
    let result = run("edit", dir.path(), edit_args("meeting\u{3000}notes.md")).await.unwrap();
    assert_eq!(text(&result), "Successfully replaced 1 block(s) in meeting notes.md.");
    let patch = result.details.as_ref().unwrap()["patch"].as_str().unwrap().to_string();
    assert!(patch.contains("meeting notes.md"), "{patch}");
    assert!(!patch.contains("meeting\u{3000}notes.md"), "{patch}");
}

#[tokio::test]
async fn asks_custom_operations_about_each_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let probes = Arc::new(Probes { present: Some(vec![dir.path().join("my dir")]), ..Probes::default() });
    for path in ["my dir", "my\u{00A0}dir"] {
        execute(&custom_tool("read", dir.path(), &probes), json!({ "path": path }), CancellationToken::new())
            .await
            .unwrap();
        execute(&custom_tool("edit", dir.path(), &probes), edit_args(path), CancellationToken::new()).await.unwrap();
        execute(&custom_tool("ls", dir.path(), &probes), json!({ "path": path }), CancellationToken::new())
            .await
            .unwrap();
        let find = custom_tool("find", dir.path(), &probes);
        execute(&find, json!({ "pattern": "*", "path": path }), CancellationToken::new()).await.unwrap();
    }
}

#[tokio::test]
async fn asks_once_about_a_path_with_a_single_spelling() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a"), "before").unwrap();
    let runs = [
        ("a", "read", json!({ "path": "a" })),
        ("a", "edit", edit_args("a")),
        (".", "ls", json!({ "path": "." })),
        (".", "find", json!({ "pattern": "*", "path": "." })),
        (".", "grep", json!({ "pattern": "before", "path": "." })),
    ];
    for (path, name, args) in runs {
        let probes = Arc::new(Probes::default());
        execute(&custom_tool(name, dir.path(), &probes), args, CancellationToken::new()).await.unwrap();
        assert_eq!(probes.asked(), [dir.path().join(path)], "{name}");
    }
}

#[tokio::test]
async fn a_found_spellings_probe_answers_for_the_tool_one_check_per_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("my notes.md");
    let probes = Arc::new(Probes { present: Some(vec![plain.clone()]), ..Probes::default() });
    let edit = custom_tool("edit", dir.path(), &probes);
    execute(&edit, edit_args("my\u{00A0}notes.md"), CancellationToken::new()).await.unwrap();
    assert_eq!(probes.asked(), [dir.path().join("my\u{00A0}notes.md"), plain]);
}

#[tokio::test]
async fn an_aborted_lookup_asks_nothing_once_aborted() {
    let dir = tempfile::tempdir().unwrap();
    let probes = Arc::new(Probes { present: Some(Vec::new()), ..Probes::default() });
    let edit = custom_tool("edit", dir.path(), &probes);
    let cancel = CancellationToken::new();
    cancel.cancel();
    let error = execute(&edit, edit_args("meeting\u{3000}notes.md"), cancel).await.unwrap_err();
    assert!(error.to_string().to_lowercase().contains("aborted"), "{error}");
    assert!(probes.asked().is_empty());
}

#[tokio::test]
async fn an_aborted_lookup_asks_about_no_further_spelling_after_an_abort() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = CancellationToken::new();
    let probes = Arc::new(Probes { present: Some(Vec::new()), cancel: Some(cancel.clone()), ..Probes::default() });
    let edit = custom_tool("edit", dir.path(), &probes);
    let error = execute(&edit, edit_args("meeting\u{3000}notes.md"), cancel).await.unwrap_err();
    assert!(error.to_string().to_lowercase().contains("aborted"), "{error}");
    assert_eq!(probes.asked(), [dir.path().join("meeting\u{3000}notes.md")]);
}

// ls, find and grep find their path by the same rule: a dangling link or a denied path named as written wins.
#[cfg(unix)]
#[tokio::test]
async fn a_search_path_named_as_written_wins_a_dangling_link_for_ls_find_and_grep() {
    let searches = [
        ("ls", json!({ "path": "my\u{3000}dir" })),
        ("find", json!({ "pattern": "*.txt", "path": "my\u{3000}dir" })),
        ("grep", json!({ "pattern": "needle", "path": "my\u{3000}dir" })),
    ];
    for (name, args) in searches {
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("missing", dir.path().join("my\u{3000}dir")).unwrap();
        std::fs::create_dir(dir.path().join("my dir")).unwrap();
        std::fs::write(dir.path().join("my dir").join("needle.txt"), "needle").unwrap();
        assert!(run(name, dir.path(), args).await.is_err(), "{name}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_search_path_named_as_written_wins_a_path_under_a_folder_it_may_not_enter_for_ls_and_find() {
    use std::os::unix::fs::PermissionsExt;
    for (name, args) in [
        ("ls", json!({ "path": "my\u{3000}dir/sub" })),
        ("find", json!({ "pattern": "*.txt", "path": "my\u{3000}dir/sub" })),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("my\u{3000}dir");
        std::fs::create_dir(&locked).unwrap();
        std::fs::create_dir_all(dir.path().join("my dir").join("sub")).unwrap();
        std::fs::write(dir.path().join("my dir").join("sub").join("needle.txt"), "needle").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o0)).unwrap();
        let denied = std::fs::symlink_metadata(locked.join("sub")).is_err();
        let result = run(name, dir.path(), args).await;
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();
        if !denied {
            return; // Running as root: permissions do not apply.
        }
        let error = result.unwrap_err();
        assert!(error.to_string().contains("EACCES"), "{name}: {error}");
    }
}

#[tokio::test]
async fn moves_to_another_spelling_only_when_one_names_nothing_not_on_enotdir() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("my\u{3000}dir"), "a file").unwrap();
    std::fs::create_dir(dir.path().join("my dir")).unwrap();
    std::fs::write(dir.path().join("my dir").join("file.md"), "before").unwrap();
    // Windows reports a path through a file as not found, not ENOTDIR, so there the lookup moves on.
    #[cfg(unix)]
    {
        let error = run("edit", dir.path(), edit_args("my\u{3000}dir/file.md")).await.unwrap_err();
        assert!(error.to_string().contains("ENOTDIR"), "{error}");
    }
    let probes = Arc::new(Probes {
        root: dir.path().to_path_buf(),
        fail: Some(|root, path| {
            (path == root.join("meeting\u{3000}notes.md"))
                .then(|| std::io::Error::new(std::io::ErrorKind::NotADirectory, "not a directory").into())
        }),
        ..Probes::default()
    });
    let custom = custom_tool("edit", dir.path(), &probes);
    let error = execute(&custom, edit_args("meeting\u{3000}notes.md"), CancellationToken::new()).await.unwrap_err();
    assert!(error.to_string().contains("ENOTDIR"), "{error}");
    assert!(probes.written.lock().unwrap().is_empty());
    assert_eq!(read_to_string(&dir.path().join("my dir").join("file.md")), "before");
}

#[tokio::test]
async fn reports_a_probe_that_failed_on_the_spelling_it_failed_on_never_as_a_miss() {
    let dir = tempfile::tempdir().unwrap();
    let probes = Arc::new(Probes {
        root: dir.path().to_path_buf(),
        fail: Some(|root, path| {
            Some(if path == root.join("meeting\u{3000}notes.md") {
                pi_js::JsError::new("missing").with_code("ENOENT").into()
            } else {
                pi_js::JsError::new("disk offline").with_code("EIO").into()
            })
        }),
        ..Probes::default()
    });
    let edit = custom_tool("edit", dir.path(), &probes);
    let args = json!({ "path": "meeting\u{3000}notes.md", "edits": [{ "oldText": "a", "newText": "b" }] });
    let error = execute(&edit, args, CancellationToken::new()).await.unwrap_err();
    assert_eq!(error.to_string(), "Could not edit file: meeting notes.md. Error code: EIO.");
    let grep = custom_tool("grep", dir.path(), &probes);
    let args = json!({ "pattern": "a", "path": "meeting\u{3000}notes.md" });
    let error = execute(&grep, args, CancellationToken::new()).await.unwrap_err();
    let plain = dir.path().join("meeting notes.md");
    assert_eq!(error.to_string(), format!("Could not check {}: disk offline", plain.display()));
}

/// `path` as a file URL, every name percent-encoded as Node's `pathToFileURL` does for `%`, `\\`, tab and `#`.
fn encoded_file_url(path: &Path) -> String {
    let names: Vec<String> = path
        .to_str()
        .unwrap()
        .split('/')
        .map(|name| {
            name.bytes()
                .map(|byte| match byte {
                    b'%' | b'\\' | b'\t' | b'#' | b' ' | b'?' => format!("%{byte:02X}"),
                    byte if byte.is_ascii() => (byte as char).to_string(),
                    byte => format!("%{byte:02X}"),
                })
                .collect()
        })
        .collect();
    format!("file://{}", names.join("/"))
}

// A file URL's forms are written back name by name, percent-encoded: a `%`, `\`, tab or `#` in a name stays in it.
#[cfg(unix)]
#[tokio::test]
async fn a_file_urls_spellings_round_trip_editing_only_the_plain_space_spelling() {
    for (given, wrong) in [
        ("Q%20A\u{3000}B.md", "Q A\u{3000}B.md"),
        ("Q\\A\u{3000}B.md", "Q/A\u{3000}B.md"),
        ("Q\tA\u{3000}B.md", "QA\u{3000}B.md"),
        ("Q#A\u{3000}B.md", "Q/A\u{3000}B.md"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let expected = dir.path().join(given.replace('\u{3000}', " "));
        let sibling = dir.path().join(wrong);
        std::fs::create_dir_all(sibling.parent().unwrap()).unwrap();
        std::fs::write(&expected, "before").unwrap();
        std::fs::write(&sibling, "before").unwrap();
        run("edit", dir.path(), edit_args(&encoded_file_url(&dir.path().join(given)))).await.unwrap();
        assert_eq!([read_to_string(&expected), read_to_string(&sibling)], ["after", "before"], "{given:?}");
    }
}

#[tokio::test]
async fn edits_a_name_with_a_percent_sign_through_its_own_url() {
    for name in ["100%.md", "100%\u{3000}done.md"] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(name), "before").unwrap();
        run("edit", dir.path(), edit_args(&encoded_file_url(&dir.path().join(name)))).await.unwrap();
        assert_eq!(read_to_string(&dir.path().join(name)), "after", "{name:?}");
    }
}

#[tokio::test]
async fn reads_a_macos_screenshot_through_a_file_url_typed_with_a_plain_space() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("10\u{202F}AM.txt"), "needle").unwrap();
    let url = file_url(&dir.path().join("10 AM.txt"));
    let result = run("read", dir.path(), json!({ "path": url })).await.unwrap();
    assert_eq!(text(&result), "needle");
}

// Upstream aborts right after the call; a Rust call runs nothing before it is polled, so the token is cancelled
// before it.
#[tokio::test]
async fn asks_nothing_more_once_aborted_with_a_single_spelling_read_ls_find_grep() {
    let dir = tempfile::tempdir().unwrap();
    let probes = Arc::new(Probes::default());
    for (name, args) in [
        ("read", json!({ "path": "file.md" })),
        ("ls", json!({ "path": "." })),
        ("find", json!({ "pattern": "*.txt", "path": "." })),
        ("grep", json!({ "pattern": "needle", "path": "." })),
    ] {
        let cancel = CancellationToken::new();
        cancel.cancel();
        let error = execute(&custom_tool(name, dir.path(), &probes), args, cancel).await.unwrap_err();
        assert!(error.to_string().to_lowercase().contains("aborted"), "{name}: {error}");
    }
    assert!(probes.asked().is_empty());
}

// Upstream `grep-abort-before-spawn.test.ts`: no search after an abort while grep looks up the path's spellings.
#[tokio::test]
async fn grep_does_not_search_after_an_abort_while_it_looks_up_the_paths_spellings() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = CancellationToken::new();
    let probes = Arc::new(Probes { present: Some(Vec::new()), cancel: Some(cancel.clone()), ..Probes::default() });
    let grep = custom_tool("grep", dir.path(), &probes);
    let error = execute(&grep, json!({ "pattern": "a", "path": "meeting\u{3000}notes" }), cancel).await.unwrap_err();
    assert_eq!(error.to_string(), "Operation aborted");
}

// Upstream `file-mutation-queue.test.ts`: an edit looks its file up among the path's spellings inside the queue, so
// it keeps its place in it.
#[tokio::test]
async fn an_edit_and_a_later_write_of_one_file_stay_in_request_order() {
    for (edit_path, write_path) in [("a.txt", "a.txt"), ("meeting\u{3000}notes.md", "meeting notes.md")] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(write_path), "before").unwrap();
        let edit = crate::tools::create_tool("edit", dir.path()).unwrap();
        let write = crate::tools::create_tool("write", dir.path()).unwrap();
        let (edited, written) = tokio::join!(
            execute(&edit, edit_args(edit_path), CancellationToken::new()),
            execute(&write, json!({ "path": write_path, "content": "before replacement" }), CancellationToken::new()),
        );
        edited.unwrap();
        written.unwrap();
        assert_eq!(read_to_string(&dir.path().join(write_path)), "before replacement", "{edit_path}");
    }
}

/// Local edit operations whose `access` waits until the test lets it finish.
#[derive(Default)]
struct SlowAccess {
    started: CancellationToken,
    finish: CancellationToken,
}

#[async_trait]
impl EditOperations for SlowAccess {
    async fn read_file(&self, path: &Path) -> anyhow::Result<Vec<u8>> {
        Ok(tokio::fs::read(path).await?)
    }
    async fn write_file(&self, path: &Path, content: &str) -> anyhow::Result<()> {
        Ok(tokio::fs::write(path, content).await?)
    }
    async fn access(&self, path: &Path) -> anyhow::Result<()> {
        self.started.cancel();
        self.finish.cancelled().await;
        tokio::fs::metadata(path).await?;
        Ok(())
    }
}

#[tokio::test]
async fn an_edit_lets_another_files_mutation_run_while_it_looks_its_file_up() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("meeting notes.md"), "before").unwrap();
    let ops = Arc::new(SlowAccess::default());
    let options = ToolsOptions { edit: EditToolOptions::with_operations(ops.clone()), ..ToolsOptions::default() };
    let edit = create_tool_with_options("edit", dir.path(), &options).unwrap();
    let editing =
        tokio::spawn(
            async move { execute(&edit, edit_args("meeting\u{3000}notes.md"), CancellationToken::new()).await },
        );
    ops.started.cancelled().await;
    run("write", dir.path(), json!({ "path": "other.md", "content": "other" })).await.unwrap();
    ops.finish.cancel();
    editing.await.unwrap().unwrap();
    assert_eq!(read_to_string(&dir.path().join("meeting notes.md")), "after");
}

#[tokio::test]
async fn an_edit_never_fails_on_a_spelling_that_doesnt_resolve_unused_by_the_lookup() {
    let long = format!("{} AM.x", "a".repeat(250));
    for (kind, name) in [("a link loop", "meeting\u{3000}notes.md"), ("a name too long", long.as_str())] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(name), "before").unwrap();
        #[cfg(unix)]
        if kind == "a link loop" {
            std::os::unix::fs::symlink("meeting notes.md", dir.path().join("meeting notes.md")).unwrap();
        }
        run("edit", dir.path(), edit_args(name)).await.unwrap();
        assert_eq!(read_to_string(&dir.path().join(name)), "after", "{kind}");
    }
}

#[tokio::test]
async fn file_mutation_queues_order_mutations_sharing_any_path_also_after_one_fails_and_run_disjoint_ones_at_once() {
    use crate::tools::mutation_queue::with_file_mutation_queues;
    let dir = tempfile::tempdir().unwrap();
    let [a, b, c, d] = ["a", "b", "c", "d"].map(|name| dir.path().join(name));
    let held = CancellationToken::new();
    let order = Mutex::new(Vec::new());
    let (first_paths, second_paths, third_paths) = ([a.clone(), b.clone(), a.clone()], [c.clone(), b], [a, c]);
    let mut first = std::pin::pin!(with_file_mutation_queues(&first_paths, || async {
        order.lock().unwrap().push(1);
        held.cancelled().await;
        Err::<(), _>(anyhow::anyhow!("first failed"))
    }));
    let mut second = std::pin::pin!(with_file_mutation_queues(&second_paths, || async {
        order.lock().unwrap().push(2);
    }));
    let mut third = std::pin::pin!(with_file_mutation_queues(&third_paths, || async {
        order.lock().unwrap().push(3);
    }));
    assert!(futures::poll!(first.as_mut()).is_pending());
    assert!(futures::poll!(second.as_mut()).is_pending());
    assert!(futures::poll!(third.as_mut()).is_pending());
    with_file_mutation_queues(&[d], || async { order.lock().unwrap().push(4) }).await;
    assert_eq!(*order.lock().unwrap(), [1, 4]);
    held.cancel();
    assert_eq!(first.await.unwrap_err().to_string(), "first failed");
    tokio::join!(second, third);
    assert_eq!(*order.lock().unwrap(), [1, 4, 2, 3]);
}
