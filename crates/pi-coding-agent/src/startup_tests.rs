use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::platform::test_http::{TestReply, TestServer, client};
use crate::settings::schema::ReleaseChannel;
#[cfg(unix)]
use crate::update::SELF_UPDATE_PACKAGE_NAME;
use crate::update::{GITHUB_REPO, ReleaseSource};

fn options(server: &TestServer, dir: &Path, cargo_home: &Path) -> SelfUpdateOptions {
    let executable = dir.join("pi");
    std::fs::write(&executable, b"binary").unwrap();
    SelfUpdateOptions {
        source: ReleaseSource { api_url: server.url.clone(), repo: GITHUB_REPO.into(), client: client(), token: None },
        channel: ChannelSelection::default(),
        current_version: "1.0.0".into(),
        force: false,
        executable,
        target: Some("x86_64-unknown-linux-musl".into()),
        cargo_home: Some(cargo_home.to_path_buf()),
        home: dir.to_path_buf(),
        cancel: CancellationToken::new(),
        configured_command: None,
        version_path: None,
    }
}

async fn run(options: &SelfUpdateOptions) -> (i32, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = self_update_command(options, &mut out, &mut err).await;
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

#[tokio::test]
async fn self_update_reports_up_to_date_installs_and_refuses_cargo_installs() {
    let server = TestServer::start(|request| match request.path() {
        "/repos/yannelli/pi-rust/releases/latest" => {
            TestReply::json(&json!({"tag_name": "v1.0.0", "prerelease": false, "assets": []}))
        }
        _ => TestReply::status(404, "{}"),
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let release = options(&server, dir.path(), &dir.path().join("cargo"));
    assert_eq!(run(&release).await, (0, "pi is already up to date (v1.0.0)\n".into(), String::new()));

    let cargo_home = dir.path().join("cargo");
    std::fs::create_dir_all(cargo_home.join("bin")).unwrap();
    let cargo = options(&server, &cargo_home.join("bin"), &cargo_home);
    let (code, out, err) = run(&cargo).await;
    assert_eq!((code, out.as_str()), (1, ""));
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines[0], "error: pi cannot self-update this installation.");
    assert_eq!(
        lines[1],
        format!("pi was installed with cargo. Update it with: {}", crate::update::CARGO_UPDATE_COMMAND)
    );
    assert_eq!(
        lines[2],
        "To make `pi update` run your own update command, set PI_SELF_UPDATE_COMMAND or the selfUpdateCommand setting."
    );
    assert!(lines[3].starts_with("Installed at: "));
    assert_eq!(server.requests().len(), 1, "cargo installs never ask GitHub");
}

#[tokio::test]
async fn self_update_names_a_channel_the_installation_cannot_follow() {
    let server = TestServer::start(|request| match request.path() {
        "/repos/yannelli/pi-rust/releases/latest" => {
            TestReply::json(&json!({"tag_name": "v1.0.0", "prerelease": false, "assets": []}))
        }
        _ => TestReply::status(404, "{}"),
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let channel = ChannelSelection { requested: ReleaseChannel::Dev, followed: ReleaseChannel::Stable };
    let options = SelfUpdateOptions { channel, ..options(&server, dir.path(), &dir.path().join("cargo")) };
    let (code, out, err) = run(&options).await;
    assert_eq!((code, out.as_str()), (0, "pi is already up to date (v1.0.0)\n"));
    assert_eq!(err, "The dev channel works only with a release installation. This installation follows stable.\n");
}

#[tokio::test]
async fn self_update_reports_unreachable_release_servers() {
    let server = TestServer::start(|_| TestReply::status(500, "{}")).await;
    let dir = tempfile::tempdir().unwrap();
    let (code, _, err) = run(&options(&server, dir.path(), &dir.path().join("cargo"))).await;
    assert_eq!(code, 1);
    assert!(err.starts_with("Error: Could not determine latest pi version"), "{err}");
}

/// A release server whose latest release is `tag`, with no assets: a configured command never
/// downloads the release archive.
#[cfg(unix)]
async fn latest_release_server(tag: &'static str) -> TestServer {
    TestServer::start(move |request| match request.path() {
        "/repos/yannelli/pi-rust/releases/latest" => {
            TestReply::json(&json!({"tag_name": tag, "prerelease": false, "body": "Read me", "assets": []}))
        }
        _ => TestReply::status(404, "{}"),
    })
    .await
}

#[cfg(unix)]
fn write_script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// An update command that records its arguments and exits with `exit_code`, and a `bin`
/// directory whose `pi` prints `pi_version`.
#[cfg(unix)]
fn prepare_self_update_command(dir: &Path, pi_version: &str, exit_code: i32) -> (String, PathBuf, PathBuf) {
    let bin = dir.join("self-update-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let record = dir.join("self-update-record.txt");
    let script = dir.join("self-update.sh");
    write_script(&script, &format!("printf '%s\\n' \"$@\" > '{}'\nexit {exit_code}\n", record.display()));
    write_script(&bin.join("pi"), &format!("echo {pi_version}\n"));
    (script.display().to_string(), record, bin)
}

#[cfg(unix)]
fn recorded(record: &Path) -> Vec<String> {
    std::fs::read_to_string(record).unwrap().lines().map(String::from).collect()
}

#[cfg(unix)]
#[tokio::test]
async fn runs_the_configured_command_instead_of_the_release_update_and_refused_installs() {
    let server = latest_release_server("v1.1.0").await;
    let dir = tempfile::tempdir().unwrap();
    let (script, record, bin) = prepare_self_update_command(dir.path(), "1.1.0", 0);
    let cargo_home = dir.path().join("cargo");
    std::fs::create_dir_all(cargo_home.join("bin")).unwrap();
    let mut options = options(&server, &cargo_home.join("bin"), &cargo_home);
    options.configured_command =
        Some([script.as_str(), "upgrade", "{installSpec}", "{version}"].map(String::from).to_vec());
    options.version_path = Some(bin.into_os_string());

    let (code, out, err) = run(&options).await;
    assert_eq!(recorded(&record), ["upgrade", "pi-coding-agent@1.1.0", "1.1.0"]);
    // Like mise, the command leaves this installation untouched; the pi on PATH reports the new version.
    assert_eq!(
        (code, out, err),
        (
            0,
            format!(
                "Updating pi with {script} upgrade pi-coding-agent@1.1.0 1.1.0...\nUpdated pi from 1.0.0 to 1.1.0\n"
            ),
            String::new()
        )
    );
    assert_eq!(server.requests().len(), 1, "the release archive is never downloaded");
}

#[cfg(unix)]
#[tokio::test]
async fn runs_the_configured_command_only_when_a_newer_release_exists() {
    let dir = tempfile::tempdir().unwrap();
    let (script, record, bin) = prepare_self_update_command(dir.path(), "1.1.0", 0);
    let current = latest_release_server("v1.0.0").await;
    let mut options = options(&current, dir.path(), &dir.path().join("cargo"));
    options.configured_command = Some(vec![script, "{packageName}".into()]);
    options.version_path = Some(bin.into_os_string());
    assert_eq!(run(&options).await, (0, "pi is already up to date (v1.0.0)\n".into(), String::new()));
    assert!(!record.exists());

    let newer = latest_release_server("v1.1.0").await;
    options.source.api_url = newer.url.clone();
    let (code, out, _) = run(&options).await;
    assert_eq!((code, out.ends_with("Updated pi from 1.0.0 to 1.1.0\n")), (0, true), "{out}");
    assert_eq!(recorded(&record), [SELF_UPDATE_PACKAGE_NAME]);
}

#[cfg(unix)]
#[tokio::test]
async fn counts_an_in_place_update_when_the_installed_executable_reports_the_new_version() {
    let server = latest_release_server("v1.1.0").await;
    let dir = tempfile::tempdir().unwrap();
    let (script, _, bin) = prepare_self_update_command(dir.path(), "1.0.0", 0);
    let mut options = options(&server, dir.path(), &dir.path().join("cargo"));
    write_script(&options.executable, "echo 1.1.0\n");
    options.configured_command = Some(vec![script]);
    options.version_path = Some(bin.into_os_string());
    let (code, out, _) = run(&options).await;
    assert_eq!((code, out.ends_with("Updated pi from 1.0.0 to 1.1.0\n")), (0, true), "{out}");
}

#[cfg(unix)]
#[tokio::test]
async fn warns_when_the_pi_on_path_does_not_report_the_new_version() {
    let server = latest_release_server("v1.1.0").await;
    let dir = tempfile::tempdir().unwrap();
    let (script, _, bin) = prepare_self_update_command(dir.path(), "1.0.0", 0);
    let mut options = options(&server, dir.path(), &dir.path().join("cargo"));
    options.configured_command = Some(vec![script.clone(), "upgrade".into()]);
    options.version_path = Some(bin.into_os_string());
    let (code, out, err) = run(&options).await;
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(out.ends_with(&format!("Ran {script} upgrade, but `pi --version` reports 1.0.0, not 1.1.0.\n")), "{out}");
    assert!(!out.contains("Updated pi from"), "{out}");

    let empty = dir.path().join("empty-bin");
    std::fs::create_dir_all(&empty).unwrap();
    options.version_path = Some(empty.into_os_string());
    let (_, out, _) = run(&options).await;
    assert!(
        out.ends_with(&format!("Ran {script} upgrade, but `pi --version` reports no version, not 1.1.0.\n")),
        "{out}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn fails_when_the_configured_self_update_command_fails() {
    let server = latest_release_server("v1.1.0").await;
    let dir = tempfile::tempdir().unwrap();
    let (script, _, bin) = prepare_self_update_command(dir.path(), "1.0.0", 23);
    let mut options = options(&server, dir.path(), &dir.path().join("cargo"));
    options.configured_command = Some(vec![script.clone(), "upgrade".into()]);
    options.version_path = Some(bin.into_os_string());
    let (code, out, err) = run(&options).await;
    assert_eq!((code, err), (1, format!("Error: {script} upgrade exited with code 23\n")));
    assert!(!out.contains("Ran "), "{out}");
}

#[test]
fn the_startup_changelog_is_computed_once() {
    let settings = SettingsManager::in_memory(json!({}));
    let first = startup_changelog_once(&settings, false);
    assert!(first.record_version && first.report_install);
    assert_eq!(settings.last_changelog_version().as_deref(), Some(VERSION));
    let other = SettingsManager::in_memory(json!({"lastChangelogVersion": "0.0.1"}));
    assert_eq!(startup_changelog_once(&other, true), first);
    assert_eq!(other.last_changelog_version().as_deref(), Some("0.0.1"));
}

#[test]
fn reload_saves_implicit_trust_once_for_the_startup_cwd() {
    let root = tempfile::tempdir().unwrap();
    let (home, cwd, agent) = (root.path().join("home"), root.path().join("work"), root.path().join("agent"));
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    assert_eq!(auto_trust_on_reload_cwd(&cwd, Some(true), &home), None);
    let mut auto = auto_trust_on_reload_cwd(&cwd, None, &home);
    assert_eq!(auto.as_deref(), Some(cwd.as_path()));

    // Nothing needs trust yet, or the project is not trusted: nothing is saved.
    assert_eq!(save_implicit_project_trust_after_reload(&mut auto, &cwd, true, &agent, &home), Ok(false));
    std::fs::create_dir_all(cwd.join(".pi")).unwrap();
    std::fs::write(cwd.join(".pi/settings.json"), "{}").unwrap();
    assert_eq!(auto_trust_on_reload_cwd(&cwd, None, &home), None);
    assert_eq!(save_implicit_project_trust_after_reload(&mut auto, &cwd, false, &agent, &home), Ok(false));
    let other = root.path().join("other");
    assert_eq!(save_implicit_project_trust_after_reload(&mut auto, &other, true, &agent, &home), Ok(false));

    assert_eq!(save_implicit_project_trust_after_reload(&mut auto, &cwd, true, &agent, &home), Ok(true));
    assert_eq!(ProjectTrustStore::new(&agent).get(&cwd).unwrap(), Some(true));
    assert_eq!(auto, None);
    assert_eq!(save_implicit_project_trust_after_reload(&mut auto, &cwd, true, &agent, &home), Ok(false));
    assert!(reload_status(true).ends_with("; saved project trust"));
    assert!(!reload_status(false).contains("trust"));

    // A saved decision is kept as is.
    let mut auto = Some(cwd.clone());
    ProjectTrustStore::new(&agent).set(&cwd, Some(false)).unwrap();
    assert_eq!(save_implicit_project_trust_after_reload(&mut auto, &cwd, true, &agent, &home), Ok(false));
    assert_eq!(auto, None);
}
