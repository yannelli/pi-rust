//! Prompting, queues, and the transcript system prompt (upstream `agent-session-prompt`,
//! `agent-session-queue`, `agent-session-concurrent`, and `agent-session-retry-events` tests).

use std::sync::Arc;
use std::time::Duration;

use pi_ai::providers::faux::FauxResponse;
use pi_ai::{ContentBlock, Message, StopReason, UserContent};
use pi_coding_agent::agent_session::{PromptDisposition, PromptOptions, StreamingBehavior};
use pi_coding_agent::model_resolver::ScopedModel;
use pi_coding_agent::session::SessionManager;
use serde_json::json;

use crate::agent_session::harness::{Options, event_order, harness, open_session, roles, text, wait_until};

#[tokio::test]
async fn runs_tools_persists_and_resumes_sessions() {
    let h = harness(Options {
        responses: vec![
            FauxResponse::tool_call("w1", "write", json!({"path": "notes.txt", "content": "meeting on Friday"})),
            FauxResponse::tool_call("r1", "read", json!({"path": "notes.txt"})),
            FauxResponse::text("The meeting is on Friday."),
            FauxResponse::text("Still Friday."),
        ],
        files: vec![("AGENTS.md", "Project rule: be brief.")],
        ..Options::default()
    })
    .await;
    let disposition = h.session.prompt("Write notes.txt, then read it back.", Vec::new()).await.unwrap();
    assert_eq!(disposition, PromptDisposition::Started);

    assert_eq!(std::fs::read_to_string(h.cwd.join("notes.txt")).unwrap(), "meeting on Friday");
    let requests = h.requests();
    let system = requests[0].system_prompt.clone().unwrap();
    assert!(system.contains("Project rule: be brief.") && system.contains("- read: "));
    let tools: Vec<&str> = requests[0].tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(tools, ["read", "bash", "edit", "write"]);
    assert!(text(requests[2].messages.last().unwrap()).contains("meeting on Friday"));
    let messages = h.session.messages();
    assert_eq!(roles(&messages), ["system", "user", "assistant", "toolResult", "assistant", "toolResult", "assistant"]);
    let Message::System(leading) = &messages[0] else { panic!("leading system message") };
    let sections = leading.sections.as_ref().unwrap();
    assert!(sections.contains_key("tools") && sections.contains_key("project_context"));
    assert!(leading.tools_added.as_ref().is_some_and(|tools| tools.len() == 4));

    let file = h.session.session_file().unwrap();
    let resumed = open_session(&h.services, SessionManager::open(&file).unwrap()).await;
    assert_eq!(resumed.model().unwrap().id, "tiny");
    assert_eq!(resumed.messages().len(), 7);
    resumed.prompt("Which day?", Vec::new()).await.unwrap();
    let last = h.requests().last().unwrap().clone();
    assert_eq!(last.messages.len(), 7, "the unchanged prompt adds no system update");
}

