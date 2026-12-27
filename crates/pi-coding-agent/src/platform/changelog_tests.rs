use super::*;

const UPSTREAM: ChangelogRepo = ChangelogRepo {
    github_repo: "earendil-works/pi",
    link_base_path: "packages/coding-agent",
    legacy_repo_urls: &["https://github.com/badlogic/pi-mono", "https://github.com/earendil-works/pi-mono"],
};

const SAMPLE: &str = "# Changelog\n\nIntro text.\n\n## [Unreleased]\n\n- pending\n\n## [0.3.1] - 2026-10-20\n\n### Fixed\n\n- bug\n\n## 0.3.0\n\n- feature\n\n## [0.2.10] - 2026-09-01\r\n\r\n- old\n";

fn versions(entries: &[ChangelogEntry]) -> Vec<String> {
    entries.iter().map(ChangelogEntry::version).collect()
}

#[test]
fn parses_versioned_sections_and_skips_others() {
    let entries = parse_changelog(SAMPLE);
    assert_eq!(versions(&entries), ["0.3.1", "0.3.0", "0.2.10"]);
    assert_eq!(entries[0].content, "## [0.3.1] - 2026-10-20\n\n### Fixed\n\n- bug");
    assert_eq!(entries[1].content, "## 0.3.0\n\n- feature");
    assert_eq!(entries[2].content, "## [0.2.10] - 2026-09-01\r\n\r\n- old");
    assert!(parse_changelog("no headers").is_empty());
}

#[test]
fn embedded_changelog_parses() {
    let entries = embedded_changelog_entries();
    assert!(!entries.is_empty());
    assert!(entries[0].content.starts_with("## "));
}

#[test]
fn new_entries_compare_numerically() {
    let entries = parse_changelog(SAMPLE);
    let newer = |last: &str| get_new_entries(&entries, last).map(|entries| versions(&entries).join(" "));
    assert_eq!(newer("0.2.9").as_deref(), Some("0.3.1 0.3.0 0.2.10"));
    assert_eq!(newer("0.3.0").as_deref(), Some("0.3.1"));
    // Prerelease and build suffixes are ignored.
    for current in ["0.3.1", "v0.3.1", "0.3.1-20261020.7", "0.3.1+build.3"] {
        assert_eq!(newer(current).as_deref(), Some(""), "{current}");
    }
    assert_eq!(newer("0.3.0-beta.1").as_deref(), Some("0.3.1"));
    for unreadable in ["latest", "0.1", ""] {
        assert_eq!(newer(unreadable), None, "{unreadable}");
    }
}

#[test]
fn an_unreadable_last_version_shows_nothing_and_is_replaced() {
    let entries = parse_changelog(SAMPLE);
    let update = startup_changelog(&entries, Some("latest"), false);
    assert_eq!(update, StartupChangelog { markdown: None, record_version: true, report_install: false });
}

#[test]
fn startup_records_fresh_installs_and_shows_updates() {
    let entries = parse_changelog(SAMPLE);
    let fresh = startup_changelog(&entries, None, false);
    assert_eq!(fresh, StartupChangelog { markdown: None, record_version: true, report_install: true });
    assert_eq!(startup_changelog(&entries, Some("0.3.1"), false), StartupChangelog::default());
    assert_eq!(startup_changelog(&entries, Some("0.1.0"), true), StartupChangelog::default());
    let update = startup_changelog(&entries, Some("0.3.0"), false);
    assert!(update.record_version && update.report_install);
    assert_eq!(update.markdown.as_deref(), Some(entries[0].content.as_str()));
}

#[test]
fn condensed_notice_and_full_view() {
    let entries = parse_changelog(SAMPLE);
    let markdown = startup_changelog(&entries, Some("0.2.0"), false).markdown.unwrap();
    assert_eq!(
        condensed_changelog_notice(&markdown, "9.9.9"),
        "Updated to v0.3.1. Use /changelog to view full changelog."
    );
    assert_eq!(condensed_changelog_version("no header", "1.2.3"), "1.2.3");
    let full = changelog_command_markdown(&entries);
    assert!(full.starts_with("## [0.2.10]") && full.ends_with("- bug"), "{full}");
    assert_eq!(changelog_command_markdown(&[]), "No changelog entries found.");
}

