//! Release tooling: `cargo xtask plan | prepare | stamp | notes`. Conventional commits since the
//! last release of the channel decide whether to release. The major and minor version follow
//! `syncedVersion` in `docs/parity/upstream.json`; see `usage()` for arguments.

mod models;
mod parity;
mod utf8;
mod vendor_assets;
mod vendor_extract;
mod vendor_js;
mod vendor_tui_capture;
mod version;

use std::path::{Path, PathBuf};
use std::process::Command;

use version::{Change, Commit, Section, Version, classify};

const CHANGELOG_HEADER: &str = "# Changelog\n\nAll notable changes to pi-rust are documented here. The major and minor version match the upstream pi release that pi-rust has parity with. The patch version counts pi-rust releases.\n";
const REPOSITORY: &str = "https://github.com/yannelli/pi-rust";

fn usage() -> String {
    "usage: cargo xtask <command>
  plan [--channel stable|dev] [--since <tag>] [--bump auto|patch] [--github-output]
                                                           next version; patch releases without new commits
  prepare <version>                                        set the version, refresh Cargo.lock, update CHANGELOG.md
  stamp <version>                                          set the version and refresh Cargo.lock
  notes <version> [--since <tag>]                          print the release notes; a dev build lists its commits
  models <upstream-data-dir> [--out <path>]                regenerate crates/pi-ai/models.json from upstream
  vendor-js <upstream-root> [--out <path>]                 bundle the upstream JavaScript the extension host embeds
  parity --upstream <path> [--out <file>] [--strict]       write a Markdown gap report against an upstream pi checkout
  utf8-asm [--target <triple>]... [-- <rustc flags>]       fail unless the UTF-8 kernel compiles to vector loops
  utf8-bench [-- <rustc flags>]                            time the UTF-8 validator in an optimized build
  utf8-check [-- <rustc flags>]                            check the UTF-8 validator against std on 30M inputs"
        .into()
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask lives in the workspace").to_path_buf()
}

fn git(args: &[&str]) -> Result<String, String> {
    let output =
        Command::new("git").args(args).current_dir(root()).output().map_err(|error| format!("git: {error}"))?;
    if !output.status.success() {
        return Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn workspace_version() -> Result<Version, String> {
    let manifest = std::fs::read_to_string(root().join("Cargo.toml")).map_err(|error| error.to_string())?;
    let mut in_package = false;
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_package = trimmed == "[workspace.package]";
        } else if in_package && let Some(value) = trimmed.strip_prefix("version") {
            let value = value.trim_start().trim_start_matches('=').trim().trim_matches('"');
            return value.parse();
        }
    }
    Err("no version in [workspace.package]".into())
}

/// The upstream pi release this port has parity with: `syncedVersion` of `docs/parity/upstream.json`.
fn upstream_version() -> Result<Version, String> {
    parity::Synced::load(&root())?.version.parse()
}

fn set_workspace_version(version: &Version) -> Result<(), String> {
    let path = root().join("Cargo.toml");
    let manifest = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
    let mut in_package = false;
    let mut replaced = false;
    let lines: Vec<String> = manifest
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            if trimmed.starts_with('[') {
                in_package = trimmed == "[workspace.package]";
            } else if in_package && !replaced && trimmed.starts_with("version") && trimmed.contains('=') {
                replaced = true;
                return format!("version = \"{version}\"");
            }
            line.to_string()
        })
        .collect();
    if !replaced {
        return Err("no version in [workspace.package]".into());
    }
    std::fs::write(&path, lines.join("\n") + "\n").map_err(|error| error.to_string())
}

/// The nearest stable tag reachable from HEAD.
fn last_stable_tag() -> Option<String> {
    let describe = git(&["describe", "--tags", "--abbrev=0", "--match", "v[0-9]*", "--exclude", "*-*"]);
    describe.ok().map(|tag| tag.trim().to_string())
}

