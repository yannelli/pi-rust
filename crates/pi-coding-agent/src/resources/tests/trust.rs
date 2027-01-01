//! Port of upstream `test/trust-manager.test.ts`, plus the `resolveProjectTrusted` decision order.

use std::path::Path;

use super::write;
use crate::resources::paths::canonicalize;
use crate::resources::trust::{
    DefaultProjectTrust, ExtensionTrustDecision, ProjectTrustRequest, ProjectTrustResolution, ProjectTrustStore,
    apply_project_trust_choice, format_saved_decision, has_trust_requiring_project_resources, project_trust_options,
    resolve_project_trust, saved_option_index,
};

#[test]
fn stores_decisions_and_inherits_from_parents() {
    let temp = tempfile::tempdir().unwrap();
    let store = ProjectTrustStore::new(&temp.path().join("agent"));
    let parent = temp.path().join("trusted-parent");
    let child = parent.join("project");
    std::fs::create_dir_all(&child).unwrap();

    assert_eq!(store.get(&child).unwrap(), None);
    store.set(&parent, Some(true)).unwrap();
    assert_eq!(store.get(&child).unwrap(), Some(true));
    store.set(&child, Some(false)).unwrap();
    assert_eq!(store.get(&child).unwrap(), Some(false));
    store.set(&child, None).unwrap();
    assert_eq!(store.get(&child).unwrap(), Some(true));
    let entry = store.get_entry(&child).unwrap().unwrap();
    assert_eq!(entry.path, canonicalize(&parent));

    let text = std::fs::read_to_string(store.path()).unwrap();
    let key = serde_json::to_string(&canonicalize(&parent).display().to_string()).unwrap();
    let expected = format!("{{\n  {key}: true\n}}\n");
    assert_eq!(text, expected);
    assert!(!store.path().with_file_name("trust.json.lock").exists());
}

#[test]
fn rejects_invalid_trust_files() {
    let temp = tempfile::tempdir().unwrap();
    let store = ProjectTrustStore::new(temp.path());
    write(store.path(), "[]");
    assert!(store.get(temp.path()).unwrap_err().to_string().contains("expected an object"));
    write(store.path(), "{\"/x\": 1}");
    assert!(store.get(temp.path()).unwrap_err().to_string().contains("must be true, false, or null"));
    write(store.path(), "{\"/x\": null}");
    assert_eq!(store.get(Path::new("/x")).unwrap(), None);
}

#[cfg(unix)]
#[test]
fn stale_locks_are_replaced_and_held_locks_fail() {
    let temp = tempfile::tempdir().unwrap();
    let store = ProjectTrustStore::new(temp.path());
    let lock = temp.path().join("trust.json.lock");
    std::fs::create_dir_all(&lock).unwrap();
    assert!(store.get(temp.path()).unwrap_err().to_string().contains("held by another process"));
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    std::fs::File::open(&lock).unwrap().set_modified(old).unwrap();
    assert_eq!(store.get(temp.path()).unwrap(), None);
    assert!(!lock.exists());
}

#[test]
fn detects_trust_requiring_project_resources() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let cwd = home.join("project");
    std::fs::create_dir_all(home.join(".pi/agent")).unwrap();
    std::fs::create_dir_all(home.join(".agents/skills")).unwrap();
    std::fs::create_dir_all(&cwd).unwrap();
    assert!(!has_trust_requiring_project_resources(home, home));
    assert!(!has_trust_requiring_project_resources(&cwd, home));

    write(&home.join(".pi/settings.json"), "{}");
    assert!(has_trust_requiring_project_resources(home, home));
    std::fs::remove_file(home.join(".pi/settings.json")).unwrap();

    std::fs::create_dir_all(cwd.join(".pi")).unwrap();
    assert!(!has_trust_requiring_project_resources(&cwd, home), "a bare .pi needs no trust");
    for entry in ["mcp.json", "SYSTEM.md", "APPEND_SYSTEM.md"] {
        write(&cwd.join(".pi").join(entry), "x");
        assert!(has_trust_requiring_project_resources(&cwd, home), "{entry}");
        std::fs::remove_file(cwd.join(".pi").join(entry)).unwrap();
    }
    std::fs::create_dir_all(cwd.join(".pi/prompts")).unwrap();
    assert!(has_trust_requiring_project_resources(&cwd, home));
    std::fs::remove_dir_all(cwd.join(".pi")).unwrap();

    std::fs::create_dir_all(cwd.join(".agents/skills")).unwrap();
    assert!(has_trust_requiring_project_resources(&cwd, home));
    assert!(has_trust_requiring_project_resources(&cwd.join("nested"), home));
}

