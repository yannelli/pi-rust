use serde_json::json;

use super::{run, text};

fn setup(content: &[u8]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("f.txt"), content).unwrap();
    dir
}

fn read(dir: &tempfile::TempDir) -> String {
    std::fs::read_to_string(dir.path().join("f.txt")).unwrap()
}

#[tokio::test]
async fn unique_replacement_with_diff_details() {
    let dir = setup(b"alpha\nbeta\ngamma\n");
    let args = json!({ "path": "f.txt", "edits": [{ "oldText": "beta", "newText": "BETA" }] });
    let result = run("edit", dir.path(), args).await.unwrap();
    assert_eq!(text(&result), "Successfully replaced 1 block(s) in f.txt.");
    assert_eq!(read(&dir), "alpha\nBETA\ngamma\n");
    let details = result.details.unwrap();
    assert_eq!(details["diff"], " 1 alpha\n-2 beta\n+2 BETA\n 3 gamma");
    assert_eq!(details["firstChangedLine"], 2);
    let patch = details["patch"].as_str().unwrap();
    assert!(patch.starts_with("--- f.txt\n+++ f.txt\n@@ -1,3 +1,3 @@\n"), "{patch}");
    assert!(patch.contains("-beta\n+BETA\n"));
}

#[tokio::test]
async fn ambiguous_match_is_error() {
    let dir = setup(b"x = 1\nx = 1\n");
    let args = json!({ "path": "f.txt", "edits": [{ "oldText": "x = 1", "newText": "y" }] });
    let err = run("edit", dir.path(), args).await.unwrap_err().to_string();
    assert!(err.starts_with("Found 2 occurrences of the text in f.txt. The text must be unique."), "{err}");
    assert_eq!(read(&dir), "x = 1\nx = 1\n");
}

#[tokio::test]
async fn missing_match_and_missing_file_are_errors() {
    let dir = setup(b"hello\n");
    let args = json!({ "path": "f.txt", "edits": [{ "oldText": "absent", "newText": "y" }] });
    let err = run("edit", dir.path(), args).await.unwrap_err().to_string();
    assert!(err.starts_with("Could not find the exact text in f.txt."), "{err}");
    let args = json!({ "path": "nope.txt", "edits": [{ "oldText": "a", "newText": "b" }] });
    let err = run("edit", dir.path(), args).await.unwrap_err().to_string();
    assert_eq!(err, "Could not edit file: nope.txt. Error code: ENOENT.");
    let err = run("edit", dir.path(), json!({ "path": "f.txt", "edits": [] })).await.unwrap_err().to_string();
    assert!(err.contains("edits must contain at least one replacement"));
}

#[tokio::test]
async fn multiple_edits_against_original() {
    let dir = setup(b"one\ntwo\nthree\nfour\n");
    let args = json!({ "path": "f.txt", "edits": [
        { "oldText": "four", "newText": "4" },
        { "oldText": "one", "newText": "1" }
    ] });
    let result = run("edit", dir.path(), args).await.unwrap();
    assert_eq!(text(&result), "Successfully replaced 2 block(s) in f.txt.");
    assert_eq!(read(&dir), "1\ntwo\nthree\n4\n");

    let args = json!({ "path": "f.txt", "edits": [
        { "oldText": "1\ntwo", "newText": "a" },
        { "oldText": "two\nthree", "newText": "b" }
    ] });
    let err = run("edit", dir.path(), args).await.unwrap_err().to_string();
    assert!(err.contains("overlap"), "{err}");
    let args =
        json!({ "path": "f.txt", "edits": [{ "oldText": "1", "newText": "x" }, { "oldText": "zzz", "newText": "y" }] });
    let err = run("edit", dir.path(), args).await.unwrap_err().to_string();
    assert!(err.starts_with("Could not find edits[1] in f.txt."), "{err}");
}