fn tag_exists(tag: &str) -> bool {
    git(&["rev-parse", "--verify", "--quiet", &format!("refs/tags/{tag}")]).is_ok()
}

fn commits_since(tag: Option<&str>) -> Result<Vec<Commit>, String> {
    let range = tag.map(|tag| format!("{tag}..HEAD")).unwrap_or_else(|| "HEAD".into());
    let log = git(&["log", "--no-merges", "--format=%H%x1f%s%x1f%b%x1e", &range])?;
    Ok(log
        .split('\x1e')
        .filter_map(|record| {
            let mut fields = record.trim_start_matches('\n').splitn(3, '\x1f');
            let hash = fields.next()?.trim().to_string();
            let subject = fields.next()?.trim().to_string();
            let body = fields.next().unwrap_or_default().trim().to_string();
            (!hash.is_empty()).then_some(Commit { hash, subject, body })
        })
        .collect())
}

struct Plan {
    version: Option<Version>,
    changes: Vec<Change>,
}

fn changes_since(tag: Option<&str>) -> Result<Vec<Change>, String> {
    Ok(commits_since(tag)?.iter().filter_map(classify).collect())
}

fn plan_stable(force: bool) -> Result<Plan, String> {
    let current = workspace_version()?;
    let changes = changes_since(last_stable_tag().as_deref())?;
    let tagged = tag_exists(&format!("v{current}"));
    let version = current.plan_release(&upstream_version()?, tagged, force || !changes.is_empty())?;
    Ok(Plan { version, changes })
}

/// A dev build of HEAD when a releasable commit landed since `since`, the previous dev build.
fn plan_dev(since: Option<&str>, force: bool) -> Result<Plan, String> {
    let stable = last_stable_tag().ok_or("no stable release tag is reachable from HEAD")?;
    let changes = changes_since(Some(since.unwrap_or(&stable)))?;
    let count = git(&["rev-list", "--count", &format!("{stable}..HEAD")])?;
    let commits: u64 = count.trim().parse().map_err(|error| format!("git rev-list --count: {error}"))?;
    let due = commits > 0 && (force || !changes.is_empty());
    let version = if due { Some(stable.parse::<Version>()?.dev_build(commits)) } else { None };
    Ok(Plan { version, changes })
}

/// Set the workspace version in `Cargo.toml` and `Cargo.lock`.
fn stamp(version: &Version) -> Result<(), String> {
    if *version != workspace_version()? {
        set_workspace_version(version)?;
    }
    let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["update", "--workspace", "--offline"])
        .current_dir(root())
        .status()
        .map_err(|error| error.to_string())?;
    if status.success() { Ok(()) } else { Err("cargo update --workspace failed".into()) }
}

fn render_section(version: &Version, date: &str, changes: &[Change]) -> String {
    format!("## [{version}] - {date}\n{}", render_changes(changes))
}

fn render_changes(changes: &[Change]) -> String {
    let mut text = String::new();
    for section in [Section::Breaking, Section::Added, Section::Changed, Section::Fixed] {
        let entries: Vec<String> = changes
            .iter()
            .filter(|change| change.section == section)
            .map(|change| {
                let scope = change.scope.as_deref().map(|scope| format!("**{scope}:** ")).unwrap_or_default();
                let short = &change.hash[..change.hash.len().min(7)];
                let logins: Vec<String> = change.thanks.iter().map(|login| format!("@{login}")).collect();
                let thanks = if logins.is_empty() { String::new() } else { format!(", thanks {}", logins.join(", ")) };
                format!("- {scope}{} ([{short}]({REPOSITORY}/commit/{})){thanks}", change.description, change.hash)
            })
            .collect();
        if !entries.is_empty() {
            text.push_str(&format!("\n### {}\n\n{}\n", section.title(), entries.join("\n")));
        }
    }
    if changes.is_empty() {
        text.push_str("\nMaintenance release.\n");
    }
    text
}

