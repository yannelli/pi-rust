//! Git packages with Rust programs. Git is real; cargo is a mock that writes the binaries.

use serde_json::{Value, json};

use super::git::{Remote, commit, git, remote_with};
use super::*;
use crate::packages::manifest::{native_program, read_package_json};

const SOURCE: &str = "git:github.com/test/extension";
const CARGO_TOML: &str = "[package]\nname = \"pi-ext-hello\"\n[dependencies]\npi-ext-sdk = \"1\"\n";

fn value_after(argv: &[String], flag: &str) -> PathBuf {
    let index = argv.iter().position(|arg| arg == flag).unwrap();
    PathBuf::from(&argv[index + 1])
}

/// `cargo metadata` lists one crate with the binary `hello`. `cargo install` writes the
/// contents of `src/main.rs` as the binary.
fn cargo(call: &Call) -> anyhow::Result<String> {
    let argv = call.argv();
    let source = call.spec.cwd.clone().unwrap();
    match (argv[0].as_str(), argv[1].as_str()) {
        ("cargo", "metadata") => Ok(json!({
            "workspace_root": source,
            "packages": [{
                "name": "pi-ext-hello", "version": "1.2.0", "description": "Says hello",
                "manifest_path": source.join("Cargo.toml"),
                "targets": [{ "name": "hello", "kind": ["bin"] }],
                "dependencies": [{ "name": "pi-ext-sdk", "kind": null }],
            }],
        })
        .to_string()),
        ("cargo", "install") => {
            let binary = native_program(&value_after(&argv, "--root").join("bin"), "hello");
            write(&binary, &std::fs::read_to_string(source.join("src/main.rs"))?);
            Ok(String::new())
        }
        _ => anyhow::bail!("unexpected {argv:?}"),
    }
}

fn cargo_calls(runner: &MockRunner) -> Vec<Call> {
    runner.calls().into_iter().filter(|call| call.spec.program == "cargo").collect()
}

fn read_program(checkout: &Path, command: &str) -> String {
    std::fs::read_to_string(native_program(checkout, command)).unwrap()
}

#[tokio::test]
async fn a_cargo_repository_is_built_installed_and_updated() {
    let Some(Remote { fixture, repo, runner }) = remote_with(cargo) else { return };
    write(&repo.join("Cargo.toml"), CARGO_TOML);
    commit(&repo, "src/main.rs", "one", "Initial commit");
    let manager = fixture.manager(runner.clone());
    manager.install_and_persist(SOURCE, false).await.unwrap();

    let checkout = fixture.agent_dir.join("git/github.com/test/extension");
    assert_eq!(read_program(&checkout, "bin/hello"), "one");
    assert_eq!(
        read_package_json(&checkout.join("package.json")).unwrap(),
        json!({
            "name": "pi-ext-hello", "version": "1.2.0", "description": "Says hello",
            "pi": { "native": [{ "command": "bin/hello" }] },
        })
    );
    let resolved = manager.resolve_package_resources(None).await.unwrap();
    assert_eq!(resolved.extensions[0].path, PathBuf::from("native:pi-ext-hello/hello"));

    let calls = cargo_calls(&runner);
    assert_eq!(calls.len(), 2);
    let build_dir = calls[1].spec.cwd.clone().unwrap();
    // Not under the project, which may be a Cargo workspace, nor a shared directory such as /tmp.
    let builds = fixture.agent_dir.join("tmp/cargo");
    assert!(build_dir.starts_with(&builds) && !build_dir.starts_with(&fixture.cwd), "{}", build_dir.display());
    assert!(!build_dir.exists(), "{}", build_dir.display());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&builds).unwrap().permissions().mode() & 0o777, 0o700);
    }
    assert!(calls[1].argv().contains(&"--locked".to_string()));

    manager.update(None).await.unwrap();
    assert_eq!(cargo_calls(&runner).len(), 2, "an unchanged commit is not built again");
    std::fs::remove_file(native_program(&checkout, "bin/hello")).unwrap();
    manager.update(None).await.unwrap();
    assert_eq!(read_program(&checkout, "bin/hello"), "one");

    commit(&repo, "src/main.rs", "two", "Second commit");
    manager.update(None).await.unwrap();
    assert_eq!(read_program(&checkout, "bin/hello"), "two");
}

