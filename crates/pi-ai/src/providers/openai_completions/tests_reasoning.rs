//! Reasoning replay data, ported from upstream `openai-completions-reasoning-opaque` and
//! `openai-completions-reasoning` tests.

use serde_json::{Value, json};

use super::OpenAICompletions;
use super::reasoning_details::{
    ThinkingSignature, decode_thinking_signature, encode_thinking_signature, parse_legacy_encrypted_detail,
};
use super::test_support::{API, capture, chunk, done, finish, options, with_role};
use crate::providers::mock_server::{MockResponse, MockServer, collect, test_model};
use crate::registry::ApiProvider;
use crate::types::{AssistantMessage, ContentBlock, Context, Message, Model, StopReason, Tool};

fn model() -> Model {
    Model {
        id: "gemini-test".into(),
        name: "Gemini Test".into(),
        input: vec!["text".into()],
        ..test_model(API, "github-copilot", "https://api.individual.githubcopilot.com")
    }
}

fn read_tool() -> Tool {
    Tool::new(
        "read",
        "Read a file",
        json!({"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}),
    )
}

fn tool_call_chunk(index: u64, id: &str) -> String {
    let call = json!({"index": index, "id": id, "type": "function",
        "function": {"name": "read", "arguments": "{\"path\":\"README.md\"}"}});
    chunk(json!({"tool_calls": [call]}))
}

/// Streams `frames` from a mock server as upstream's first request does.
async fn run(frames: Vec<String>) -> AssistantMessage {
    let server = MockServer::start(MockResponse::Sse(frames)).await;
    let model = Model { base_url: server.base_url.clone(), ..model() };
    let context = Context { tools: vec![read_tool()], ..Context::default() };
    collect(OpenAICompletions.stream(&model, &context, options())).await.1
}

/// The assistant message of the next request that replays `message`.
async fn replay(message: AssistantMessage) -> Value {
    let context =
        Context { messages: vec![Message::Assistant(message)], tools: vec![read_tool()], ..Context::default() };
    let body = capture(&model(), &context, options()).await;
    with_role(&body, "assistant")[0].clone()
}

fn opaque_signature(field: &str, opaque: &str) -> String {
    json!({"field": field, "reasoning_opaque": opaque}).to_string()
}

// https://github.com/earendil-works/pi/issues/12418
#[tokio::test]
async fn replays_reasoning_opaque_with_the_reasoning_text_it_streamed_after() {
    let message = run(vec![
        chunk(json!({"role": "assistant", "reasoning_text": "Read the readme"})),
        chunk(json!({"reasoning_text": " first."})),
        chunk(json!({"role": "assistant", "reasoning_opaque": "opaque-1"})),
        tool_call_chunk(0, "call_1"),
        finish("tool_calls"),
        done(),
    ])
    .await;
    assert_eq!(
        message.content[0],
        ContentBlock::Thinking {
            thinking: "Read the readme first.".into(),
            thinking_signature: Some(opaque_signature("reasoning_text", "opaque-1")),
            redacted: false,
        }
    );
    let payload = replay(message).await;
    assert_eq!(payload["content"], Value::Null);
    assert_eq!(payload["reasoning_text"], "Read the readme first.");
    assert_eq!(payload["reasoning_opaque"], "opaque-1");
}

#[tokio::test]
async fn replays_the_latest_reasoning_opaque_with_the_concatenated_reasoning_text() {
    let message = run(vec![
        chunk(json!({"reasoning_text": "Read the readme."})),
        chunk(json!({"reasoning_opaque": "opaque-first"})),
        tool_call_chunk(0, "call_1"),
        chunk(json!({"reasoning_text": " Then the manifest."})),
        chunk(json!({"reasoning_opaque": "opaque-second"})),
        tool_call_chunk(1, "call_2"),
        finish("tool_calls"),
        done(),
    ])
    .await;
    let payload = replay(message).await;
    assert_eq!(payload["reasoning_text"], "Read the readme. Then the manifest.");
    assert_eq!(payload["reasoning_opaque"], "opaque-second");
}

#[tokio::test]
async fn replays_a_reasoning_opaque_that_arrived_without_reasoning_text() {
    let message = run(vec![
        chunk(json!({"content": "Checking.", "reasoning_opaque": "opaque-only"})),
        tool_call_chunk(0, "call_1"),
        finish("tool_calls"),
        done(),
    ])
    .await;
    let kinds: Vec<&str> = message
        .content
        .iter()
        .map(|block| match block {
            ContentBlock::Thinking { .. } => "thinking",
            ContentBlock::Text { .. } => "text",
            ContentBlock::ToolCall(_) => "toolCall",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["thinking", "text", "toolCall"]);
    let payload = replay(message).await;
    assert_eq!((&payload["content"], &payload["reasoning_opaque"]), (&json!("Checking."), &json!("opaque-only")));
    assert!(payload.get("reasoning_text").is_none());
}

#[tokio::test]
async fn reads_reasoning_text_and_reasoning_opaque_from_the_same_chunk() {
    let message = run(vec![
        chunk(json!({"reasoning_text": "Plan.", "reasoning_opaque": "opaque-1"})),
        tool_call_chunk(0, "call_1"),
        finish("tool_calls"),
        done(),
    ])
    .await;
    let payload = replay(message).await;
    assert_eq!((&payload["reasoning_text"], &payload["reasoning_opaque"]), (&json!("Plan."), &json!("opaque-1")));
}

#[tokio::test]
async fn replays_reasoning_details_instead_of_reasoning_opaque_when_a_stream_has_both() {
    let detail = json!({"type": "reasoning.encrypted", "id": "call_1", "data": "encrypted"});
    let message = run(vec![
        chunk(json!({"reasoning_text": "Plan.", "reasoning_details": [detail]})),
        chunk(json!({"reasoning_opaque": "opaque-1"})),
        tool_call_chunk(0, "call_1"),
        finish("tool_calls"),
        done(),
    ])
    .await;
    let payload = replay(message).await;
    assert_eq!(payload["reasoning_details"], json!([detail]));
    assert!(payload.get("reasoning_opaque").is_none());
    assert!(payload.get("reasoning_text").is_none());
}

#[tokio::test]
async fn keeps_reasoning_opaque_on_the_thinking_block_when_the_stream_fails() {
    let message =
        run(vec![chunk(json!({"reasoning_text": "Plan."})), chunk(json!({"reasoning_opaque": "opaque-1"})), done()])
            .await;
    assert_eq!(message.stop_reason, StopReason::Error);
    assert!(message.error_message.as_deref().unwrap().contains("Stream ended without finish_reason"));
    assert_eq!(
        message.content[0],
        ContentBlock::Thinking {
            thinking: "Plan.".into(),
            thinking_signature: Some(opaque_signature("reasoning_text", "opaque-1")),
            redacted: false,
        }
    );
}

#[tokio::test]
async fn does_not_replay_reasoning_opaque_to_another_model() {
    let message = run(vec![
        chunk(json!({"reasoning_text": "Plan."})),
        chunk(json!({"reasoning_opaque": "opaque-1"})),
        chunk(json!({"content": "Done."})),
        finish("stop"),
        done(),
    ])
    .await;
    let payload = replay(AssistantMessage { model: "other-model".into(), ..message }).await;
    assert_eq!(payload["content"], "Done.");
    assert!(payload.get("reasoning_opaque").is_none());
    assert!(payload.get("reasoning_text").is_none());
}

fn encrypted_detail() -> Value {
    json!({"type": "reasoning.encrypted", "id": "call_1", "data": "encrypted"})
}

#[test]
fn thinking_signatures_round_trip() {
    let signatures = [
        ThinkingSignature::Field("reasoning_content"),
        ThinkingSignature::Details(vec![encrypted_detail()]),
        ThinkingSignature::Opaque { field: Some("reasoning_text"), opaque: "opaque-1".into() },
        ThinkingSignature::Opaque { field: None, opaque: "opaque-1".into() },
    ];
    for signature in signatures {
        let encoded = encode_thinking_signature(&signature);
        assert_eq!(decode_thinking_signature(Some(&encoded)), Some(signature), "{encoded}");
    }
}

#[test]
fn reads_the_stored_thinking_signature_formats() {
    assert_eq!(decode_thinking_signature(Some("reasoning")), Some(ThinkingSignature::Field("reasoning")));
    let details = Value::Array(vec![encrypted_detail()]).to_string();
    assert_eq!(decode_thinking_signature(Some(&details)), Some(ThinkingSignature::Details(vec![encrypted_detail()])));
    assert_eq!(
        decode_thinking_signature(Some(r#"{"field":"reasoning_text","reasoning_opaque":"o"}"#)),
        Some(ThinkingSignature::Opaque { field: Some("reasoning_text"), opaque: "o".into() })
    );
}

#[test]
fn decodes_unknown_thinking_signatures_as_no_replay_data() {
    let signatures = [
        None,
        Some(""),
        Some("anthropic-signature"),
        Some("[]"),
        Some("[not json"),
        Some(r#"[{"type":"unknown"}]"#),
        Some(r#"{"reasoning_opaque":""}"#),
        Some(r#"{"field":"content","reasoning_opaque":"o"}"#),
        Some("{not json"),
    ];
    for signature in signatures {
        assert_eq!(decode_thinking_signature(signature), None, "{signature:?}");
    }
}

#[test]
fn reads_encrypted_details_stored_on_tool_calls_by_older_sessions() {
    let stored = encrypted_detail().to_string();
    assert_eq!(parse_legacy_encrypted_detail(Some(&stored)), Some(encrypted_detail()));
    let mut empty_id = encrypted_detail();
    empty_id["id"] = json!("");
    assert_eq!(parse_legacy_encrypted_detail(Some(&empty_id.to_string())), None);
    assert_eq!(parse_legacy_encrypted_detail(Some("google-thought-signature")), None);
}