#[tokio::test]
async fn emits_upstream_event_order_for_prompts_and_tool_turns() {
    let h = harness(Options {
        responses: vec![
            FauxResponse::text("hello"),
            FauxResponse::tool_call("c1", "ls", json!({})),
            FauxResponse::text("done"),
        ],
        ..Options::default()
    })
    .await;
    h.session.prompt("hi", Vec::new()).await.unwrap();
    let single = [
        "agent_start",
        "turn_start",
        "message_start:system",
        "message_end:system",
        "message_start:user",
        "message_end:user",
        "message_start:assistant",
        "message_update",
        "message_end:assistant",
        "turn_end",
        "agent_end",
        "agent_settled",
    ];
    assert_eq!(event_order(&h.events()), single);

    h.events.lock().unwrap().clear();
    h.session.set_active_tools_by_name(&["read".into(), "ls".into()]);
    h.session.prompt("list", Vec::new()).await.unwrap();
    let order = event_order(&h.events());
    assert_eq!(
        order,
        [
            "agent_start",
            "turn_start",
            "message_start:system",
            "message_end:system",
            "message_start:user",
            "message_end:user",
            "message_start:assistant",
            "message_update",
            "message_end:assistant",
            "tool_execution_start:ls",
            "tool_execution_end:ls",
            "message_start:toolResult",
            "message_end:toolResult",
            "turn_end",
            "turn_start",
            "message_start:assistant",
            "message_update",
            "message_end:assistant",
            "turn_end",
            "agent_end",
            "agent_settled",
        ]
    );
    let update = h.events().into_iter().find(|event| event["type"] == "message_end").unwrap();
    let system = &update["message"];
    assert_eq!(system["role"], "system");
    let removed: Vec<&str> =
        system["toolsRemoved"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    let added: Vec<&str> =
        system["toolsAdded"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    assert_eq!((removed, added), (vec!["bash", "edit", "write"], vec!["ls"]));
}

/// A 1x1 PNG.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

#[tokio::test]
async fn preserves_images_and_rejects_prompts_while_streaming() {
    let h = harness(Options {
        responses: vec![FauxResponse::text("x".repeat(400)), FauxResponse::text("after steer")],
        delay: Some(Duration::from_millis(2)),
        ..Options::default()
    })
    .await;
    let image = ContentBlock::Image { data: PNG.into(), mime_type: "image/png".into() };
    let session = h.session.clone();
    let running = tokio::spawn(async move { session.prompt("look", vec![image]).await });
    wait_until(|| h.session.is_streaming() && !h.events_of("message_update").is_empty()).await;

    let error = h.session.prompt("again", Vec::new()).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "Agent is already processing. Specify streamingBehavior ('steer' or 'followUp') to queue the message."
    );
    let queued = PromptOptions { streaming_behavior: Some(StreamingBehavior::Steer), ..PromptOptions::default() };
    assert_eq!(h.session.prompt_with("steered", queued).await.unwrap(), PromptDisposition::Queued);
    assert_eq!(h.session.steering_messages(), ["steered"]);
    assert_eq!(h.session.pending_message_count(), 1);
    running.await.unwrap().unwrap();

    let requests = h.requests();
    let Some(Message::User(user)) = requests[0].messages.iter().find(|m| matches!(m, Message::User(_))) else {
        panic!("user message")
    };
    let pi_ai::UserContent::Blocks(blocks) = &user.content else { panic!("blocks") };
    assert!(blocks.iter().any(|block| matches!(block, ContentBlock::Image { .. })));
    assert_eq!(text(requests[1].messages.last().unwrap()), "steered");
    let updates = h.events_of("queue_update");
    assert_eq!(updates.first().unwrap()["steering"], json!(["steered"]));
    assert_eq!(updates.last().unwrap()["steering"], json!([]));
    assert_eq!(h.session.pending_message_count(), 0);
}

/// A solid gray RGB PNG of the given size, base64 encoded.
fn gray_png(width: u32, height: u32) -> String {
    use base64::Engine;
    let image = image::RgbImage::from_pixel(width, height, image::Rgb([0x80; 3]));
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).unwrap();
    base64::engine::general_purpose::STANDARD.encode(png.into_inner())
}

