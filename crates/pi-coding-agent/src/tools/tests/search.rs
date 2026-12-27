use std::path::Path;

use serde_json::json;

use super::{run, text};

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

/// A git-like tree: `.git` marker, a .gitignore, hidden files, and nested sources.
fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join(".git")).unwrap();
    write(root, ".gitignore", "ignored/\n*.log\n");
    write(root, "src/main.rs", "fn main() {\n    println!(\"Hello\");\n}\n");
    write(root, "src/lib.rs", "pub fn hello() {}\n// TODO: more\n");
    write(root, "src/util/helpers.rs", "fn helper() {}\n// todo lower\n");
    write(root, "ignored/skip.rs", "fn main() {}\n");
    write(root, "debug.log", "fn main() {}\n");
    write(root, ".hidden.rs", "fn main() {}\n");
    write(root, "notes.txt", "a.b\naxb\n");
    dir
}

#[tokio::test]
async fn grep_regex_respects_gitignore_and_includes_hidden() {
    let dir = fixture();
    let out = text(&run("grep", dir.path(), json!({ "pattern": "fn ma.n" })).await.unwrap());
    assert_eq!(out, ".hidden.rs:1: fn main() {}\nsrc/main.rs:1: fn main() {");
}

#[tokio::test]
async fn grep_literal_and_ignore_case() {
    let dir = fixture();
    let out = text(&run("grep", dir.path(), json!({ "pattern": "a.b", "literal": true })).await.unwrap());
    assert_eq!(out, "notes.txt:1: a.b");
    let out = text(&run("grep", dir.path(), json!({ "pattern": "a.b" })).await.unwrap());
    assert_eq!(out, "notes.txt:1: a.b\nnotes.txt:2: axb");
    let out = text(&run("grep", dir.path(), json!({ "pattern": "todo", "ignoreCase": true })).await.unwrap());
    assert_eq!(out, "src/lib.rs:2: // TODO: more\nsrc/util/helpers.rs:2: // todo lower");
    let out = text(&run("grep", dir.path(), json!({ "pattern": "nothing-here" })).await.unwrap());
    assert_eq!(out, "No matches found");
}

#[tokio::test]
async fn grep_glob_context_limit_and_single_file() {
    let dir = fixture();
    let args = json!({ "pattern": "fn", "glob": "**/util/*.rs" });
    assert_eq!(text(&run("grep", dir.path(), args).await.unwrap()), "src/util/helpers.rs:1: fn helper() {}");
    let args = json!({ "pattern": "println", "path": "src", "context": 1 });
    let out = text(&run("grep", dir.path(), args).await.unwrap());
    assert_eq!(out, "main.rs-1- fn main() {\nmain.rs:2:     println!(\"Hello\");\nmain.rs-3- }");
    let result = run("grep", dir.path(), json!({ "pattern": "fn", "limit": 2 })).await.unwrap();
    let out = text(&result);
    assert!(out.ends_with("[2 matches limit reached. Use limit=4 for more, or refine pattern]"), "{out}");
    assert_eq!(result.details.unwrap()["matchLimitReached"], 2);
    let out = text(&run("grep", dir.path(), json!({ "pattern": "hello", "path": "src/lib.rs" })).await.unwrap());
    assert_eq!(out, "lib.rs:1: pub fn hello() {}");
    assert!(run("grep", dir.path(), json!({ "pattern": "x", "path": "missing" })).await.is_err());
    assert!(run("grep", dir.path(), json!({ "pattern": "(" })).await.is_err());
}

// Upstream #11807: a folder glob was matched from pi's working directory.
#[tokio::test]
async fn grep_resolves_folder_globs_relative_to_path() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "repo/migrations/main/a.js", "hello\n");
    write(dir.path(), "repo/nested/migrations/main/b.js", "hello\n");
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path().join("repo"), dir.path().join("link")).unwrap();
    let paths: &[&str] = if cfg!(unix) { &["repo", "link"] } else { &["repo"] };
    let (top, nested) = ("migrations/main/a.js:1: hello", "nested/migrations/main/b.js:1: hello");
    let both = format!("{top}\n{nested}");
    for path in paths {
        for (glob, expected) in [
            ("migrations/main/*.js", top),
            ("**/migrations/main/*.js", &both),
            ("./migrations/main/*.js", top),
            ("!./migrations/**", nested),
        ] {
            let args = json!({ "pattern": "hello", "path": path, "glob": glob });
            assert_eq!(text(&run("grep", dir.path(), args).await.unwrap()), expected, "{path} {glob}");
        }
    }
    let args = json!({ "pattern": "hello", "path": "repo/migrations/main/a.js", "glob": "*.ts" });
    let out = text(&run("grep", dir.path(), args).await.unwrap());
    assert_eq!(out, "a.js:1: hello", "a file named directly is searched whatever the glob");
}