#[test]
fn options_match_the_upstream_prompt() {
    let temp = tempfile::tempdir().unwrap();
    let cwd = canonicalize(temp.path());
    let parent = cwd.parent().unwrap().to_path_buf();
    let labels: Vec<String> = project_trust_options(&cwd, true).into_iter().map(|option| option.label).collect();
    let parent_label = format!("Trust parent folder ({})", parent.display());
    assert_eq!(
        labels,
        [
            "Trust",
            parent_label.as_str(),
            "Trust (this session only)",
            "Do not trust",
            "Do not trust (this session only)"
        ]
    );
    let options = project_trust_options(&cwd, false);
    assert_eq!(options.len(), 3);
    assert_eq!(options[1].updates[1].decision, None);

    let store = ProjectTrustStore::new(&temp.path().join("agent"));
    assert_eq!(format_saved_decision(Some(&cwd), None), "none");
    assert!(apply_project_trust_choice(&store, Some(&options[1])).unwrap());
    let saved = store.get_entry(&cwd).unwrap();
    assert_eq!(saved_option_index(&options, saved.as_ref()), Some(1));
    let inherited = format!("trusted (inherited from {})", parent.display());
    assert_eq!(format_saved_decision(options[0].saved_path.as_deref(), saved.as_ref()), inherited);
    assert!(!apply_project_trust_choice(&store, Some(&options[2])).unwrap());
    assert_eq!(store.get(&cwd).unwrap(), Some(false));
    assert!(!apply_project_trust_choice(&store, None).unwrap());
}

