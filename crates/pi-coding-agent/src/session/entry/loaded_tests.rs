use serde_json::json;

use super::*;
use crate::session::SessionManager;

fn object(value: Value) -> FileEntry {
    value.as_object().unwrap().clone()
}

fn tool(id: &str, parent: Option<&str>) -> FileEntry {
    object(json!({"type":"message","id":id,"parentId":parent,"timestamp":"t","message":{
        "role":"toolResult","toolCallId":id,"toolName":"read","isError":false,"timestamp":3,
        "content":[{"type":"text","text":"x".repeat(8192)}]}}))
}

#[test]
fn loaded_tool_view_preserves_raw_and_rejects_noncanonical_messages() {
    let raw = tool("t", None);
    let eager = Entry::from_raw(raw.clone());
    let loaded = Entry::from_loaded(raw.clone());
    assert!(eager.metadata_view().is_some());
    assert!(loaded.metadata_view().is_none());
    let copy = loaded.clone();
    assert_eq!(eager, copy);
    assert_eq!(eager.to_json_line(), loaded.to_json_line());
    assert_eq!(copy.clone().into_raw(), raw);
    assert!(copy.metadata_view().is_none());
    assert_eq!(loaded.message(), eager.message());
    assert_eq!(loaded, copy);
    assert!(loaded.metadata_view().is_some() && copy.metadata_view().is_none());
    assert!(std::ptr::eq(loaded.message().unwrap(), loaded.message().unwrap()));
    let moved = copy.with_parent(Some("new"));
    assert_eq!(moved.parent_id(), Some("new"));
    assert_eq!(moved.message(), eager.message());
    assert!(moved.metadata_view().is_some());
    for (key, value) in [("future", json!(1)), ("timestamp", Value::Null), ("content", json!(6))] {
        let mut other = raw.clone();
        other["message"][key] = value;
        let eager = Entry::from_raw(other.clone());
        let loaded = Entry::from_loaded(other);
        assert!(loaded.metadata_view().is_some());
        assert_eq!(eager.data(), loaded.data());
        assert_eq!(eager.to_json_line(), loaded.to_json_line());
    }
}

#[test]
fn selection_materializes_only_the_kept_tool_results() {
    let rows = vec![
        object(json!({"type":"session","version":3,"id":"s","timestamp":"t","cwd":"."})),
        tool("off", None),
        tool("pre", None),
        tool("kept", Some("pre")),
        object(
            json!({"type":"compaction","id":"c","parentId":"kept","timestamp":"t","summary":"sum","firstKeptEntryId":"kept","tokensBefore":10}),
        ),
    ];
    let mut m = SessionManager::in_memory_with(std::path::Path::new("."), Default::default(), rows).unwrap();
    let saved = m.to_jsonl();
    let cached = |m: &SessionManager, id: &str| m.get_entry(id).unwrap().metadata_view().is_some();
    assert_eq!(m.session_stats().tool_results, 3);
    assert!(m.session_name().is_none());
    assert!(["off", "pre", "kept"].iter().all(|id| !cached(&m, id)));
    assert_eq!(m.build_session_context().messages.len(), 2);
    assert!(cached(&m, "kept"));
    assert!(!cached(&m, "off") && !cached(&m, "pre"));
    m.branch("off").unwrap();
    assert_eq!(m.build_session_context().messages.len(), 1);
    assert!(cached(&m, "off") && !cached(&m, "pre"));
    assert_eq!(m.to_jsonl(), saved);
}

#[test]
fn branch_model_search_skips_cold_results_on_both_sides_of_the_response() {
    let before = Entry::from_loaded(tool("before", None));
    let after = Entry::from_loaded(tool("after", None));
    let assistant = Entry::from_raw(object(
        json!({"type":"message", "message": {"role":"assistant", "api":"faux", "provider":"physical", "model":"small", "timestamp":2,"content":[]}}),
    ));
    let change = Entry::from_raw(object(json!({"type":"model_change","provider":"router","modelId":"missing"})));
    let selected = crate::virtual_models::get_branch_selection(&[&change, &before, &assistant, &after], &|_, _| None);
    assert_eq!(selected, Some(("physical".into(), "small".into())));
    assert!(before.metadata_view().is_none() && after.metadata_view().is_none());
}