#[test]
fn rewrites_package_relative_links_to_tag_pinned_github_links() {
    let markdown = [
        "[Project Trust](README.md#project-trust)",
        "[Extensions](docs/extensions.md#project_trust)",
        "[Examples](examples/extensions/)",
        "[Root README](../../README.md#supply-chain-hardening)",
    ]
    .join("\n");
    let expected = [
        "[Project Trust](https://github.com/earendil-works/pi/blob/v0.79.0/packages/coding-agent/README.md#project-trust)",
        "[Extensions](https://github.com/earendil-works/pi/blob/v0.79.0/packages/coding-agent/docs/extensions.md#project_trust)",
        "[Examples](https://github.com/earendil-works/pi/tree/v0.79.0/packages/coding-agent/examples/extensions/)",
        "[Root README](https://github.com/earendil-works/pi/blob/v0.79.0/README.md#supply-chain-hardening)",
    ]
    .join("\n");
    assert_eq!(normalize_changelog_links_in(&markdown, "0.79.0", &UPSTREAM), expected);
}

#[test]
fn canonicalizes_old_repository_urls_without_changing_external_links() {
    let markdown = [
        "[#5167](https://github.com/earendil-works/pi-mono/pull/5167)",
        "[#4163](https://github.com/badlogic/pi-mono/issues/4163)",
        "[Agent README](https://github.com/badlogic/pi-mono/blob/main/packages/agent/README.md)",
        "[External](https://example.com/docs)",
        "[Local anchor](#settings)",
    ]
    .join("\n");
    let expected = [
        "[#5167](https://github.com/earendil-works/pi/pull/5167)",
        "[#4163](https://github.com/earendil-works/pi/issues/4163)",
        "[Agent README](https://github.com/earendil-works/pi/blob/v0.79.0/packages/agent/README.md)",
        "[External](https://example.com/docs)",
        "[Local anchor](#settings)",
    ]
    .join("\n");
    assert_eq!(normalize_changelog_links_in(&markdown, "0.79.0", &UPSTREAM), expected);
}

#[test]
fn pi_rust_links_resolve_from_the_repository_root() {
    let markdown = "![logo](assets/) [up](../x.md) [commit](https://github.com/yannelli/pi-rust/blob/main/src/lib.rs)";
    assert_eq!(
        normalize_changelog_links(markdown, "v0.2.0"),
        "![logo](https://github.com/yannelli/pi-rust/tree/v0.2.0/assets/) [up](../x.md) \
         [commit](https://github.com/yannelli/pi-rust/blob/v0.2.0/src/lib.rs)"
    );
    assert_eq!(
        normalize_changelog_links("[Docs](docs/caf\u{e9}.md?plain=1)", "0.2.0"),
        "[Docs](https://github.com/yannelli/pi-rust/blob/v0.2.0/docs/caf%C3%A9.md?plain=1)"
    );
}

mod extension_changelog {
    use serde_json::json;

    use super::*;
    use crate::resources::source_info::SourceScope;

    const CHANGELOG: &str = "# Changelog\n\n## [Unreleased]\n\n- Not released yet\n\n## [1.2.0]\n\n- Added feature B\n\n## [1.1.0]\n\n- Added feature A\n\n## [1.0.0]\n\n- Initial release\n";

    struct Package {
        _temp: tempfile::TempDir,
        root: std::path::PathBuf,
        source_info: SourceInfo,
        settings: SettingsManager,
    }