/// The notes of a dev build: its commit and the changes since the previous dev build.
fn dev_notes(commit: &str, changes: &[Change]) -> String {
    let changes = render_changes(changes);
    format!("Dev build of [`{}`]({REPOSITORY}/commit/{commit}).\n\n{}", &commit[..commit.len().min(9)], changes.trim())
}

/// Put `section` above the earlier releases, under the current `CHANGELOG_HEADER`.
fn insert_section(changelog: &str, section: &str) -> String {
    let section = section.trim_end();
    match changelog.find("\n## ") {
        Some(index) => format!("{CHANGELOG_HEADER}\n{section}\n\n{}", &changelog[index + 1..]),
        None => format!("{CHANGELOG_HEADER}\n{section}\n"),
    }
}

/// The body of `version`'s changelog section, without its heading.
fn section_notes(changelog: &str, version: &Version) -> Option<String> {
    let heading = format!("## [{version}]");
    let start = changelog.find(&heading)?;
    let body_start = start + changelog[start..].find('\n')? + 1;
    let end = changelog[body_start..].find("\n## ").map(|offset| body_start + offset).unwrap_or(changelog.len());
    Some(changelog[body_start..end].trim().to_string())
}

fn write_github_output(pairs: &[(&str, String)]) -> Result<(), String> {
    use std::io::Write;
    let path = std::env::var("GITHUB_OUTPUT").map_err(|_| "GITHUB_OUTPUT is not set".to_string())?;
    let text: String = pairs.iter().map(|(key, value)| format!("{key}={value}\n")).collect();
    std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(|error| error.to_string())
}