#[tokio::test]
async fn a_pinned_ref_builds_that_commit() {
    let Some(Remote { fixture, repo, runner }) = remote_with(cargo) else { return };
    write(&repo.join("Cargo.toml"), CARGO_TOML);
    commit(&repo, "src/main.rs", "one", "Initial commit");
    git(&["tag", "v1"], &repo);
    commit(&repo, "src/main.rs", "two", "Second commit");
    fixture.manager(runner).install(&format!("{SOURCE}@v1"), false).await.unwrap();
    let checkout = fixture.agent_dir.join("git/github.com/test/extension");
    assert_eq!(read_program(&checkout, "bin/hello"), "one");
}

#[tokio::test]
async fn a_declared_program_is_built_only_when_the_repository_lacks_it() {
    let Some(Remote { fixture, repo, runner }) = remote_with(cargo) else { return };
    let manifest = |command: &str| {
        json!({ "name": "hello", "pi": { "native": [{ "command": command, "args": ["hi"] }] } }).to_string()
    };
    write(&repo.join("Cargo.toml"), CARGO_TOML);
    write(&repo.join("src/main.rs"), "built");
    commit(&repo, "package.json", &manifest("target/release/hello"), "Initial commit");
    let manager = fixture.manager(runner.clone());
    manager.install_and_persist(SOURCE, false).await.unwrap();
    let checkout = fixture.agent_dir.join("git/github.com/test/extension");
    assert_eq!(read_program(&checkout, "target/release/hello"), "built");
    assert_eq!(std::fs::read_to_string(checkout.join("package.json")).unwrap(), manifest("target/release/hello"));

    let builds = cargo_calls(&runner).len();
    write(&native_program(&repo, "dist/hello"), "committed");
    commit(&repo, "package.json", &manifest("dist/hello"), "Commit the program");
    manager.update(None).await.unwrap();
    assert_eq!(read_program(&checkout, "dist/hello"), "committed");
    assert_eq!(cargo_calls(&runner).len(), builds);
}

#[tokio::test]
async fn a_missing_cargo_or_binary_target_fails_the_install() {
    let no_cargo = |_: &Call| -> anyhow::Result<String> {
        Err(anyhow::Error::new(std::io::Error::from(std::io::ErrorKind::NotFound)).context("spawn cargo"))
    };
    let Some(Remote { fixture, repo, runner }) = remote_with(no_cargo) else { return };
    commit(&repo, "Cargo.toml", CARGO_TOML, "Initial commit");
    let error = fixture.manager(runner).install_and_persist(SOURCE, false).await.unwrap_err().to_string();
    assert!(error.contains("cargo was not found") && error.contains("https://rustup.rs"), "{error}");
    assert!(!fixture.agent_dir.join("git/github.com").exists());
    assert_eq!(fixture.global_packages(), json!([]));

    let Some(Remote { fixture, repo, runner }) = remote_with(cargo) else { return };
    write(&repo.join("Cargo.toml"), CARGO_TOML);
    let manifest = r#"{"name":"hello","pi":{"native":[{"command":"bin/other"}]}}"#;
    commit(&repo, "package.json", manifest, "Initial commit");
    let error = fixture.manager(runner).install(SOURCE, false).await.unwrap_err().to_string();
    assert_eq!(error, "Cargo.toml has no binary target named other");
}

#[tokio::test]
async fn a_cargo_repository_without_the_sdk_is_not_built() {
    let Some(Remote { fixture, repo, runner }) = remote_with(cargo) else { return };
    write(&repo.join("skills/demo/SKILL.md"), &skill("demo"));
    commit(&repo, "Cargo.toml", "[package]\nname = \"tool\"\n", "Initial commit");
    fixture.manager(runner.clone()).install(SOURCE, false).await.unwrap();
    assert!(cargo_calls(&runner).is_empty());
    let manifest: Option<Value> =
        read_package_json(&fixture.agent_dir.join("git/github.com/test/extension/package.json"));
    assert!(manifest.is_none());
}