// Upstream #11738: queued messages skipped the image resize idle prompts get.
#[tokio::test]
async fn resizes_images_in_steering_follow_up_and_streaming_prompt_messages() {
    let h = harness(Options {
        responses: vec![
            FauxResponse::text("x".repeat(400)),
            FauxResponse::text("second"),
            FauxResponse::text("third"),
            FauxResponse::text("fourth"),
        ],
        delay: Some(Duration::from_millis(2)),
        ..Options::default()
    })
    .await;
    let data = gray_png(1200, 9000);
    let image = ContentBlock::Image { data: data.clone(), mime_type: "image/png".into() };
    let session = h.session.clone();
    let running = tokio::spawn(async move { session.prompt("idle", Vec::new()).await });
    wait_until(|| h.session.is_streaming() && !h.events_of("message_update").is_empty()).await;
    h.session.steer("steer", vec![image.clone()]).await.unwrap();
    h.session.follow_up("follow up", vec![image.clone()]).await.unwrap();
    let queued = PromptOptions {
        images: vec![image],
        streaming_behavior: Some(StreamingBehavior::FollowUp),
        ..PromptOptions::default()
    };
    assert_eq!(h.session.prompt_with("streaming prompt", queued).await.unwrap(), PromptDisposition::Queued);
    running.await.unwrap().unwrap();
    wait_until(|| !h.session.is_streaming() && h.requests().len() >= 4).await;

    let entries = h.entries();
    for prompt in ["steer", "follow up", "streaming prompt"] {
        let content = entries
            .iter()
            .filter(|entry| entry["type"] == "message" && entry["message"]["role"] == "user")
            .map(|entry| entry["message"]["content"].as_array().unwrap())
            .find(|content| content[0]["text"].as_str().unwrap().split('\n').next() == Some(prompt))
            .unwrap_or_else(|| panic!("no user message {prompt:?}"));
        let images: Vec<_> = content.iter().filter(|block| block["type"] == "image").collect();
        assert_eq!(images.len(), 1, "{prompt}");
        assert!(images[0]["data"] != data.as_str(), "{prompt} saved the original image");
        let text = content[0]["text"].as_str().unwrap();
        assert!(text.contains("original 1200x9000, displayed at 267x2000"), "{text}");
    }
    let sent: Vec<String> = h
        .requests()
        .iter()
        .flat_map(|context| context.messages.clone())
        .filter_map(|message| match message {
            Message::User(user) => Some(user.content),
            _ => None,
        })
        .flat_map(|content| match content {
            pi_ai::UserContent::Blocks(blocks) => blocks,
            pi_ai::UserContent::Text(_) => Vec::new(),
        })
        .filter_map(|block| match block {
            ContentBlock::Image { data, .. } => Some(data),
            _ => None,
        })
        .collect();
    assert!(!sent.is_empty());
    assert!(!sent.contains(&data), "a request sent the original image");
    assert_eq!(h.session.pending_message_count(), 0);
    let updates = h.events_of("queue_update");
    assert_eq!(updates.last().unwrap(), &json!({"type": "queue_update", "steering": [], "followUp": []}));
}

#[tokio::test]
async fn delivers_follow_ups_after_the_run_and_aborts_cleanly() {
    let h = harness(Options {
        responses: vec![FauxResponse::text("first"), FauxResponse::text("second"), FauxResponse::Hang],
        delay: Some(Duration::from_millis(5)),
        ..Options::default()
    })
    .await;
    let session = h.session.clone();
    let running = tokio::spawn(async move { session.prompt("one", Vec::new()).await });
    wait_until(|| h.session.is_streaming()).await;
    h.session.follow_up("two", Vec::new()).await.unwrap();
    running.await.unwrap().unwrap();
    let users: Vec<String> = h.session.messages().iter().filter(|m| m.role() == "user").map(text).collect();
    assert_eq!(users, ["one", "two"]);

    let session = h.session.clone();
    let hanging = tokio::spawn(async move { session.prompt("three", Vec::new()).await });
    wait_until(|| h.requests().len() == 3).await;
    h.session.abort().await;
    hanging.await.unwrap().unwrap();
    assert!(h.session.is_idle());
    let Some(Message::Assistant(last)) = h.session.messages().pop() else { panic!("assistant") };
    assert_eq!(last.stop_reason, StopReason::Aborted);
    assert_eq!(h.events().last().unwrap(), &json!({"type": "agent_settled", "aborted": true}));
    let entries = h.entries();
    assert!(entries.iter().any(|entry| entry["message"]["stopReason"] == "aborted"));
}