#[tokio::test]
async fn preserves_crlf_and_bom() {
    let dir = setup("\u{FEFF}first\r\nsecond\r\nthird\r\n".as_bytes());
    let args = json!({ "path": "f.txt", "edits": [{ "oldText": "first\nsecond", "newText": "1st\n2nd" }] });
    run("edit", dir.path(), args).await.unwrap();
    assert_eq!(read(&dir), "\u{FEFF}1st\r\n2nd\r\nthird\r\n");
}

async fn edit_bytes(content: &str, edits: serde_json::Value) -> (Vec<u8>, serde_json::Value) {
    let dir = setup(content.as_bytes());
    let result = run("edit", dir.path(), json!({ "path": "f.txt", "edits": edits })).await.unwrap();
    (std::fs::read(dir.path().join("f.txt")).unwrap(), result.details.unwrap())
}

#[tokio::test]
async fn inserted_lines_get_the_file_line_ending() {
    let edits = json!([{ "oldText": "second\nthird", "newText": "2a\r\n2b\nthird!" }]);
    assert_eq!(edit_bytes("first\r\nsecond\r\nthird", edits.clone()).await.0, b"first\r\n2a\r\n2b\r\nthird!");
    assert_eq!(edit_bytes("first\nsecond\nthird", edits).await.0, b"first\n2a\n2b\nthird!");
}

// #8544
#[tokio::test]
async fn untouched_lines_keep_their_line_endings() {
    let edit = |old: &str, new: &str| json!([{ "oldText": old, "newText": new }]);
    assert_eq!(edit_bytes("a\nb\r\nX = 1\r\n", edit("X = 1", "X = 2")).await.0, b"a\nb\r\nX = 2\r\n");
    assert_eq!(edit_bytes("a\r\nb\nc", edit("c", "C")).await.0, b"a\r\nb\nC");
    assert_eq!(edit_bytes("a\rb\nX = 1\n", edit("X = 1", "X = 2")).await.0, b"a\rb\nX = 2\n");
    let edits = json!([{ "oldText": "lf1\n", "newText": "A\nB\n" }, { "oldText": "cr1\n", "newText": "C\nD\n" }]);
    assert_eq!(edit_bytes("lf1\nlf2\ncr1\r\ncr2\r\n", edits).await.0, b"A\nB\nlf2\nC\r\nD\r\ncr2\r\n");
    // Fuzzy matching widens the edit to whole lines.
    assert_eq!(edit_bytes("a\r\nfoo   \r\nb\n", edit("foo\n", "FOO\n")).await.0, b"a\r\nFOO\r\nb\n");
}

// A kept CR and an LF meeting at a splice seam must not merge into one CRLF line break.
#[tokio::test]
async fn kept_lone_cr_does_not_merge_with_a_line_feed_after_it() {
    use crate::tools::edit_diff::{DEFAULT_CONTEXT_LINES, generate_unified_patch};
    // Inserted text starting with LF after a kept lone CR, then deleted text between a kept lone CR and an LF.
    for (new_text, written, diffed) in [("\nB", "a\r\n\nB\nc", "a\n\nB\nc"), ("", "a\r\n\nc", "a\n\nc")] {
        let (bytes, details) = edit_bytes("a\rb\nc", json!([{ "oldText": "b", "newText": new_text }])).await;
        assert_eq!(bytes, written.as_bytes());
        assert_eq!(details["patch"], generate_unified_patch("f.txt", "a\nb\nc", diffed, DEFAULT_CONTEXT_LINES));
    }
}

#[test]
fn inserted_cr_line_ending_does_not_merge_with_a_kept_line_feed() {
    use crate::tools::edit_diff::{TextReplacement, apply_replacements_to_original, normalize_to_lf};
    // Only files without LF give inserted text CR line endings, so check the seam directly.
    let replacement = TextReplacement { match_index: 2, match_length: 1, new_text: "\r".into() };
    let written = apply_replacements_to_original("a\rb\nc", &[replacement]);
    assert_eq!(normalize_to_lf(&written), "a\n\n\nc");
}