#[test]
fn resolves_trust_in_upstream_order() {
    let temp = tempfile::tempdir().unwrap();
    let (home, cwd) = (temp.path().join("home"), temp.path().join("project"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(cwd.join(".pi/skills")).unwrap();
    let store = ProjectTrustStore::new(&temp.path().join("agent"));
    let request = |default, has_ui| ProjectTrustRequest {
        cwd: &cwd,
        home: &home,
        trust_override: None,
        default_project_trust: default,
        extension_decision: None,
        has_ui,
    };
    let decided = |resolution: ProjectTrustResolution| match resolution {
        ProjectTrustResolution::Decided(trusted) => Some(trusted),
        ProjectTrustResolution::Prompt(_) => None,
    };
    let resolve = |request: &ProjectTrustRequest<'_>| decided(resolve_project_trust(&store, request).unwrap());

    assert_eq!(
        resolve(&ProjectTrustRequest { trust_override: Some(false), ..request(DefaultProjectTrust::Always, true) }),
        Some(false)
    );
    assert_eq!(resolve(&request(DefaultProjectTrust::Always, false)), Some(true));
    assert_eq!(resolve(&request(DefaultProjectTrust::Never, true)), Some(false));
    assert_eq!(resolve(&request(DefaultProjectTrust::Ask, false)), Some(false));
    let ProjectTrustResolution::Prompt(prompt) =
        resolve_project_trust(&store, &request(DefaultProjectTrust::Ask, true)).unwrap()
    else {
        panic!("expected a prompt");
    };
    assert!(prompt.message.starts_with("Trust project folder?\n"));
    assert_eq!(prompt.options.len(), 5);

    let extension = ExtensionTrustDecision { trusted: true, remember: true };
    let with_extension =
        ProjectTrustRequest { extension_decision: Some(extension), ..request(DefaultProjectTrust::Never, false) };
    assert_eq!(resolve(&with_extension), Some(true));
    assert_eq!(store.get(&cwd).unwrap(), Some(true), "remembered extension decisions are saved");
    assert_eq!(resolve(&request(DefaultProjectTrust::Never, false)), Some(true), "saved decisions beat the default");

    std::fs::remove_dir_all(cwd.join(".pi")).unwrap();
    store.set(&cwd, None).unwrap();
    assert_eq!(resolve(&request(DefaultProjectTrust::Never, false)), Some(true), "nothing to protect");
    store.set(&cwd, Some(false)).unwrap();
    assert_eq!(resolve(&request(DefaultProjectTrust::Always, true)), Some(false));
    store.set(&cwd, Some(true)).unwrap();
    assert_eq!(resolve(&request(DefaultProjectTrust::Never, false)), Some(true));
    assert_eq!(DefaultProjectTrust::parse("always"), DefaultProjectTrust::Always);
    assert_eq!(DefaultProjectTrust::parse("bogus"), DefaultProjectTrust::Ask);
}

#[test]
fn a_trusted_repository_covers_its_linked_worktrees() {
    let temp = tempfile::tempdir().unwrap();
    let store = ProjectTrustStore::new(&temp.path().join("agent"));
    let (main, worktree) = (temp.path().join("main"), temp.path().join("worktrees/feat"));
    super::context::link_worktree(&main, &worktree, "feat");
    write(&main.join(".pi/settings.json"), "{}");
    assert!(has_trust_requiring_project_resources(&worktree, &temp.path().join("home")));

    store.set(temp.path(), Some(false)).unwrap();
    store.set(&main, Some(true)).unwrap();
    assert_eq!(store.get(&worktree).unwrap(), Some(true));
    assert_eq!(store.get_entry(&worktree).unwrap().unwrap().path, canonicalize(&main));
    store.set(&worktree, Some(false)).unwrap();
    assert_eq!(store.get(&worktree).unwrap(), Some(false));
}

#[test]
fn a_git_file_that_the_repository_does_not_confirm_borrows_no_trust() {
    let temp = tempfile::tempdir().unwrap();
    let store = ProjectTrustStore::new(&temp.path().join("agent"));
    let (main, worktree) = (temp.path().join("main"), temp.path().join("worktrees/feat"));
    let listed = super::context::link_worktree(&main, &worktree, "feat");
    store.set(&main, Some(true)).unwrap();

    // The `.git` file names the trusted repository's git dir.
    let direct = temp.path().join("downloads/direct");
    write(&direct.join(".git"), &format!("gitdir: {}\n", main.join(".git").display()));
    // It names the git dir of a worktree that the repository lists for a different folder.
    let borrowed = temp.path().join("downloads/borrowed");
    write(&borrowed.join(".git"), &format!("gitdir: {}\n", listed.display()));
    // Its own git dir names the trusted repository as the shared one, and itself as the worktree.
    let forged = temp.path().join("downloads/forged");
    write(&forged.join("gd/HEAD"), "ref: refs/heads/main\n");
    write(&forged.join("gd/commondir"), &format!("{}\n", main.join(".git").display()));
    write(&forged.join("gd/gitdir"), &format!("{}\n", forged.join(".git").display()));
    write(&forged.join(".git"), "gitdir: gd\n");

    for folder in [&direct, &borrowed, &forged] {
        assert_eq!(store.get(folder).unwrap(), None, "{}", folder.display());
    }
    assert_eq!(store.get(&worktree).unwrap(), Some(true));
}

// Upstream #10488: on Windows a saved decision matches the folder in any casing, and saving it
// again replaces the old key. Windows only: keys need a drive, and temp paths elsewhere have none.
#[cfg(windows)]
#[test]
fn matches_saved_decisions_regardless_of_casing_on_windows() {
    use crate::resources::path_compare::PathStyle::Windows;
    use crate::resources::trust::{ProjectTrustUpdate, apply_trust_updates, find_nearest_trust_entry};

    let temp = tempfile::tempdir().unwrap();
    let project = canonicalize(temp.path()).join("Project-Mixed");
    std::fs::create_dir_all(&project).unwrap();
    let lower = std::path::PathBuf::from(project.to_string_lossy().to_lowercase());
    let update = |path: &Path, decision| ProjectTrustUpdate { path: path.to_path_buf(), decision: Some(decision) };
    let mut data = std::collections::BTreeMap::new();
    apply_trust_updates(&mut data, &[update(&project, true)], Windows);

    let entry = find_nearest_trust_entry(&data, &lower, Windows).unwrap();
    assert!(entry.decision);
    assert_eq!(entry.path, project);
    apply_trust_updates(&mut data, &[update(&lower, false)], Windows);
    assert_eq!(data.values().collect::<Vec<_>>(), [&Some(false)]);
    assert!(!find_nearest_trust_entry(&data, &project, Windows).unwrap().decision);
}

// pi saves absolute keys only. A relative key must not match through the process's cwd.
#[test]
fn ignores_relative_saved_keys() {
    use crate::resources::path_compare::PathStyle::{Posix, Windows};
    use crate::resources::trust::find_nearest_trust_entry;

    let cwd = std::env::current_dir().unwrap();
    let data = std::collections::BTreeMap::from([("Project".to_string(), Some(true)), (String::new(), Some(true))]);
    for style in [Posix, Windows] {
        assert_eq!(find_nearest_trust_entry(&data, &cwd.join("Project"), style), None);
        assert_eq!(find_nearest_trust_entry(&data, &cwd, style), None);
    }
}

// Files saved before keys were compared by folder can hold one folder in two spellings that
// disagree. The denial wins in either order, and a nearer folder still comes first.
#[cfg(windows)]
#[test]
fn prefers_a_denial_among_spellings_of_one_folder() {
    use crate::resources::path_compare::PathStyle::Windows;
    use crate::resources::trust::find_nearest_trust_entry;

    let temp = tempfile::tempdir().unwrap();
    let project = canonicalize(temp.path()).join("Project-Mixed");
    let child = project.join("child");
    std::fs::create_dir_all(&child).unwrap();
    let lower = project.to_string_lossy().to_lowercase();
    let mixed = project.to_string_lossy().into_owned();
    for (denied, trusted) in [(&lower, &mixed), (&mixed, &lower)] {
        let mut data = std::collections::BTreeMap::from([(denied.clone(), Some(false)), (trusted.clone(), Some(true))]);
        let entry = find_nearest_trust_entry(&data, &project, Windows).unwrap();
        assert!(!entry.decision);
        assert_eq!(entry.path, Path::new(denied));
        data.insert(child.to_string_lossy().into_owned(), Some(true));
        assert!(find_nearest_trust_entry(&data, &child, Windows).unwrap().decision);
    }
}

// Upstream #10488: `/trust` marks and selects the saved decision for the folder in any casing.
#[cfg(windows)]
#[test]
fn trust_options_match_a_saved_decision_in_other_casing() {
    use crate::resources::trust::ProjectTrustStoreEntry;

    let temp = tempfile::tempdir().unwrap();
    let cwd = canonicalize(temp.path()).join("Project-Mixed");
    std::fs::create_dir_all(&cwd).unwrap();
    let options = project_trust_options(&cwd, false);
    let saved = ProjectTrustStoreEntry { path: cwd.to_string_lossy().to_lowercase().into(), decision: false };
    let denied = options.iter().position(|option| !option.trusted).unwrap();
    assert_eq!(saved_option_index(&options, Some(&saved)), Some(denied));
    let label = format_saved_decision(options[0].saved_path.as_deref(), Some(&saved));
    assert_eq!(label, format!("untrusted ({})", saved.path.display()));
}

// A key with `..` reads as one folder but can name another through a symlink, so it never matches.
#[cfg(unix)]
#[test]
fn ignores_saved_keys_with_parent_segments() {
    let temp = tempfile::tempdir().unwrap();
    let root = canonicalize(temp.path());
    let (first, child) = (root.join("first"), root.join("second").join("child"));
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&child).unwrap();
    std::os::unix::fs::symlink(&child, first.join("link")).unwrap();
    let agent = root.join("agent");
    let key = format!("{}/link/..", first.display());
    write(&agent.join("trust.json"), &serde_json::json!({ &key: true }).to_string());
    let store = ProjectTrustStore::new(&agent);
    assert_eq!(store.get(&first).unwrap(), None);
    store.set(&first, None).unwrap();
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(agent.join("trust.json")).unwrap()).unwrap();
    assert_eq!(saved, serde_json::json!({ &key: true }));
}