// Upstream #8581: the queue kept an image without text after its delivery.
#[tokio::test]
async fn delivered_image_only_messages_leave_the_queue() {
    let h = harness(Options {
        responses: vec![
            FauxResponse::tool_call("call-1", "bash", json!({"command": "sleep 0.5"})),
            FauxResponse::text("done"),
        ],
        ..Options::default()
    })
    .await;
    let session = h.session.clone();
    let running = tokio::spawn(async move { session.prompt("go", Vec::new()).await });
    wait_until(|| !h.events_of("tool_execution_start").is_empty()).await;
    let image = ContentBlock::Image { data: PNG.into(), mime_type: "image/png".into() };
    h.session.steer("", vec![image]).await.unwrap();
    assert_eq!(h.session.pending_message_count(), 1);
    running.await.unwrap().unwrap();
    let Message::User(delivered) = h.requests()[1].messages.last().unwrap().clone() else { panic!("a user message") };
    let UserContent::Blocks(blocks) = delivered.content else { panic!("content blocks") };
    assert!(blocks.iter().any(|block| matches!(block, ContentBlock::Image { .. })));
    assert_eq!(h.session.pending_message_count(), 0);
}

#[tokio::test]
async fn sends_queued_follow_ups_after_the_current_turn() {
    let h = harness(Options {
        responses: vec![
            FauxResponse::tool_call("call-1", "bash", json!({"command": "sleep 1"})),
            FauxResponse::text("after tools"),
            FauxResponse::text("after follow-up"),
        ],
        ..Options::default()
    })
    .await;
    let session = h.session.clone();
    let running = tokio::spawn(async move { session.prompt("go", Vec::new()).await });
    wait_until(|| !h.events_of("tool_execution_start").is_empty()).await;
    h.session.follow_up("now please", Vec::new()).await.unwrap();
    assert_eq!(h.session.send_follow_ups_now(), 1);
    assert_eq!(h.session.steering_messages(), ["now please"]);
    assert!(h.session.follow_up_messages().is_empty());
    assert_eq!(h.session.send_follow_ups_now(), 0);
    running.await.unwrap().unwrap();

    let requests = h.requests();
    assert_eq!(requests.len(), 2, "the message joins the turn after the tool call");
    assert_eq!(text(requests[1].messages.last().unwrap()), "now please");
    let updates = h.events_of("queue_update");
    assert!(
        updates.iter().any(|update| update["steering"] == json!(["now please"]) && update["followUp"] == json!([]))
    );
    assert_eq!(h.session.pending_message_count(), 0);
}

#[tokio::test]
async fn expands_skills_and_prompt_templates() {
    let skill = "---\nname: deploy\ndescription: Deploy the app\n---\nRun the deploy script.";
    let h = harness(Options {
        responses: vec![FauxResponse::text("ok"), FauxResponse::text("ok")],
        files: vec![(".pi/skills/deploy/SKILL.md", skill), (".pi/prompts/review.md", "Review $1 carefully.")],
        ..Options::default()
    })
    .await;
    h.session.prompt("/skill:deploy now", Vec::new()).await.unwrap();
    h.session.prompt("/review main.rs", Vec::new()).await.unwrap();
    let requests = h.requests();
    let first = text(requests[0].messages.last().unwrap());
    assert!(first.contains("Run the deploy script.") && first.contains("now"), "{first}");
    assert_eq!(text(requests[1].messages.last().unwrap()), "Review main.rs carefully.");
    assert!(requests[0].system_prompt.as_deref().unwrap().contains("deploy"));
}

