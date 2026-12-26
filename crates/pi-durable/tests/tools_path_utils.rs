//! Port of upstream `test/tools-path-utils.test.ts`: how the file tools place a model's path
//! (`src/tools/path_utils.rs`), through `read`, `edit` and `write` on a real directory. A name holding U+3000, U+00A0
//! or U+202F is read, edited and written as written, beside a sibling spelled with a plain space; a plain space typed
//! for a macOS screenshot's U+202F, or a no-break space typed for a plain one, still finds the file; a write never
//! rewrites the name; a read of nothing fails on the path as written. Only the given spelling is varied, each placed
//! only once the ones before it named nothing, in order and once; an entry named as written wins even when it can't be
//! opened; an edit found by another spelling names that spelling.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use pi_chord::{ChordError, Context};
use pi_durable::DurableError;
use pi_durable::env::*;
use pi_durable::harness::ToolExecutionResult;
use pi_durable::tools::path_utils::{ToolPath, resolve_read_tool_path};
use pi_durable::tools::{ReadToolOptions, execute_edit, execute_read, execute_write};
use serde_json::{Value, json};
use tempfile::TempDir;
use unicode_normalization::UnicodeNormalization;

use crate::support::tools_support::{FakeApi, args, ctx, text_output};

const CJK: &str = "会議\u{3000}メモ.md";
const CJK_PLAIN: &str = "会議 メモ.md";
const NBSP: &str = "my\u{00A0}notes.md";
const NBSP_PLAIN: &str = "my notes.md";
const SCREENSHOT: &str = "Screenshot 2024-01-01 at 10.00.00\u{202F}AM.png";
const SCREENSHOT_PLAIN: &str = "Screenshot 2024-01-01 at 10.00.00 AM.png";

/// Each name holding a Unicode space: the name, and the name with a plain space instead.
const NAMES: [(&str, &str); 3] = [(CJK, CJK_PLAIN), (NBSP, NBSP_PLAIN), (SCREENSHOT, SCREENSHOT_PLAIN)];