    impl Package {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().join("pkg");
            std::fs::create_dir_all(&root).unwrap();
            std::fs::write(root.join("CHANGELOG.md"), CHANGELOG).unwrap();
            let source_info = SourceInfo {
                path: root.join("a.ts").display().to_string(),
                source: "npm:pi-demo-extension".into(),
                scope: SourceScope::User,
                origin: SourceOrigin::Package,
                base_dir: Some(root.display().to_string()),
                changelog_path: Some(root.join("CHANGELOG.md").display().to_string()),
            };
            Self { _temp: temp, root, source_info, settings: SettingsManager::in_memory(json!({})) }
        }

        fn write_package(&self, version: &str) {
            let package = json!({"name": "pi-demo-extension", "version": version});
            std::fs::write(self.root.join("package.json"), package.to_string()).unwrap();
        }

        fn display_with(&self, has_messages: bool) -> Vec<ExtensionChangelogUpdate> {
            // Two extensions from the same package must only produce one changelog section.
            let second = SourceInfo { path: self.root.join("b.ts").display().to_string(), ..self.source_info.clone() };
            extension_changelog_updates([&self.source_info, &second], has_messages, &self.settings)
        }

        fn display(&self) -> Vec<ExtensionChangelogUpdate> {
            self.display_with(false)
        }

        fn seen_version(&self) -> Option<String> {
            let key = get_source_package_key(&self.source_info.source, self.source_info.scope);
            self.settings.extension_changelog_version(&key)
        }
    }

    #[test]
    fn records_the_version_on_first_launch_without_showing_the_changelog() {
        let package = Package::new();
        package.write_package("1.0.0");
        assert_eq!(package.display(), []);
        assert_eq!(package.seen_version().as_deref(), Some("1.0.0"));
        assert_eq!(
            package.settings.global_settings().extension_changelog_versions,
            Some([(r#"{"source":"npm:pi-demo-extension","scope":"user"}"#.to_string(), "1.0.0".to_string())].into())
        );
    }

    #[test]
    fn shows_entries_newer_than_the_last_seen_version_headed_by_package_name() {
        let package = Package::new();
        package.write_package("1.0.0");
        package.display();
        package.write_package("1.2.0");
        assert_eq!(
            package.display(),
            [ExtensionChangelogUpdate {
                name: "pi-demo-extension".into(),
                version: "1.2.0".into(),
                markdown:
                    "## pi-demo-extension [1.2.0]\n\n- Added feature B\n\n## pi-demo-extension [1.1.0]\n\n- Added feature A"
                        .into(),
            }]
        );
        assert_eq!(package.seen_version().as_deref(), Some("1.2.0"));
        assert_eq!(package.display(), []);
    }

    #[test]
    fn prerelease_versions_show_once_and_unreadable_ones_are_replaced() {
        let package = Package::new();
        package.write_package("1.0.0");
        package.display();
        package.write_package("1.2.0-20261020.7");
        assert_eq!((package.display().len(), package.display().len()), (1, 0));

        package.write_package("1.0.0");
        let key = get_source_package_key(&package.source_info.source, package.source_info.scope);
        package.settings.set_extension_changelog_version(&key, "latest");
        assert_eq!(package.display(), []);
        assert_eq!(package.seen_version().as_deref(), Some("1.0.0"));
    }

    #[test]
    fn skips_resumed_sessions() {
        let package = Package::new();
        package.write_package("1.0.0");
        package.display();
        package.write_package("1.2.0");
        assert_eq!(package.display_with(true), []);
        assert_eq!(package.seen_version().as_deref(), Some("1.0.0"));
    }

    #[test]
    fn ignores_non_package_extensions_and_packages_without_a_changelog() {
        let mut package = Package::new();
        package.write_package("1.0.0");
        package.source_info.origin = SourceOrigin::TopLevel;
        assert_eq!(package.display(), []);

        package.source_info.origin = SourceOrigin::Package;
        package.source_info.changelog_path = None;
        assert_eq!(package.display(), []);
        assert_eq!(package.seen_version(), None);
    }
}
