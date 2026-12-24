use std::collections::BTreeMap;

use serde_json::json;

use crate::providers::anthropic::AnthropicMessages;
use crate::providers::mock_server::{capture_payload, test_model};
use crate::providers::openai_responses::{ConvertOptions, convert_messages};
use crate::registry::{CacheRetention, StreamOptions};
use crate::types::{AssistantMessage, ContentBlock, Context, Message, Model, StopReason, ToolCall, ToolResultMessage};

fn result(id: &str, text: &str) -> Message {
    Message::ToolResult(ToolResultMessage {
        tool_call_id: id.into(),
        tool_name: "codemode".into(),
        content: vec![ContentBlock::text(text)],
        ..Default::default()
    })
}

fn history(model: &Model) -> Vec<Message> {
    let call = ToolCall {
        id: "call_a|ctc_a".into(),
        name: "codemode".into(),
        arguments: serde_json::from_value(json!({"input": "run()"})).unwrap(),
        ..Default::default()
    };
    vec![
        Message::user("run"),
        Message::Assistant(AssistantMessage {
            content: vec![ContentBlock::ToolCall(call)],
            api: model.api.clone(),
            provider: model.provider.clone(),
            model: model.id.clone(),
            stop_reason: StopReason::ToolUse,
            ..Default::default()
        }),
        result("call_a|ctc_a", "ok"),
        result("call_b|ctc_b", "orphan"),
        Message::user("continue"),
    ]
}

#[test]
fn responses_replays_only_the_matched_custom_tool_output() {
    let model = test_model("openai-responses", "openai", "http://127.0.0.1:9");
    let options = ConvertOptions {
        grammar_tool_input_properties: BTreeMap::from([("codemode".into(), "input".into())]),
        ..Default::default()
    };
    let input = convert_messages(&model, &history(&model), &options).unwrap();
    assert_eq!(input[1]["type"], "custom_tool_call");
    assert_eq!(input[1]["call_id"], "call_a");
    assert_eq!(input[2], json!({"type":"custom_tool_call_output","call_id":"call_a","output":"ok"}));
    assert_eq!(input[3]["role"], "user", "{input:?}");
    assert_eq!(input.len(), 4);
}

#[tokio::test]
async fn anthropic_replays_only_the_matched_normalized_result() {
    let source = test_model("openai-responses", "openai", "http://127.0.0.1:9");
    let target = test_model("anthropic-messages", "anthropic", "http://127.0.0.1:9");
    let context = Context { messages: history(&source), ..Default::default() };
    let options = StreamOptions {
        api_key: Some("sk-test".into()),
        cache_retention: Some(CacheRetention::None),
        ..Default::default()
    };
    let payload = capture_payload(&AnthropicMessages, &target, &context, options).await;
    let messages = &payload["messages"];
    assert_eq!(messages[1]["content"][0]["id"], "call_a_ctc_a");
    assert_eq!(
        messages[2]["content"],
        json!([
            {"type":"tool_result","tool_use_id":"call_a_ctc_a","content":"ok","is_error":false}
        ])
    );
    assert_eq!(messages[3]["content"], "continue");
}

#[test]
fn results_match_original_ids_once_per_turn() {
    let source = test_model("openai-responses", "openai", "http://127.0.0.1:9");
    let mut messages = history(&source);
    messages.insert(2, result("call_a_ctc_a", "collision"));
    messages.insert(4, result("call_a|ctc_a", "duplicate"));
    messages.push(result("call_a|ctc_a", "late"));
    let replay = super::transform_messages(&messages, &Model::default(), &|id, _| id.replace('|', "_"));
    let Message::ToolResult(matched) = &replay[2] else { panic!("expected result") };
    assert_eq!(matched.content, [ContentBlock::text("ok")]);
    assert_eq!(matched.tool_call_id, "call_a_ctc_a");
    assert_eq!(replay.len(), 4);
}