// Upstream #11398: a lone CR shifted every later context line by one.
#[tokio::test]
async fn grep_context_lines_stay_aligned_when_a_file_has_a_lone_cr() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "lone-cr.txt", "before\rprogress\nneedle\nafter");
    let args = json!({ "pattern": "needle", "path": "lone-cr.txt", "context": 1 });
    let out = text(&run("grep", dir.path(), args).await.unwrap());
    assert_eq!(out, "lone-cr.txt-1- beforeprogress\nlone-cr.txt:2: needle\nlone-cr.txt-3- after");
}

#[tokio::test]
async fn grep_truncates_long_lines() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "long.txt", &format!("match {}\n", "z".repeat(600)));
    let result = run("grep", dir.path(), json!({ "pattern": "match" })).await.unwrap();
    assert!(text(&result).contains("... [truncated]"));
    assert_eq!(result.details.unwrap()["linesTruncated"], true);
}

#[tokio::test]
async fn find_glob_respects_gitignore() {
    let dir = fixture();
    let out = text(&run("find", dir.path(), json!({ "pattern": "*.rs" })).await.unwrap());
    assert_eq!(out, ".hidden.rs\nsrc/lib.rs\nsrc/main.rs\nsrc/util/helpers.rs");
    let out = text(&run("find", dir.path(), json!({ "pattern": "src/*.rs" })).await.unwrap());
    assert_eq!(out, "src/lib.rs\nsrc/main.rs");
    let out = text(&run("find", dir.path(), json!({ "pattern": "util" })).await.unwrap());
    assert_eq!(out, "src/util/");
    let out = text(&run("find", dir.path(), json!({ "pattern": "*.log" })).await.unwrap());
    assert_eq!(out, "No files found matching pattern");
}

/// Upstream #12066: a project in `.../src/app` with `src`, `lib`, `test`, and `pkg/src` sources.
fn ancestor_glob_project(root: &Path) {
    for rel in ["src/a.ts", "lib/b.ts", "test/c.ts", "pkg/src/d.ts"] {
        write(root, rel, "");
    }
}

async fn find_sorted(search_path: &Path, pattern: &str) -> Vec<String> {
    let out = text(&run("find", search_path, json!({ "pattern": pattern })).await.unwrap());
    if out == "No files found matching pattern" {
        return Vec::new();
    }
    let mut results: Vec<String> = out.split('\n').map(str::to_string).collect();
    results.sort();
    results
}

// Upstream #12066: path patterns matched through folders above the search path.
#[tokio::test]
async fn find_path_patterns_do_not_match_through_an_ancestor_folder() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("src/app");
    ancestor_glob_project(&project);
    assert_eq!(find_sorted(&project, "src/**/*.ts").await, ["src/a.ts"]);
    assert!(find_sorted(&project, "app/**/*.ts").await.is_empty());
}

#[tokio::test]
async fn find_anchors_path_patterns_at_the_search_path() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("src/app");
    ancestor_glob_project(&project);
    assert_eq!(find_sorted(&project, "src/*.ts").await, ["src/a.ts"]);
    assert_eq!(find_sorted(&project, "./src/*.ts").await, ["src/a.ts"]);
    assert_eq!(find_sorted(&project, "pkg/src/*.ts").await, ["pkg/src/d.ts"]);
    assert_eq!(find_sorted(&project, "**/src/*.ts").await, ["pkg/src/d.ts", "src/a.ts"]);
    assert_eq!(find_sorted(&project, "**/src/**/*.ts").await, ["pkg/src/d.ts", "src/a.ts"]);
    // Basename and absolute patterns are unchanged.
    assert_eq!(find_sorted(&project, "*.ts").await, ["lib/b.ts", "pkg/src/d.ts", "src/a.ts", "test/c.ts"]);
    let absolute = format!("{}/lib/*.ts", project.display().to_string().replace('\\', "/"));
    assert_eq!(find_sorted(&project, &absolute).await, ["lib/b.ts"]);
}

/// Upstream `3302-find-path-glob.test.ts`.
#[tokio::test]
async fn find_path_patterns_match_like_fd_globs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for rel in ["some/parent/child/file.ext", "some/parent/child/test.spec.ts", "src/foo/bar/example.spec.ts"] {
        write(root, rel, "");
    }
    write(root, "src/direct.spec.ts", "");
    write(root, "src/a&b (1).ts", "");
    write(root, "package.json", "");
    write(root, "src/b.json", "");
    let both = ["src/direct.spec.ts", "src/foo/bar/example.spec.ts"];
    assert_eq!(find_sorted(root, "src/**/*.spec.ts").await, both);
    assert_eq!(find_sorted(root, "src/*.spec.ts").await, ["src/direct.spec.ts"]);
    let child = ["some/parent/child/file.ext", "some/parent/child/test.spec.ts"];
    assert_eq!(find_sorted(root, "some/parent/child/**").await, child, "not the directory itself");
    let nested = ["some/parent/child/test.spec.ts", "src/foo/bar/example.spec.ts"];
    assert_eq!(find_sorted(root, "{src,some}/**/[et]*.spec.ts").await, nested);
    assert_eq!(find_sorted(root, "src/[!x]&b (1).ts").await, ["src/a&b (1).ts"]);
    // Without a "/" left, "./*.json" matches file names at any depth, like "*.json".
    assert_eq!(find_sorted(root, "./*.json").await, ["package.json", "src/b.json"]);
    if cfg!(windows) {
        assert_eq!(find_sorted(root, r"src\**\*.spec.ts").await, both);
        assert_eq!(find_sorted(root, r".\src\*.spec.ts").await, ["src/direct.spec.ts"]);
        assert_eq!(find_sorted(root, r"**\parent\child\*").await, child);
    } else {
        write(root, "src/*.ts", "");
        assert_eq!(find_sorted(root, r"src/\*.ts").await, ["src/*.ts"]);
    }
}

