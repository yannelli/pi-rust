use serde_json::{Value, json};

use super::{Activity, MAX_TRACKED, PREVIEW_BYTES};

fn item(content: &str) -> Value {
    json!({"content": content, "priority": "high", "status": "in_progress"})
}

fn announce(id: &str) -> Value {
    json!({"sessionUpdate":"subagent_update", "sessionId":id, "title":"Tester", "state":{"state":"running"}})
}

#[test]
fn identified_plans_replace_only_their_own_entries() {
    let mut activity = Activity::default();
    let items = json!({"sessionUpdate":"plan_update", "plan":{
        "type":"items", "planId":"a", "entries":[item("Build"), item("Test")]}});
    assert!(activity.apply("root", &items));
    assert!(!activity.apply("root", &items));
    assert!(activity.apply("root", &json!({"sessionUpdate":"plan", "entries":[item("Checklist")]})));
    assert!(activity.apply(
        "root",
        &json!({"sessionUpdate":"plan_update", "plan":{
        "type":"items", "planId":"b", "entries":[item("Publish")]}})
    ));
    assert!(activity.apply(
        "root",
        &json!({"sessionUpdate":"plan_update", "plan":{
        "type":"markdown", "planId":"a", "content":"# Revised\n- [ ] Ship", "path":"/not-read"}})
    ));
    assert_eq!(
        activity.plan.iter().map(|e| e.content.as_str()).collect::<Vec<_>>(),
        ["# Revised\n- [ ] Ship", "Checklist", "Publish"]
    );
    assert_eq!(activity.plan[2].status, "in_progress");
    assert!(!activity.apply("root", &json!({"sessionUpdate":"plan_removed", "planId":"other"})));
    assert!(activity.apply("root", &json!({"sessionUpdate":"plan_removed", "planId":"a"})));
    assert!(activity.apply("root", &json!({"sessionUpdate":"plan", "entries":[]})));
    assert_eq!(activity.plan.len(), 1);
    assert_eq!(activity.plan[0].content, "Publish");
    assert!(activity.apply(
        "root",
        &json!({"sessionUpdate":"plan_update", "plan":{
        "type":"items", "planId":"b", "entries":[]}})
    ));
    assert!(activity.plan.is_empty());
}

#[test]
fn notices_are_plain_text_events_not_status() {
    let mut activity = Activity::default();
    let notice = json!({"sessionUpdate":"notice", "title":"MCP unavailable", "severity":"warning",
        "description":"Continuing\nwithout it.", "_meta":{"private":"not visible"}});
    assert!(activity.apply("root", &notice));
    assert!(activity.apply("root", &json!({"sessionUpdate":"notice", "title":"Retrying", "severity":"_custom"})));
    assert!(!activity.apply("root", &json!({"sessionUpdate":"notice", "title":"", "severity":"error"})));
    assert_eq!(activity.take_notices(), ["[warning] MCP unavailable: Continuing without it.", "[_custom] Retrying"]);
    assert!(activity.take_notices().is_empty());
    assert!(activity.status().is_empty());
}

fn summary(part: &str) -> Value {
    json!({"sessionUpdate":"compaction_summary_chunk", "compactionId":"job", "content":{"type":"text", "text":part}})
}

#[test]
fn compaction_streams_are_scoped_to_the_session_and_finish_once() {
    let mut activity = Activity::default();
    assert!(activity.apply("root", &announce("child")));
    assert!(activity.apply("root", &summary("Re")));
    assert!(activity.apply("child", &summary("Child")));
    assert!(!activity.apply("root", &summary("tained")));
    assert_eq!(activity.status().len(), 3);
    assert!(activity.take_notices().is_empty());
    let done = json!({"sessionUpdate":"compaction_update", "compactionId":"job", "status":"completed"});
    assert!(activity.apply("root", &done));
    assert!(!activity.apply("root", &done));
    assert!(!activity.apply("root", &summary(" late")));
    assert!(activity.apply("child", &done));
    assert_eq!(
        activity.take_notices(),
        ["Compaction completed: Retained", "Subagent Tester: Compaction completed: Child"]
    );
    assert_eq!(activity.status(), ["Subagent Tester: running"]);
}

#[test]
fn compaction_patches_replace_clear_and_append() {
    let mut activity = Activity::default();
    for patch in [Value::Null, json!([]), json!([{"type":"text", "text":"New "}])] {
        assert!(activity.apply("root", &summary("discard")));
        assert!(!activity.apply(
            "root",
            &json!({"sessionUpdate":"compaction_update", "compactionId":"job",
            "status":"in_progress", "summary":patch})
        ));
        assert!(!activity.apply("root", &summary("summary")));
        assert!(
            activity.apply(
                "root",
                &json!({"sessionUpdate":"compaction_update", "compactionId":"job", "status":"completed"})
            )
        );
        let expected = if patch == json!([]) || patch.is_null() { "summary" } else { "New summary" };
        assert_eq!(activity.take_notices(), [format!("Compaction completed: {expected}")]);
        assert!(activity.status().is_empty());
        activity = Activity::default();
    }
    assert!(activity.apply(
        "root",
        &json!({"sessionUpdate":"compaction_update", "compactionId":"a", "status":"_queued", "error":"Offline"})
    ));
    assert_eq!(activity.status(), ["Compaction: _queued"]);
    assert!(
        activity.apply("root", &json!({"sessionUpdate":"compaction_update", "compactionId":"a", "status":"failed"}))
    );
    assert_eq!(activity.take_notices(), ["Compaction failed: Offline"]);
}