#[tokio::test]
async fn switches_models_and_thinking_levels_with_events() {
    let h = harness(Options::default()).await;
    let session = Arc::clone(&h.session);
    assert_eq!(session.thinking_level().as_str(), "medium");
    session.set_thinking_level(pi_ai::ThinkingLevel::High, false);
    assert_eq!(h.events_of("thinking_level_changed"), [json!({"type": "thinking_level_changed", "level": "high"})]);
    assert_eq!(session.cycle_thinking_level(false).unwrap().as_str(), "off", "xhigh is not offered, so it wraps");

    let other = session.model_runtime().get_model("local", "other").unwrap();
    session.set_model(other.clone(), false).await.unwrap();
    assert_eq!(session.model().unwrap().id, "other");
    assert_eq!(session.thinking_level().as_str(), "off", "a model without reasoning clamps to off");
    let mut missing = other;
    missing.provider = "nowhere".into();
    let error = session.set_model(missing, false).await.unwrap_err();
    assert_eq!(error.to_string(), "No API key for nowhere/other");
    let runtime = session.model_runtime().clone();
    let scoped = ["tiny", "other"]
        .map(|id| ScopedModel { model: runtime.get_model("local", id).unwrap(), thinking_level: None });
    session.set_scoped_models(scoped.to_vec());
    let cycled = session.cycle_model(false, false).unwrap();
    assert_eq!(cycled.model.id, "tiny");
    let entries = h.entries();
    let kinds: Vec<&str> = entries.iter().filter_map(|entry| entry["type"].as_str()).collect();
    assert!(kinds.iter().filter(|kind| **kind == "model_change").count() >= 3);
    assert!(kinds.contains(&"thinking_level_change"));
}

// Regression test for https://github.com/earendil-works/pi/issues/11806
#[tokio::test]
async fn cycles_to_the_only_scoped_model_and_to_the_first_scoped_model_from_outside_the_scope() {
    let h = harness(Options {
        providers: json!({"third": {"baseUrl": "http://unused", "api": "openai-completions", "apiKey": "test-key",
            "models": [{"id": "three"}]}}),
        ..Options::default()
    })
    .await;
    let session = Arc::clone(&h.session);
    let runtime = session.model_runtime().clone();
    let model_one = runtime.get_model("local", "tiny").unwrap();
    let model_two = runtime.get_model("local", "other").unwrap();
    let model_three = runtime.get_model("third", "three").unwrap();
    let scoped = |model: &pi_ai::Model| ScopedModel { model: model.clone(), thinking_level: None };

    session.set_scoped_models(vec![scoped(&model_two)]);
    assert_eq!(session.cycle_model(false, false).map(|result| result.model.id).as_deref(), Some("other"));
    assert_eq!(session.model().unwrap().id, "other");
    assert_eq!(session.cycle_model(false, false), None);
    assert_eq!(session.model().unwrap().id, "other");

    session.set_model(model_one.clone(), false).await.unwrap();
    session.set_scoped_models(vec![scoped(&model_two), scoped(&model_three)]);
    session.cycle_model(false, false);
    assert_eq!(session.model().unwrap().id, "other");

    session.set_model(model_one, false).await.unwrap();
    session.cycle_model(true, false);
    assert_eq!(session.model().unwrap().id, "three");
}

#[tokio::test]
async fn blocks_images_when_configured() {
    let h = harness(Options {
        responses: vec![FauxResponse::text("ok")],
        settings: json!({"images": {"blockImages": true}}),
        ..Options::default()
    })
    .await;
    let image = ContentBlock::Image { data: PNG.into(), mime_type: "image/png".into() };
    h.session.prompt("look", vec![image]).await.unwrap();
    let sent = h.requests()[0].messages.last().unwrap().clone();
    let Message::User(user) = sent else { panic!("user message") };
    let pi_ai::UserContent::Blocks(blocks) = &user.content else { panic!("blocks") };
    assert!(!blocks.iter().any(|block| matches!(block, ContentBlock::Image { .. })));
    assert!(text(&Message::User(user.clone())).contains("Image reading is disabled."));
    assert!(h.session.messages().iter().any(|message| matches!(message, Message::User(user)
        if matches!(&user.content, pi_ai::UserContent::Blocks(blocks) if blocks.len() > 1))));
}