// NTFS keeps `ı` apart from `I` and `i`. Only ASCII case folds.
#[cfg(windows)]
#[test]
fn keeps_decisions_for_names_that_differ_beyond_ascii_case() {
    use crate::resources::path_compare::PathStyle::Windows;
    use crate::resources::trust::{ProjectTrustUpdate, apply_trust_updates, find_nearest_trust_entry};

    let temp = tempfile::tempdir().unwrap();
    let team = canonicalize(temp.path()).join("Team");
    let (upper, dotless, lower) = (team.join("I"), team.join("\u{131}"), team.join("i"));
    std::fs::create_dir_all(&upper).unwrap();
    std::fs::create_dir_all(&dotless).unwrap();
    let update = |path: &Path, decision| ProjectTrustUpdate { path: path.to_path_buf(), decision };
    let mut data = std::collections::BTreeMap::new();
    apply_trust_updates(&mut data, &[update(&upper, Some(true))], Windows);
    assert_eq!(find_nearest_trust_entry(&data, &dotless, Windows), None);
    assert!(find_nearest_trust_entry(&data, &lower, Windows).unwrap().decision);
    apply_trust_updates(&mut data, &[update(&dotless, None)], Windows);
    assert_eq!(data.len(), 1);
    apply_trust_updates(&mut data, &[update(&lower, Some(false))], Windows);
    assert_eq!(data.len(), 1);
    assert!(!find_nearest_trust_entry(&data, &upper, Windows).unwrap().decision);
}