fn run(args: &[String]) -> Result<(), String> {
    let flag_value =
        |name: &str| args.iter().position(|arg| arg == name).and_then(|index| args.get(index + 1)).cloned();
    match args.first().map(String::as_str) {
        Some("plan") => {
            let force = match flag_value("--bump").as_deref() {
                None | Some("auto") => false,
                Some("patch") => true,
                Some(other) => {
                    return Err(format!(
                        "unknown bump {other}; use auto or patch. The major and minor version follow syncedVersion in docs/parity/upstream.json"
                    ));
                }
            };
            let plan = match flag_value("--channel").as_deref() {
                None | Some("stable") => plan_stable(force)?,
                Some("dev") => plan_dev(flag_value("--since").as_deref(), force)?,
                Some(other) => return Err(format!("unknown channel {other}; use stable or dev")),
            };
            let pairs = [
                ("release", plan.version.is_some().to_string()),
                ("tag", plan.version.as_ref().map(Version::tag).unwrap_or_default()),
                ("version", plan.version.map(|version| version.to_string()).unwrap_or_default()),
                ("changes", plan.changes.len().to_string()),
            ];
            for (key, value) in &pairs {
                println!("{key}={value}");
            }
            if args.iter().any(|arg| arg == "--github-output") {
                write_github_output(&pairs)?;
            }
            Ok(())
        }
        Some("prepare") => {
            let version: Version = args.get(1).ok_or("prepare needs a version")?.parse()?;
            version.check_release(&upstream_version()?)?;
            let changes = changes_since(last_stable_tag().as_deref())?;
            stamp(&version)?;
            let path = root().join("CHANGELOG.md");
            let changelog = std::fs::read_to_string(&path).unwrap_or_default();
            if section_notes(&changelog, &version).is_none() {
                let date = git(&["log", "-1", "--format=%cs", "HEAD"])?.trim().to_string();
                let updated = insert_section(&changelog, &render_section(&version, &date, &changes));
                std::fs::write(&path, updated).map_err(|error| error.to_string())?;
            }
            println!("Prepared v{version}");
            Ok(())
        }
        Some("stamp") => stamp(&args.get(1).ok_or("stamp needs a version")?.parse()?),
        Some("notes") => {
            let version: Version = args.get(1).ok_or("notes needs a version")?.parse()?;
            if version.dev.is_some() {
                let since = flag_value("--since").or_else(last_stable_tag);
                println!("{}", dev_notes(git(&["rev-parse", "HEAD"])?.trim(), &changes_since(since.as_deref())?));
                return Ok(());
            }
            let changelog = std::fs::read_to_string(root().join("CHANGELOG.md")).unwrap_or_default();
            let notes =
                section_notes(&changelog, &version).ok_or(format!("CHANGELOG.md has no section for {version}"))?;
            println!("{notes}");
            Ok(())
        }
        Some("models") => models::run(&args[1..], &root()),
        Some("vendor-js") => vendor_js::run(&args[1..], &root()),
        Some("parity") => parity::run(&args[1..], &root()),
        Some("utf8-asm") => utf8::asm(&args[1..], &root()),
        Some("utf8-bench") => utf8::bench(&args[1..], &root()),
        Some("utf8-check") => utf8::check(&args[1..], &root()),
        _ => Err(usage()),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(error) = run(&args) {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(section: Section, scope: Option<&str>, description: &str, hash: &str) -> Change {
        Change {
            section,
            scope: scope.map(String::from),
            description: description.into(),
            hash: hash.into(),
            thanks: Vec::new(),
        }
    }

    #[test]
    fn changelog_sections_insert_and_extract() {
        let changes = vec![
            change(Section::Added, Some("tui"), "picker", "abcdef1234"),
            change(Section::Fixed, None, "crash", "1234567890"),
        ];
        let first: Version = "0.1.0".parse().unwrap();
        let second: Version = "0.1.1".parse().unwrap();
        let changelog = insert_section("", &render_section(&first, "2026-10-12", &changes[..1]));
        let changelog = insert_section(&changelog, &render_section(&second, "2026-10-13", &changes));
        assert!(changelog.starts_with(CHANGELOG_HEADER));
        assert!(changelog.find("## [0.1.1]").unwrap() < changelog.find("## [0.1.0]").unwrap());
        let notes = section_notes(&changelog, &second).unwrap();
        assert!(notes.contains("### Added\n\n- **tui:** picker ([abcdef1]"));
        assert!(notes.contains("### Fixed\n\n- crash"));
        assert!(!notes.contains("0.1.0"));
        assert!(section_notes(&changelog, &first).unwrap().contains("picker"));
    }

    #[test]
    fn changelog_entries_credit_the_thanked_logins() {
        let entry = |thanks: &[&str]| {
            let thanks = thanks.iter().map(|login| login.to_string()).collect();
            render_changes(&[Change { thanks, ..change(Section::Fixed, None, "crash", "1234567890") }])
        };
        assert!(entry(&["rgaricano", "octocat"]).ends_with("/commit/1234567890)), thanks @rgaricano, @octocat\n"));
        assert!(entry(&[]).ends_with("/commit/1234567890))\n"));
    }

    #[test]
    fn dev_notes_name_the_commit_and_the_changes() {
        let notes = dev_notes("0123456789abcdef", &[change(Section::Fixed, None, "crash", "1234567890")]);
        assert!(
            notes.starts_with(&format!(
                "Dev build of [`012345678`]({REPOSITORY}/commit/0123456789abcdef).\n\n### Fixed"
            ))
        );
        assert!(notes.contains("- crash ([1234567]"));
    }

    #[test]
    fn insert_section_replaces_an_old_header() {
        let old = "# Changelog\n\nBefore 1.0, breaking changes bump the minor version.\n\n## [0.13.47] - 2026-12-29\n\nMaintenance release.\n";
        let next: Version = "1.4.0".parse().unwrap();
        let changelog = insert_section(old, &render_section(&next, "2026-12-30", &[]));
        assert_eq!(
            changelog,
            format!(
                "{CHANGELOG_HEADER}\n## [1.4.0] - 2026-12-30\n\nMaintenance release.\n\n## [0.13.47] - 2026-12-29\n\nMaintenance release.\n"
            )
        );
    }
}