#[test]
fn only_announced_children_can_send_updates_or_announce_descendants() {
    let mut activity = Activity::default();
    assert!(activity.apply("root", &json!({"sessionUpdate":"subagent_update", "sessionId":"child"})));
    assert!(activity.is_child("child"));
    assert!(!activity.is_child("root"));
    assert!(!activity.apply("stranger", &announce("other")));
    assert!(!activity.is_child("other"));
    assert!(activity.apply("child", &announce("worker")));
    assert!(!activity.apply("worker", &announce("root")));
    assert!(!activity.apply("worker", &announce("worker")));
    assert!(!activity.apply("root", &announce("worker")));
    assert!(activity.apply("root", &json!({"sessionUpdate":"plan", "entries":[item("Root")]})));
    assert!(!activity.apply("stranger", &json!({"sessionUpdate":"plan", "entries":[]})));
    assert!(activity.apply("worker", &json!({"sessionUpdate":"plan", "entries":[item("Child")]})));
    assert_eq!(activity.plan[0].content, "Root");
    let thought = json!({"sessionUpdate":"agent_thought_chunk", "content":{"type":"text", "text":"private"}});
    assert!(activity.apply("worker", &thought));
    assert!(!activity.apply("worker", &thought));
    assert_eq!(activity.status()[1], "Subagent Tester: running · Thinking");
    assert!(activity.apply(
        "worker",
        &json!({"sessionUpdate":"tool_call", "toolCallId":"tool", "title":"Check build",
        "status":"pending", "rawInput":{"token":"private"}})
    ));
    assert_eq!(activity.status()[1], "Subagent Tester: running · Check build: pending");
    assert!(activity.take_notices().is_empty());
}

#[test]
fn child_labels_and_state_are_independent_nullable_patches() {
    let mut activity = Activity::default();
    assert!(activity.apply("root", &announce("child")));
    let patch = |state: Value| json!({"sessionUpdate":"subagent_update", "sessionId":"child", "state":state});
    assert!(activity.apply(
        "root",
        &json!({"sessionUpdate":"subagent_update", "sessionId":"child",
        "title":null, "description":"Reviewer"})
    ));
    assert_eq!(activity.status(), ["Subagent Reviewer: running"]);
    assert!(activity.apply("root", &patch(json!({"state":"requires_action"}))));
    assert_eq!(activity.status(), ["Subagent Reviewer: requires action"]);
    assert!(activity.apply("root", &patch(Value::Null)));
    assert_eq!(activity.status(), ["Subagent Reviewer: unconfirmed"]);
    let idle = patch(json!({"state":"idle", "stopReason":"error", "error":{"code":-32000,"message":"private"}}));
    assert!(activity.apply("root", &idle));
    assert!(!activity.apply("root", &idle));
    assert!(activity.is_child("child"));
    assert!(activity.status().is_empty());
    assert_eq!(activity.take_notices(), ["Subagent Reviewer: idle (error)"]);
    assert!(activity.apply("root", &patch(json!({"state":"running"}))));
    assert_eq!(activity.status(), ["Subagent Reviewer: running"]);
}

#[test]
fn directed_messages_patch_only_their_own_view_without_notices() {
    let mut activity = Activity::default();
    activity.apply("root", &announce("one"));
    activity.apply("root", &announce("two"));
    let chunk = |text: &str| json!({"sessionUpdate":"session_message_chunk", "messageId":"m", "content":{"type":"text", "text":text}});
    let incoming = |sender: &str| json!({"sessionUpdate":"session_message", "messageId":"m", "senderSessionId":sender, "recipientSessionId":"root"});
    assert!(!activity.apply("root", &incoming("stranger")));
    assert!(!activity.is_child("stranger"));
    assert!(!activity.apply("root", &chunk("Test ")));
    assert!(activity.apply("root", &incoming("one")));
    assert!(activity.apply("root", &chunk("OK")));
    assert!(activity.apply("two", &chunk("Other")));
    assert!(activity.status()[0].ends_with("Sent: Test OK"));
    assert!(activity.status()[1].ends_with("Message: Other"));
    assert!(activity.apply(
        "root",
        &json!({"sessionUpdate":"session_message", "messageId":"m", "content":[{"type":"text", "text":"Replaced"}]})
    ));
    assert!(activity.status()[0].ends_with("Sent: Replaced"));
    assert!(activity.apply("root", &json!({"sessionUpdate":"session_message", "messageId":"m", "content":null})));
    assert_eq!(activity.status()[0], "Subagent Tester: running");
    assert!(activity.status()[1].ends_with("Message: Other"));
    assert!(activity.take_notices().is_empty());
}

#[test]
fn activity_windows_and_stream_previews_are_bounded() {
    let mut activity = Activity::default();
    for i in 0..MAX_TRACKED + 2 {
        activity.apply("root", &json!({"sessionUpdate":"notice", "title":"Test", "severity":"info"}));
        activity.apply("root", &announce(&i.to_string()));
    }
    assert_eq!(activity.take_notices().len(), MAX_TRACKED);
    assert_eq!(activity.status().len(), MAX_TRACKED);
    assert!(activity.apply("root", &summary(&"界".repeat(PREVIEW_BYTES))));
    assert!(!activity.apply("root", &summary("secret tail")));
    assert!(
        activity
            .apply("root", &json!({"sessionUpdate":"compaction_update", "compactionId":"job", "status":"completed"}))
    );
    let notices = activity.take_notices();
    assert!(notices[0].len() <= PREVIEW_BYTES + 32);
    assert!(!notices[0].contains("secret tail"));
}