#[test]
fn written_content_normalizes_to_the_diffed_content_for_random_mixed_line_endings() {
    use crate::tools::edit_diff::{
        Edit, apply_edits_to_normalized_content, apply_replacements_to_original, normalize_to_lf,
    };
    let mut seed: u64 = 1;
    let mut random = |n: usize| {
        seed = (seed.wrapping_mul(1_103_515_245).wrapping_add(12_345)) & 0x7fff_ffff;
        // The high bits: the low bits of this generator repeat with a short period.
        (seed as f64 / f64::from(0x8000_0000u32) * n as f64) as usize
    };
    let endings = ["\n", "\r\n", "\r", ""];
    for _ in 0..3000 {
        let mut original = String::new();
        for _ in 0..random(12) + 1 {
            let spaces = if random(5) == 0 { "  " } else { "" };
            original += &format!("w{}{spaces}{}", random(100), endings[random(4)]);
        }
        let normalized = normalize_to_lf(&original);
        let start = random(normalized.len());
        let old_text = normalized[start..(start + 1 + random(12)).min(normalized.len())].to_string();
        let new_text = ["", "\n", "X\n", "\nY", "\r", "Z"][random(6)].to_string();
        // Duplicates, missing text and no-op edits fail.
        let Ok(applied) = apply_edits_to_normalized_content(&normalized, &[Edit { old_text, new_text }], "f.txt")
        else {
            continue;
        };
        let written = apply_replacements_to_original(&original, &applied.replacements);
        assert_eq!(normalize_to_lf(&written), applied.new_content, "{original:?}");
    }
}

#[tokio::test]
async fn fuzzy_match_keeps_untouched_lines() {
    let dir = setup("keep  \nsay \u{201C}hi\u{201D}\nend  \n".as_bytes());
    let args = json!({ "path": "f.txt", "edits": [{ "oldText": "say \"hi\"", "newText": "say \"bye\"" }] });
    run("edit", dir.path(), args).await.unwrap();
    assert_eq!(read(&dir), "keep  \nsay \"bye\"\nend  \n");
}

#[tokio::test]
async fn accepts_legacy_and_stringified_edit_arguments() {
    let dir = setup(b"a b c\n");
    run("edit", dir.path(), json!({ "path": "f.txt", "oldText": "a", "newText": "A" })).await.unwrap();
    let edits = r#"[{"oldText":"b","newText":"B"}]"#;
    run("edit", dir.path(), json!({ "path": "f.txt", "edits": edits })).await.unwrap();
    run("edit", dir.path(), json!({ "path": "f.txt", "edits": { "oldText": "c", "newText": "C" } })).await.unwrap();
    assert_eq!(read(&dir), "A B C\n");
}

#[tokio::test]
async fn identical_replacement_is_error() {
    let dir = setup(b"same\n");
    let args = json!({ "path": "f.txt", "edits": [{ "oldText": "same", "newText": "same" }] });
    let err = run("edit", dir.path(), args).await.unwrap_err().to_string();
    assert!(err.starts_with("No changes made to f.txt."), "{err}");
}

#[test]
fn display_diff_elides_distant_context() {
    use crate::tools::edit_diff::{DEFAULT_CONTEXT_LINES, generate_diff_string};
    let old: String = (1..=20).map(|i| format!("l{i}\n")).collect();
    let new = old.replace("l10\n", "X\n");
    let (diff, first) = generate_diff_string(&old, &new, DEFAULT_CONTEXT_LINES);
    assert_eq!(first, Some(10));
    let lines: Vec<&str> = diff.lines().collect();
    assert_eq!(lines.first(), Some(&"    ..."));
    assert!(lines.contains(&"-10 l10") && lines.contains(&"+10 X"));
    assert_eq!(lines.last(), Some(&"    ..."));
    assert_eq!(lines.len(), 1 + 4 + 2 + 4 + 1);
}
