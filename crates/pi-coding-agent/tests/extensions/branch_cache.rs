//! `ctx.sessionManager.getBranch()` of this runtime's own session: the path comes from the cached
//! entries, so every read must stay equal to the path Rust builds from its own index.

use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::session::{NewSessionOptions, SessionManager};
use serde_json::{Value, json};
use std::time::Duration;

use crate::extensions::harness::{Setup, harness};
use crate::interactive::watchdog::Watchdog;

const BRANCH_PROBE: &str = r#"
const ids = (list) => list.map((entry) => entry.id);
const snapshot = (ctx) => {
	const manager = ctx.sessionManager;
	const branch = manager.getBranch();
	const entries = manager.getEntries();
	const first = branch[0]?.id ?? null;
	const second = branch[1]?.id ?? null;
	return {
		leaf: manager.getLeafId(),
		full: ids(branch),
		fromFirst: first === null ? [] : ids(manager.getBranch(first)),
		fromSecond: second === null ? [] : ids(manager.getBranch(second)),
		missing: manager.getBranch("no-such-entry").length,
		shared: branch.every((entry) => entries.includes(entry)),
		freshArray: branch !== manager.getBranch(),
	};
};
const extension = (pi) => {
	pi.registerCommand("snapshot", { handler: async (_args, ctx) => pi.appendEntry("branch-probe", snapshot(ctx)) });
	pi.registerCommand("mutate", {
		handler: async (_args, ctx) => {
			const manager = ctx.sessionManager;
			const before = ids(manager.getBranch());
			for (const entry of manager.getBranch()) entry.parentId = "corrupted";
			const after = ids(manager.getBranch());
			pi.appendEntry("branch-probe", {
				before,
				after,
				sameAfterMutation: before.join() === after.join(),
				entriesUnchanged: ids(manager.getEntries()).join() === before.join(),
			});
		},
	});
	pi.registerCommand("mutate-id", {
		handler: async (_args, ctx) => {
			const manager = ctx.sessionManager;
			const before = manager.getBranch();
			for (const entry of before) entry.id = `corrupted-${entry.id}`;
			const after = manager.getBranch();
			pi.appendEntry("branch-probe", {
				length: before.length,
				sameObjects: after.length === before.length && after.every((entry, index) => entry === before[index]),
			});
		},
	});
	pi.registerCommand("walk", {
		handler: async (args, ctx) => {
			const walk = (from) => ctx.sessionManager.getBranch(from).map((entry) => [entry.id, entry.parentId ?? null]);
			const froms = JSON.parse(args);
			pi.appendEntry("branch-probe", { leaf: walk(), from: froms.map(walk) });
		},
	});
};
export default extension;
"#;

/// The last `branch-probe` payload the extension appended.
fn probe(manager: &SessionManager) -> Value {
    manager
        .entries()
        .iter()
        .rev()
        .find(|entry| entry.raw().get("customType").and_then(Value::as_str) == Some("branch-probe"))
        .and_then(|entry| entry.raw().get("data").cloned())
        .expect("a branch probe")
}

fn rust_branch(manager: &SessionManager, from: Option<&str>) -> Vec<String> {
    manager.get_branch(from).into_iter().map(|entry| entry.id().to_string()).collect()
}

/// The path Rust builds for the state a probe read: the probe appends its own entry after
/// computing, so the trailing probe entries are not part of what it saw.
fn rust_branch_at_probe(manager: &SessionManager) -> Vec<String> {
    let mut branch = rust_branch(manager, None);
    while let Some(last) = branch.last() {
        let probe = manager.get_entry(last).and_then(|entry| entry.raw().get("customType")).and_then(Value::as_str)
            == Some("branch-probe");
        if !probe {
            break;
        }
        branch.pop();
    }
    branch
}

fn ids(value: &Value) -> Vec<String> {
    value.as_array().expect("an id list").iter().filter_map(Value::as_str).map(str::to_string).collect()
}