#[tokio::test]
async fn find_treats_glob_characters_in_the_search_path_literally() {
    // `*` and `?` are not allowed in Windows file names.
    let name = if cfg!(windows) { "w[1]{x,y}" } else { "w*?[1]{x,y}" };
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join(name).join("src");
    ancestor_glob_project(&project);
    assert_eq!(find_sorted(&project, "src/*.ts").await, ["src/a.ts"]);
}

#[tokio::test]
async fn find_keeps_smart_case_when_the_search_path_has_upper_case_letters() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Upper");
    write(&project, "src/A.ts", "");
    write(&project, "src/b.ts", "");
    assert_eq!(find_sorted(&project, "src/a.ts").await, ["src/A.ts"]);
    assert!(find_sorted(&project, "src/B.ts").await.is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn find_path_patterns_work_through_a_symlinked_search_path() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("src/app");
    ancestor_glob_project(&project);
    let link = dir.path().join("src/link");
    std::os::unix::fs::symlink(&project, &link).unwrap();
    assert_eq!(find_sorted(&link, "src/**/*.ts").await, ["src/a.ts"]);
}

#[tokio::test]
async fn find_limit_and_missing_path() {
    let dir = fixture();
    let result = run("find", dir.path(), json!({ "pattern": "*.rs", "limit": 2 })).await.unwrap();
    let out = text(&result);
    assert!(out.starts_with(".hidden.rs\nsrc/lib.rs\n\n[2 results limit reached. Use limit=4"), "{out}");
    assert_eq!(result.details.unwrap()["resultLimitReached"], 2);
    let err = run("find", dir.path(), json!({ "pattern": "*", "path": "missing" })).await.unwrap_err();
    assert!(err.to_string().starts_with("Path not found: "));
}

// Upstream #7121: exactly `limit` results must not report that the limit was reached.
#[tokio::test]
async fn find_and_ls_report_their_limit_only_when_more_results_exist() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.txt", "b.txt", "c.txt"] {
        write(dir.path(), name, "");
    }
    for tool in ["find", "ls"] {
        let args = |limit: f64| json!({ "pattern": "*.txt", "limit": limit });
        let exact = run(tool, dir.path(), args(3.0)).await.unwrap();
        assert_eq!((text(&exact).as_str(), exact.details), ("a.txt\nb.txt\nc.txt", None), "{tool}");
        for limit in [0.0, -5.0, 0.5, 1.9] {
            let result = run(tool, dir.path(), args(limit)).await.unwrap();
            let (notice, details) = match tool {
                "find" => (
                    "[1 results limit reached. Use limit=2 for more, or refine pattern]",
                    json!({ "resultLimitReached": 1 }),
                ),
                _ => ("[1 entries limit reached. Use limit=2 for more]", json!({ "entryLimitReached": 1 })),
            };
            assert_eq!(text(&result), format!("a.txt\n\n{notice}"), "{tool} {limit}");
            assert_eq!(result.details, Some(details));
        }
    }
}

#[tokio::test]
async fn ls_sorts_marks_dirs_and_limits() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "b.txt", "");
    write(root, "A.txt", "");
    write(root, ".env", "");
    std::fs::create_dir(root.join("zdir")).unwrap();
    std::fs::create_dir(root.join("Cdir")).unwrap();
    let out = text(&run("ls", root, json!({})).await.unwrap());
    assert_eq!(out, ".env\nA.txt\nb.txt\nCdir/\nzdir/");
    let result = run("ls", root, json!({ "limit": 2 })).await.unwrap();
    assert_eq!(text(&result), ".env\nA.txt\n\n[2 entries limit reached. Use limit=4 for more]");
    assert_eq!(result.details.unwrap()["entryLimitReached"], 2);
    let out = text(&run("ls", root, json!({ "path": "zdir" })).await.unwrap());
    assert_eq!(out, "(empty directory)");
    let err = run("ls", root, json!({ "path": "b.txt" })).await.unwrap_err();
    assert!(err.to_string().starts_with("Not a directory: "));
    assert!(run("ls", root, json!({ "path": "nope" })).await.is_err());
}