#[tokio::test]
async fn names_the_requests_model_and_patches_only_that_section_after_a_model_switch() {
    let h = harness(Options {
        responses: vec![FauxResponse::text("first"), FauxResponse::text("second")],
        tiny: json!({"name": "One"}),
        ..Options::default()
    })
    .await;
    let session = Arc::clone(&h.session);
    session.prompt("one", Vec::new()).await.unwrap();
    let head = session.messages().into_iter().find_map(|message| match message {
        Message::System(system) => system.sections,
        _ => None,
    });
    assert_eq!(
        head.unwrap()["model"],
        "<model>\nYou are powered by the model One (id: tiny, provider: local).\n</model>"
    );
    let system = h.requests()[0].system_prompt.clone().unwrap();
    assert!(system.contains("You are powered by the model One (id: tiny, provider: local)."), "{system}");

    let other = session.model_runtime().get_model("local", "other").unwrap();
    session.set_model(other, false).await.unwrap();
    assert!(session.system_prompt().contains("You are powered by the model other (provider: local)."));
    session.prompt("two", Vec::new()).await.unwrap();
    let update = session.messages().into_iter().rev().find_map(|message| match message {
        Message::System(system) => system.sections,
        _ => None,
    });
    let expected = json!({"model": "<model>\nYou are powered by the model other (provider: local).\n</model>"});
    assert_eq!(serde_json::Value::Object(update.unwrap()), expected);
    let system = h.requests()[1].system_prompt.clone().unwrap();
    assert_eq!(system, session.system_prompt());
}

#[tokio::test]
async fn thinking_modes_add_their_prompt_section_and_cycling_skips_them() {
    use pi_ai::ThinkingLevel::{High, Off, Ultra};
    let h = harness(Options {
        responses: vec![FauxResponse::text("one"), FauxResponse::text("two")],
        tiny: json!({"thinkingLevelMap": {"ultra": "high"}}),
        ..Options::default()
    })
    .await;
    let session = Arc::clone(&h.session);
    assert_eq!(session.available_thinking_levels().last(), Some(&Ultra));
    session.set_thinking_level(Ultra, false);
    session.prompt("first", Vec::new()).await.unwrap();
    let system = h.requests()[0].system_prompt.clone().unwrap();
    assert!(system.contains("<thinking_mode>\nProactive multi-agent delegation is active"), "{system}");

    session.set_thinking_level(High, false);
    session.prompt("second", Vec::new()).await.unwrap();
    let system = h.requests()[1].system_prompt.clone().unwrap();
    assert!(!system.contains("thinking_mode"), "{system}");
    let patch = session.messages().into_iter().rev().find_map(|message| match message {
        Message::System(system) => system.sections,
        _ => None,
    });
    assert_eq!(patch.unwrap()["thinking_mode"], serde_json::Value::Null, "the transcript removes the section");

    session.set_thinking_level(Ultra, false);
    assert_eq!(session.cycle_thinking_level(false), Some(Off), "a mode cycles to the first effort");
    assert_eq!(session.cycle_thinking_level(false).map(|level| level.as_str()), Some("minimal"));
    session.set_thinking_level(High, false);
    assert_eq!(session.cycle_thinking_level(false), Some(Off), "cycling wraps before the mode");
}

/// Upstream #12119: `/copy` after Esc or a provider error.
#[tokio::test]
async fn the_last_assistant_text_skips_turns_that_ended_without_an_answer() {
    let responses = vec![
        FauxResponse::text("the answer"),
        FauxResponse::tool_call("t1", "read", json!({"path": "missing.txt"})),
        FauxResponse::Hang,
        FauxResponse::Error("400 Bad Request".into()),
        FauxResponse::Message { content: Vec::new(), stop: pi_ai::StopReason::Stop },
    ];
    let h = harness(Options { responses, ..Options::default() }).await;
    h.session.prompt("one", Vec::new()).await.unwrap();

    let session = h.session.clone();
    let hanging = tokio::spawn(async move { session.prompt("two", Vec::new()).await });
    wait_until(|| h.requests().len() == 3).await;
    h.session.abort().await;
    let _ = hanging.await.unwrap();
    assert_eq!(h.session.last_assistant_text().as_deref(), Some("the answer"));

    let _ = h.session.prompt("three", Vec::new()).await;
    assert_eq!(h.session.last_assistant_text().as_deref(), Some("the answer"));

    // A reply that ended normally stays the last one, even without text.
    h.session.prompt("four", Vec::new()).await.unwrap();
    assert_eq!(h.session.last_assistant_text(), None);
}