/// Each read is compared with the path Rust builds from its own index after the same mutation.
#[tokio::test(flavor = "multi_thread")]
async fn branch_reads_match_rust_through_mutations() {
    let _watchdog =
        Watchdog::start("branch_cache::branch_reads_match_rust_through_mutations", Duration::from_secs(120));
    let h = harness(Setup {
        files: vec![("branch.ts", BRANCH_PROBE.to_string())],
        load: vec!["branch.ts"],
        responses: vec![FauxResponse::text("done")],
        ..Setup::default()
    })
    .await;
    h.session.prompt("go", Vec::new()).await.unwrap();

    let check = |h: &crate::extensions::harness::Harness| {
        let manager = h.session.session_manager();
        let probe = probe(&manager);
        let branch = rust_branch_at_probe(&manager);
        assert_eq!(probe["leaf"].as_str().map(str::to_string), branch.last().cloned(), "leaf after {:?}", branch);
        assert_eq!(ids(&probe["full"]), branch, "full branch");
        let first = ids(&probe["full"]).first().cloned();
        let second = ids(&probe["full"]).get(1).cloned();
        for (label, from, reported) in [
            ("the first entry", first, ids(&probe["fromFirst"])),
            ("the second entry", second, ids(&probe["fromSecond"])),
        ] {
            // An unknown id is not a leaf read: with no entries there is nothing to start from.
            let expected = from.as_deref().map_or_else(Vec::new, |id| rust_branch(&manager, Some(id)));
            assert_eq!(reported, expected, "from {label}");
        }
        assert_eq!(probe["missing"], 0, "an unknown id has no path");
        assert_eq!(probe["shared"], true, "branch entries are the cached objects getEntries returns");
        assert_eq!(probe["freshArray"], true, "each read is a new array");
        ids(&probe["full"])
    };

    h.session.prompt("/snapshot", Vec::new()).await.unwrap();
    let before = check(&h);
    assert!(!before.is_empty());

    _watchdog.stage("appended prompt");
    // A prompt appends entries and moves the leaf.
    h.session.prompt("again", Vec::new()).await.unwrap();
    h.session.prompt("/snapshot", Vec::new()).await.unwrap();
    let grown = check(&h);
    assert!(grown.len() > before.len(), "{grown:?} vs {before:?}");

    // A label appends an entry, so it becomes the leaf and the branch ends with it.
    let target = before.last().cloned().expect("an entry to label");
    h.session.set_label(&target, Some("sample")).unwrap();
    h.session.prompt("/snapshot", Vec::new()).await.unwrap();
    let labelled = check(&h);
    assert!(labelled.contains(&target), "the labelled entry stays on the path");
    assert_eq!(h.session.session_manager().get_label(&target), Some("sample"));

    _watchdog.stage("new session");
    // A new session replaces the entries and bumps the generation.
    h.session.session_manager().new_session(NewSessionOptions::default()).unwrap();
    h.session.prompt("/snapshot", Vec::new()).await.unwrap();
    let replaced = check(&h);
    assert!(replaced.is_empty(), "the new session holds only its probe entry: {replaced:?}");
}

/// The cache keeps the `parentId` each entry arrived with, so a handler rewriting the shared
/// object cannot turn later paths into a different tree.
#[tokio::test(flavor = "multi_thread")]
async fn rewriting_a_shared_entry_cannot_corrupt_the_path() {
    let _watchdog =
        Watchdog::start("branch_cache::rewriting_a_shared_entry_cannot_corrupt_the_path", Duration::from_secs(120));
    let h = harness(Setup {
        files: vec![("branch.ts", BRANCH_PROBE.to_string())],
        load: vec!["branch.ts"],
        responses: vec![FauxResponse::text("done")],
        ..Setup::default()
    })
    .await;
    h.session.prompt("go", Vec::new()).await.unwrap();
    _watchdog.stage("parentId rewrite");
    h.session.prompt("/mutate", Vec::new()).await.unwrap();

    let manager = h.session.session_manager();
    let probe = probe(&manager);
    assert_eq!(probe["sameAfterMutation"], true, "the path survives parentId rewrites: {probe}");
    assert_eq!(probe["entriesUnchanged"], true, "getEntries ids are unaffected");
    assert_eq!(ids(&probe["after"]), rust_branch_at_probe(&manager), "and it is still the path Rust builds");
}

/// `branch()` and `reset_leaf()` move the leaf without appending an entry, so the cached entries
/// cannot show it: the path has to follow Rust's leaf, not the last entry read.
#[tokio::test(flavor = "multi_thread")]
async fn leaf_moves_without_an_append_follow_rust() {
    let _watchdog = Watchdog::start("branch_cache::leaf_moves_without_an_append_follow_rust", Duration::from_secs(120));
    let h = harness(Setup {
        files: vec![("branch.ts", BRANCH_PROBE.to_string())],
        load: vec!["branch.ts"],
        responses: vec![FauxResponse::text("done")],
        ..Setup::default()
    })
    .await;
    h.session.prompt("go", Vec::new()).await.unwrap();
    h.session.prompt("/snapshot", Vec::new()).await.unwrap();

    let _watchdog = &_watchdog;
    let full = {
        let mut manager = h.session.session_manager();
        let full = rust_branch_at_probe(&manager);
        assert!(full.len() > 2, "a branch to move inside: {full:?}");
        let target = full[1].clone();
        _watchdog.stage("branch to an earlier entry");
        manager.branch(&target).unwrap();
        full
    };
    h.session.prompt("/snapshot", Vec::new()).await.unwrap();
    let moved = {
        let manager = h.session.session_manager();
        let probe = probe(&manager);
        assert_eq!(ids(&probe["full"]), full[..2].to_vec(), "the path ends at the new leaf: {probe}");
        assert_eq!(ids(&probe["full"]), rust_branch_at_probe(&manager), "and it matches Rust");
        full[1].clone()
    };
    assert_eq!(moved, full[1]);

    _watchdog.stage("reset leaf");
    h.session.session_manager().reset_leaf();
    h.session.prompt("/snapshot", Vec::new()).await.unwrap();
    let reset = {
        let manager = h.session.session_manager();
        let probe = probe(&manager);
        assert_eq!(ids(&probe["full"]), Vec::<String>::new(), "a reset leaf has no path: {probe}");
        assert_eq!(probe["leaf"], serde_json::Value::Null, "and Rust reports no leaf: {probe}");
        ids(&probe["full"])
    };
    assert!(reset.is_empty());
}