/// A fresh directory holding `files` (name to text).
fn folder(files: &[(&str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    dir
}

fn join(dir: &Path, name: &str) -> String {
    dir.join(name).to_string_lossy().into_owned()
}

fn local(dir: &Path) -> SharedEnv {
    Arc::new(LocalExecutionEnv::new(LocalEnvOptions::new(dir.to_string_lossy().into_owned())))
}

fn contents(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap()
}

fn listed(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn sorted(names: &[&str]) -> Vec<String> {
    let mut names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    names.sort();
    names
}

async fn run_read(dir: &Path, path: &str) -> pi_durable::DurableResult<ToolExecutionResult> {
    execute_read(&ReadToolOptions::default(), args(json!({ "path": path })), FakeApi::new(Some(local(dir))), ctx())
        .await
}

async fn read(dir: &Path, path: &str) -> String {
    text_output(&run_read(dir, path).await.unwrap())
}

async fn run_edit(dir: &Path, path: &str) -> pi_durable::DurableResult<ToolExecutionResult> {
    let edits = json!({ "path": path, "edits": [{ "oldText": "before", "newText": "after" }] });
    execute_edit(args(edits), FakeApi::new(Some(local(dir))), ctx()).await
}

async fn edit(dir: &Path, path: &str) {
    run_edit(dir, path).await.unwrap();
}

async fn write(dir: &Path, path: &str, content: &str) {
    let input = json!({ "path": path, "content": content });
    execute_write(args(input), FakeApi::new(Some(local(dir))), ctx()).await.unwrap();
}

/// The file error a tool threw.
fn file_error(error: &DurableError) -> Option<&FileError> {
    match error {
        DurableError::Chord(ChordError::Other(inner)) => inner.downcast_ref::<FileError>(),
        _ => None,
    }
}

/// A file URL of `path`, each name percent-encoded as `encodeURIComponent` does (upstream `pathToFileURL`).
#[cfg(unix)]
fn file_url(path: &str) -> String {
    let names: Vec<String> = path.split('/').map(encode).collect();
    format!("file://{}", names.join("/"))
}

#[cfg(unix)]
fn encode(name: &str) -> String {
    name.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

// A name holding a Unicode space, read as written.

#[tokio::test]
async fn reads_and_edits_a_name_with_a_unicode_space_not_its_plain_space_sibling() {
    for (name, plain) in NAMES {
        let dir = folder(&[(name, "before: real"), (plain, "before: sibling")]);
        assert_eq!(read(dir.path(), name).await, "before: real");
        edit(dir.path(), name).await;
        assert_eq!(contents(dir.path(), name), "after: real");
        assert_eq!(contents(dir.path(), plain), "before: sibling");
    }
}

#[tokio::test]
async fn reads_a_name_with_a_unicode_space_alone() {
    for (name, _) in NAMES {
        assert_eq!(read(folder(&[(name, "only")]).path(), name).await, "only");
    }
}

#[tokio::test]
async fn fails_on_the_path_as_written_when_nothing_matches() {
    let dir = folder(&[]);
    let failure = run_read(dir.path(), CJK).await.unwrap_err();
    let error = file_error(&failure).expect("a file error");
    assert_eq!(error.path.as_deref(), Some(join(dir.path(), CJK).as_str()));
}

// A spelling a model gets wrong, read through the fallbacks.

#[tokio::test]
async fn finds_a_macos_screenshot_s_u_202f_name_from_a_plain_space() {
    let dir = folder(&[(SCREENSHOT, "before: shot")]);
    assert_eq!(read(dir.path(), SCREENSHOT_PLAIN).await, "before: shot");
    edit(dir.path(), SCREENSHOT_PLAIN).await;
    assert_eq!(listed(dir.path()), [SCREENSHOT]);
    assert_eq!(contents(dir.path(), SCREENSHOT), "after: shot");
}

#[tokio::test]
async fn finds_a_plain_space_name_from_a_no_break_or_ideographic_space() {
    let dir = folder(&[(NBSP_PLAIN, "notes"), (CJK_PLAIN, "memo")]);
    assert_eq!(read(dir.path(), NBSP).await, "notes");
    assert_eq!(read(dir.path(), CJK).await, "memo");
}

#[tokio::test]
async fn finds_a_plain_space_name_s_variant_from_a_no_break_space() {
    let dir = folder(&[("Capture d\u{2019}écran 2024-01-01.png", "capture")]);
    assert_eq!(read(dir.path(), "Capture d'écran\u{00A0}2024-01-01.png").await, "capture");
}

// A write.

#[tokio::test]
async fn creates_a_name_with_a_unicode_space_exactly_leaving_its_plain_space_sibling_alone() {
    for (name, plain) in NAMES {
        let dir = folder(&[(plain, "sibling")]);
        write(dir.path(), name, "written").await;
        assert_eq!(listed(dir.path()), sorted(&[name, plain]));
        assert_eq!(contents(dir.path(), name), "written");
        assert_eq!(contents(dir.path(), plain), "sibling");
    }
}

#[tokio::test]
async fn never_rewrites_the_name_to_an_existing_variant() {
    let dir = folder(&[(SCREENSHOT, "shot")]);
    write(dir.path(), SCREENSHOT_PLAIN, "new").await;
    assert_eq!(listed(dir.path()), sorted(&[SCREENSHOT, SCREENSHOT_PLAIN]));
    assert_eq!(contents(dir.path(), SCREENSHOT), "shot");
}

// The spellings tried.

/// `path`'s forms in the order tried: as given, U+202F before AM, NFD, a curly apostrophe, NFD and curly.
fn forms(path: &str) -> Vec<String> {
    let decomposed: String = path.nfd().collect();
    vec![
        path.to_owned(),
        path.replacen(" AM.", "\u{202F}AM.", 1),
        decomposed.clone(),
        path.replacen('\'', "\u{2019}", 1),
        decomposed.replacen('\'', "\u{2019}", 1),
    ]
}

fn unique(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    items.into_iter().filter(|item| seen.insert(item.clone())).collect()
}

type Place = Box<dyn Fn(&str) -> String + Send + Sync>;
/// Answers `exists` for a path, given how many checks were asked with this one.
type Answer = Box<dyn Fn(&str, usize) -> FileResult<bool> + Send + Sync>;

/// An environment placing paths with `place` and answering `exists` with `answer`, recording both.
struct FakeEnv {
    place: Place,
    answer: Answer,
    placed: Mutex<Vec<String>>,
    asked: Mutex<Vec<String>>,
}

impl FakeEnv {
    fn new(
        place: impl Fn(&str) -> String + Send + Sync + 'static,
        answer: impl Fn(&str, usize) -> FileResult<bool> + Send + Sync + 'static,
    ) -> Self {
        Self { place: Box::new(place), answer: Box::new(answer), placed: Mutex::default(), asked: Mutex::default() }
    }

    fn placed(&self) -> Vec<String> {
        self.placed.lock().unwrap().clone()
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

fn no(_: &str, _: usize) -> FileResult<bool> {
    Ok(false)
}

fn yes(_: &str, _: usize) -> FileResult<bool> {
    Ok(true)
}

fn posix(path: &str) -> String {
    format!("/work/{path}")
}

#[async_trait]
impl FileSystem for FakeEnv {
    fn id(&self) -> &str {
        "fake"
    }
    fn cwd(&self) -> String {
        "/work".into()
    }
    async fn absolute_path(&self, path: &str, _: &Context) -> FileResult<String> {
        self.placed.lock().unwrap().push(path.to_owned());
        Ok((self.place)(path))
    }
    async fn exists(&self, path: &str, _: &Context) -> FileResult<bool> {
        let count = {
            let mut asked = self.asked.lock().unwrap();
            asked.push(path.to_owned());
            asked.len()
        };
        (self.answer)(path, count)
    }
    async fn join_path(&self, _: &[String], _: &Context) -> FileResult<String> {
        unreachable!()
    }
    async fn read_text_file(&self, _: &str, _: &Context) -> FileResult<String> {
        unreachable!()
    }
    async fn open_text_line_reader(&self, _: &str, _: &Context) -> FileResult<Box<dyn TextLineReader>> {
        unreachable!()
    }
    async fn read_text_lines(&self, _: &str, _: Option<usize>, _: &Context) -> FileResult<Vec<String>> {
        unreachable!()
    }
    async fn read_binary_file(&self, _: &str, _: &Context) -> FileResult<Vec<u8>> {
        unreachable!()
    }
    async fn open_binary_reader(&self, _: &str, _: bool, _: &Context) -> FileResult<Box<dyn BinaryReader>> {
        unreachable!()
    }
    async fn write_file(&self, _: &str, _: &[u8], _: &Context) -> FileResult<()> {
        unreachable!()
    }
    async fn append_file(&self, _: &str, _: &[u8], _: &Context) -> FileResult<()> {
        unreachable!()
    }
    async fn truncate_file(&self, _: &str, _: u64, _: &Context) -> FileResult<()> {
        unreachable!()
    }
    async fn flush_file(&self, _: &str, _: &Context) -> FileResult<()> {
        unreachable!()
    }
    async fn rename_file(&self, _: &str, _: &str, _: &Context) -> FileResult<()> {
        unreachable!()
    }
    async fn file_info(&self, _: &str, _: &Context) -> FileResult<FileInfo> {
        unreachable!()
    }
    async fn list_dir(&self, _: &str, _: &Context) -> FileResult<Vec<FileInfo>> {
        unreachable!()
    }
    async fn open_dir_reader(&self, _: &str, _: &Context) -> FileResult<Box<dyn DirReader>> {
        unreachable!()
    }
    async fn watch(&self, _: &[WatchTarget], _: WatchListener, _: &Context) -> FileResult<Box<dyn FileWatcher>> {
        unreachable!()
    }
    async fn canonical_path(&self, _: &str, _: &Context) -> FileResult<String> {
        unreachable!()
    }
    async fn create_dir(&self, _: &str, _: bool, _: &Context) -> FileResult<()> {
        unreachable!()
    }
    async fn remove(&self, _: &str, _: RemoveOptions, _: &Context) -> FileResult<()> {
        unreachable!()
    }
    async fn create_temp_dir(&self, _: Option<&str>, _: &Context) -> FileResult<String> {
        unreachable!()
    }
    async fn create_temp_file(&self, _: TempFileOptions, _: &Context) -> FileResult<String> {
        unreachable!()
    }
    async fn cleanup(&self, _: &Context) {}
}

#[async_trait]
impl Shell for FakeEnv {
    async fn exec(&self, _: ShellCommand, _: ShellExecOptions, _: &Context) -> Result<ShellExecResult, ExecutionError> {
        unreachable!()
    }
}

async fn resolve(env: &FakeEnv, path: &str) -> ToolPath {
    resolve_read_tool_path(env, path, &ctx()).await.unwrap()
}

#[tokio::test]
async fn tries_each_place_in_order_and_once_stopping_at_the_first_that_exists() {
    let windows = |path: &str| format!("C:\\work\\{path}");
    for place in [posix as fn(&str) -> String, windows] {
        let path = "d'\u{00e9}\u{3000} AM.txt";
        let expected = unique(forms(path).into_iter().chain(forms("d'\u{00e9}  AM.txt")).map(|form| place(&form)));
        for hit in 0..=expected.len() {
            let env = FakeEnv::new(place, move |_, count| Ok(count == hit + 1));
            let found = resolve(&env, path).await;
            assert_eq!(found.absolute_path, *expected.get(hit).unwrap_or(&expected[0]));
            assert_eq!(env.asked(), expected[..(hit + 1).min(expected.len())]);
        }
    }
}

#[tokio::test]
async fn places_each_spelling_only_once_the_ones_before_it_named_nothing() {
    let env = FakeEnv::new(posix, yes);
    let found = resolve(&env, NBSP).await;
    assert_eq!(found, ToolPath { spelling: NBSP.into(), absolute_path: posix(NBSP) });
    assert_eq!(env.placed(), [NBSP]);
    assert_eq!(env.asked(), [posix(NBSP)]);
}

#[tokio::test]
async fn finds_the_first_spelling_a_normalization_insensitive_store_holds() {
    let key = |path: &str| path.nfd().collect::<String>();
    let files = Arc::new(Mutex::new(HashSet::new()));
    let held = files.clone();
    let env = FakeEnv::new(posix, move |path, _| Ok(held.lock().unwrap().contains(&key(path))));
    let path = "10 AM.d'\u{00e9}\u{2000}memo";
    let names = unique(forms(path).into_iter().chain(forms(&path.replace('\u{2000}', " "))));
    for name in &names {
        files.lock().unwrap().insert(key(&posix(name)));
    }
    let next = || names.iter().find(|name| files.lock().unwrap().contains(&key(&posix(name)))).cloned();
    while let Some(name) = next() {
        assert_eq!(resolve(&env, path).await.absolute_path, posix(&name));
        files.lock().unwrap().remove(&key(&posix(&name)));
    }
}

// A file URL's forms are written back name by name, percent-encoded: a `%`, `\`, tab or `#` in a name stays in it.
#[cfg(unix)]
#[tokio::test]
async fn edits_only_the_plain_space_spelling_of_a_url() {
    for (given, wrong) in [
        ("Q%20A\u{3000}B.md", "Q A\u{3000}B.md"),
        ("Q\\A\u{3000}B.md", "Q/A\u{3000}B.md"),
        ("Q\tA\u{3000}B.md", "QA\u{3000}B.md"),
        ("Q#A\u{3000}B.md", "Q/A\u{3000}B.md"),
    ] {
        let dir = folder(&[]);
        let expected = dir.path().join(given.replace('\u{3000}', " "));
        let sibling = dir.path().join(wrong);
        std::fs::create_dir_all(sibling.parent().unwrap()).unwrap();
        std::fs::write(&expected, "before").unwrap();
        std::fs::write(&sibling, "before").unwrap();
        edit(dir.path(), &file_url(&join(dir.path(), given))).await;
        let after = [std::fs::read_to_string(&expected).unwrap(), std::fs::read_to_string(&sibling).unwrap()];
        assert_eq!(after, ["after", "before"], "{given:?}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn edits_a_name_with_a_percent_through_its_own_url() {
    for name in ["100%.md", "100%\u{3000}done.md"] {
        let dir = folder(&[(name, "before")]);
        edit(dir.path(), &file_url(&join(dir.path(), name))).await;
        assert_eq!(contents(dir.path(), name), "after", "{name:?}");
    }
}

#[tokio::test]
async fn keeps_a_file_url_s_host_and_drive_in_its_forms() {
    for prefix in ["file:///C:/notes", "file://server/share"] {
        let env = FakeEnv::new(str::to_owned, no);
        resolve(&env, &format!("{prefix}/10%20AM.txt")).await;
        assert_eq!(env.placed()[..2], [format!("{prefix}/10%20AM.txt"), format!("{prefix}/10%E2%80%AFAM.txt")]);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn varies_a_file_url_s_decoded_path_the_url_as_given_first() {
    let dir = folder(&[("10\u{202F}AM.txt", "needle")]);
    assert_eq!(read(dir.path(), &file_url(&join(dir.path(), "10 AM.txt"))).await, "needle");
    let env = FakeEnv::new(str::to_owned, no);
    let url = file_url("/work/caf\u{00e9} 10 AM.txt");
    resolve(&env, &url).await;
    let placed = env.placed();
    assert_eq!(placed[0], url);
    assert!(placed.contains(&file_url("/work/caf\u{00e9} 10\u{202F}AM.txt")), "{placed:?}");
}

// Windows reports a path through a file as not found, not ENOTDIR, so there the lookup moves on.
#[cfg(unix)]
#[tokio::test]
async fn stops_on_a_file_where_a_folder_was_expected_never_editing_a_sibling_folder_s_file() {
    let dir = folder(&[("my\u{3000}dir", "a file")]);
    std::fs::create_dir(dir.path().join("my dir")).unwrap();
    std::fs::write(dir.path().join("my dir").join("file.md"), "before").unwrap();
    assert!(run_edit(dir.path(), "my\u{3000}dir/file.md").await.is_err());
    assert_eq!(contents(&dir.path().join("my dir"), "file.md"), "before");
}

#[tokio::test]
async fn asks_nothing_about_a_path_with_one_spelling() {
    let env = FakeEnv::new(posix, yes);
    let found = resolve(&env, "plan.md").await;
    assert_eq!(found, ToolPath { spelling: "plan.md".into(), absolute_path: "/work/plan.md".into() });
    assert!(env.asked().is_empty());
}

#[tokio::test]
async fn ends_the_lookup_on_a_failing_check() {
    for prefix in ["C:\\work", "\\\\server\\share\\a"] {
        let place = move |path: &str| format!("{prefix}\\{path}");
        let missing = FakeEnv::new(place, no);
        let input = "10\u{202F}AM.txt";
        assert_eq!(resolve(&missing, input).await.absolute_path, place(input));
        assert_eq!(missing.asked(), [place(input), place("10 AM.txt")]);
        let offline = |_: &str, _| Err(FileError::new(FileErrorCode::Unknown, "offline", None));
        let failing = FakeEnv::new(place, offline);
        let error = resolve_read_tool_path(&failing, input, &ctx()).await.unwrap_err();
        assert!(error.to_string().contains("offline"), "{error}");
        assert_eq!(failing.asked().len(), 1);
    }
}

#[tokio::test]
async fn varies_only_the_given_spelling_never_the_working_folder() {
    let root = folder(&[]);
    let cwd = root.path().join("O'Brien");
    std::fs::create_dir(&cwd).unwrap();
    std::fs::create_dir(root.path().join("O\u{2019}Brien")).unwrap();
    std::fs::write(root.path().join("O\u{2019}Brien").join("plan.md"), "before").unwrap();
    assert!(run_edit(&cwd, "plan.md").await.is_err());
    assert_eq!(contents(&root.path().join("O\u{2019}Brien"), "plan.md"), "before");
}

// A store that treats NFC and NFD as one name (APFS) removes both forms at once: each step expects the first spelling
// still on disk. Distinct forms' order is the fake store's test above.
#[tokio::test]
async fn finds_the_first_spelling_still_on_disk_for_every_unicode_space() {
    let spaces = [0xa0].into_iter().chain(0x2000..=0x200a).chain([0x202f, 0x205f, 0x3000]);
    for code in spaces {
        let dir = folder(&[]);
        let env = local(dir.path());
        let space = char::from_u32(code).unwrap();
        let path = format!("10 AM.d'\u{00e9}{space}memo");
        let names = unique(forms(&path).into_iter().chain(forms(&path.replace(space, " "))));
        for name in &names {
            std::fs::write(dir.path().join(name), "x").unwrap();
        }
        let on_disk = || names.iter().find(|name| dir.path().join(name).exists()).cloned();
        while let Some(next) = on_disk() {
            let found = resolve_read_tool_path(env.as_ref(), &path, &ctx()).await.unwrap();
            assert_eq!(found.absolute_path, join(dir.path(), &next));
            std::fs::remove_file(dir.path().join(&next)).unwrap();
        }
        let found = resolve_read_tool_path(env.as_ref(), &path, &ctx()).await.unwrap();
        assert_eq!(found.absolute_path, join(dir.path(), &path));
    }
}

// An entry named as written wins over other spellings.

#[tokio::test]
async fn an_entry_named_as_written_that_is_a_folder_fails_read_and_edit_and_the_sibling_stays() {
    let dir = folder(&[(CJK_PLAIN, "before")]);
    std::fs::create_dir(dir.path().join(CJK)).unwrap();
    assert!(run_read(dir.path(), CJK).await.is_err());
    assert!(run_edit(dir.path(), CJK).await.is_err());
    assert_eq!(contents(dir.path(), CJK_PLAIN), "before");
}

#[cfg(unix)]
#[tokio::test]
async fn an_entry_named_as_written_that_links_to_a_file_is_edited_through_the_link_and_the_sibling_stays() {
    let dir = folder(&[("target", "before"), (CJK_PLAIN, "before")]);
    std::os::unix::fs::symlink("target", dir.path().join(CJK)).unwrap();
    edit(dir.path(), CJK).await;
    assert_eq!(contents(dir.path(), "target"), "after");
    assert_eq!(contents(dir.path(), CJK_PLAIN), "before");
}

// An edit found by another spelling.

#[tokio::test]
async fn an_edit_found_by_another_spelling_names_that_spelling_in_its_message_and_patch() {
    let dir = folder(&[(CJK_PLAIN, "before")]);
    let result = run_edit(dir.path(), CJK).await.unwrap();
    assert_eq!(text_output(&result), format!("Successfully replaced 1 block(s) in {CJK_PLAIN}."));
    let details = result.details.as_ref().map(Value::from).unwrap();
    let patch = details["patch"].as_str().unwrap();
    assert!(patch.contains(CJK_PLAIN) && !patch.contains(CJK), "{patch}");
}