/// The leaf is remembered as a string, so a handler that rewrites the shared entries' ids cannot
/// make the default branch read start from an id the index no longer holds.
#[tokio::test(flavor = "multi_thread")]
async fn rewriting_a_shared_id_keeps_the_leaf() {
    let _watchdog = Watchdog::start("branch_cache::rewriting_a_shared_id_keeps_the_leaf", Duration::from_secs(120));
    let h = harness(Setup {
        files: vec![("branch.ts", BRANCH_PROBE.to_string())],
        load: vec!["branch.ts"],
        responses: vec![FauxResponse::text("done")],
        ..Setup::default()
    })
    .await;
    h.session.prompt("go", Vec::new()).await.unwrap();
    _watchdog.stage("id rewrite");
    h.session.prompt("/mutate-id", Vec::new()).await.unwrap();

    let manager = h.session.session_manager();
    let probe = probe(&manager);
    assert_eq!(probe["sameObjects"], true, "the path survives id rewrites: {probe}");
    assert!(probe["length"].as_u64().unwrap_or(0) > 0, "the branch is not empty: {probe}");
}

/// Duplicate ids, a dangling parent, and a cycle, loaded from a file: the walk keeps the last
/// entry of an id and stops where Rust stops.
#[tokio::test(flavor = "multi_thread")]
async fn malformed_trees_match_rust() {
    let _watchdog = Watchdog::start("branch_cache::malformed_trees_match_rust", Duration::from_secs(120));
    let h = harness(Setup {
        files: vec![("branch.ts", BRANCH_PROBE.to_string())],
        load: vec!["branch.ts"],
        ..Setup::default()
    })
    .await;
    // The first read caches the session the harness started with, so the switch must replace it.
    h.session.prompt("/walk []", Vec::new()).await.unwrap();

    let header = json!({"type": "session", "version": 3, "id": "malformed",
        "timestamp": "2026-01-01T00:00:00.000Z", "cwd": h.cwd.display().to_string()});
    let entry = |id: &str, parent: Option<&str>| {
        json!({"type": "custom", "customType": "node", "id": id, "parentId": parent,
            "timestamp": "2026-01-01T00:00:01.000Z"})
    };
    let lines = [
        header,
        entry("a", None),
        entry("b", Some("a")),
        entry("b", Some("missing")),
        entry("c", Some("b")),
        entry("loop1", Some("loop2")),
        entry("loop2", Some("loop1")),
    ];
    let file = h.cwd.join("malformed.jsonl");
    std::fs::write(&file, lines.iter().map(|line| format!("{line}\n")).collect::<String>()).unwrap();

    let froms = ["c", "b", "a", "loop1", "missing", ""];
    let walk = |manager: &SessionManager, from: Option<&str>| {
        let path = manager.get_branch(from).into_iter().map(|entry| json!([entry.id(), entry.parent_id()]));
        Value::Array(path.collect())
    };
    let expected = {
        let mut manager = h.session.session_manager();
        manager.set_session_file(&file).unwrap();
        let from: Vec<Value> = froms.iter().map(|from| walk(&manager, Some(from))).collect();
        json!({"leaf": walk(&manager, None), "from": from})
    };
    assert_eq!(expected["leaf"].as_array().map(Vec::len), Some(7), "a cycle stops after one more entry than the 6");
    assert_eq!(expected["from"][0], json!([["b", "missing"], ["c", "b"]]), "the last `b` wins");

    _watchdog.stage("walk");
    h.session.prompt(&format!("/walk {}", json!(froms)), Vec::new()).await.unwrap();
    assert_eq!(probe(&h.session.session_manager()), expected);
}
