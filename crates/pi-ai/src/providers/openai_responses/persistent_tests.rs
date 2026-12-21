use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::super::{Compat, OpenAIResponses, build_body as responses_body};
use crate::models::builtin_models;
use crate::providers::mock_server::{MockResponse, MockServer, cancel_after_first_text, collect, frame};
use crate::registry::{ApiProvider, StreamOptions};
use crate::types::{
    AssistantMessage, ContentBlock, Context, Message, Model, StopReason, ThinkingLevel, Tool, ToolCall,
    ToolResultMessage, UserContent, UserMessage,
};
use crate::usage::iso_from_unix;

const HOUR_MS: i64 = 3_600_000;
const START_MS: i64 = 1_798_000_000_000;

fn catalog(provider: &str) -> Model {
    builtin_models().iter().find(|model| model.provider == provider && model.id == "gpt-6.3-astra").cloned().unwrap()
}

fn persistent(api_key: &str) -> StreamOptions {
    StreamOptions {
        api_key: Some(api_key.into()),
        reasoning: Some(ThinkingLevel::Persistent),
        ..StreamOptions::default()
    }
}

fn user(at: i64) -> Message {
    Message::User(UserMessage { content: UserContent::Text("Fix the build".into()), timestamp: at })
}

fn call(model: &Model, extra: Vec<ContentBlock>) -> Message {
    let mut content = extra;
    content.push(ContentBlock::ToolCall(ToolCall {
        id: "call_1|fc_1".into(),
        name: "bash".into(),
        arguments: serde_json::from_value(json!({"command": "make"})).unwrap(),
        ..ToolCall::default()
    }));
    Message::Assistant(AssistantMessage {
        content,
        api: model.api.clone(),
        provider: model.provider.clone(),
        model: model.id.clone(),
        stop_reason: StopReason::ToolUse,
        ..AssistantMessage::default()
    })
}

fn result(at: i64) -> Message {
    Message::ToolResult(ToolResultMessage {
        tool_call_id: "call_1|fc_1".into(),
        tool_name: "bash".into(),
        content: vec![ContentBlock::text("ok")],
        details: None,
        usage: None,
        nested_calls: None,
        is_error: false,
        timestamp: at,
        duration_ms: None,
    })
}

fn timing(item: Value) -> ContentBlock {
    ContentBlock::Thinking {
        thinking: super::timing_item_text(&item),
        thinking_signature: Some(item.to_string()),
        redacted: false,
    }
}

fn body(model: &Model, messages: &[Message], options: &StreamOptions) -> Value {
    responses_body(model, messages, options, &Compat::resolve(model), &BTreeMap::new()).unwrap()
}

fn iso(ms: i64) -> String {
    iso_from_unix(ms / 1000)
}

fn bash_tool() -> Tool {
    Tool::new("bash", "Run a command", json!({"type": "object", "properties": {"command": {"type": "string"}}}))
}

#[test]
fn an_api_key_sends_the_hosted_deadline_with_the_clock_in_the_background() {
    let model = catalog("openai");
    let system = crate::transcript::create_initial_system_message(Some("prompt"), &[bash_tool()]).unwrap();
    let messages = [Message::System(system), user(START_MS)];
    let request = body(&model, &messages, &persistent("sk-test"));
    assert_eq!(request["reasoning"], json!({"experimental": {"persistent": {"deadline": "24h"}}, "summary": "auto"}));
    assert_eq!(request["background"], true);
    assert_eq!(request["include"], json!(["reasoning.encrypted_content"]));
    // Astra declares function tools in the input, so the hosted clock is the only top-level tool.
    assert_eq!(request["tools"], json!([{"type": "clock"}]));
    let input = request["input"].as_array().unwrap();
    assert_eq!(input[0]["type"], "additional_tools");
    assert_eq!(input[0]["tools"][0]["name"], "bash");
    assert!(input.iter().all(|item| item["type"] != "configuration_update"), "no effort to carry: {input:?}");
}

#[test]
fn sign_in_with_chatgpt_sends_codex_disabled_effort_and_the_deadline() {
    let model = catalog("openai");
    let request = body(&model, &[user(START_MS)], &persistent("chatgpt-oauth-token"));
    assert_eq!(request["reasoning"], json!({"effort": "disabled", "summary": "auto"}));
    assert!(request.get("background").is_none() && request.get("tools").is_none());
    let input = request["input"].as_array().unwrap();
    assert_eq!(input[0]["role"], "user");
    let budget = input[1]["content"].as_str().unwrap();
    assert_eq!(input[1]["role"], "developer");
    assert!(budget.starts_with("# Instructions\n\nBe extremely persistent."), "{budget}");
    assert!(budget.ends_with(&format!("The task deadline is {}.", iso(START_MS + 24 * HOUR_MS))), "{budget}");
}

#[test]
fn hosted_deadline_renews_with_a_configuration_update_after_half_its_window() {
    let model = catalog("openai");
    let deadline = START_MS + 24 * HOUR_MS;
    let activated =
        timing(json!({"type": "reasoning_deadline", "id": "rd_1", "deadline": iso(deadline), "reason": "activated"}));
    let renewal =
        json!({"type": "configuration_update", "reasoning": {"experimental": {"persistent": {"deadline": "24h"}}}});
    let transcript = |at: i64| [user(START_MS), call(&model, vec![activated.clone()]), result(at)];
    let input = |at: i64| body(&model, &transcript(at), &persistent("sk-test"))["input"].as_array().unwrap().clone();
    assert!(!input(START_MS + 11 * HOUR_MS).contains(&renewal));
    let renewed = input(START_MS + 12 * HOUR_MS);
    assert_eq!(renewed.last().unwrap(), &renewal);
    let replayed = renewed.iter().find(|item| item["type"] == "reasoning_deadline").unwrap();
    assert_eq!(replayed["deadline"], iso(deadline));
}

fn event(data: Value) -> String {
    frame(Some(data["type"].as_str().unwrap()), &data)
}

fn server_model(base_url: &str) -> Model {
    Model { base_url: base_url.into(), ..catalog("openai") }
}

fn context() -> Context {
    Context { messages: vec![Message::user("hi")], ..Context::default() }
}

#[tokio::test]
async fn timing_items_become_signed_thinking_blocks_that_replay_in_order() {
    let deadline =
        json!({"type": "reasoning_deadline", "id": "rd_1", "deadline": "2026-12-08T14:00:00Z", "reason": "activated"});
    let clock = json!({"type": "clock_call", "id": "cc_1", "call_id": "call_9"});
    let clock_output =
        json!({"type": "clock_call_output", "id": "cco_1", "call_id": "call_9", "output": "2026-12-07T14:20:00Z"});
    let message = json!({"type": "message", "id": "msg_1", "content": [{"type": "output_text", "text": "Done"}]});
    let mut frames = Vec::new();
    for (index, item) in [&deadline, &clock, &clock_output].into_iter().enumerate() {
        frames.push(event(json!({"type": "response.output_item.added", "output_index": index, "item": item})));
        frames.push(event(json!({"type": "response.output_item.done", "output_index": index, "item": item})));
    }
    frames.push(event(json!({"type": "response.output_item.added", "output_index": 3, "item": message})));
    frames.push(event(json!({"type": "response.output_item.done", "output_index": 3, "item": message})));
    frames.push(event(
        json!({"type": "response.completed", "response": {"id": "resp_1", "status": "completed", "output": []}}),
    ));
    let mut server = MockServer::start(MockResponse::Sse(frames)).await;
    let model = server_model(&server.base_url);
    let options = StreamOptions { api_key: Some("sk-test".into()), ..StreamOptions::default() };
    let (_, reply) = collect(OpenAIResponses.stream(&model, &context(), options)).await;
    server.request().await;
    assert_eq!(reply.stop_reason, StopReason::Stop, "{:?}", reply.error_message);
    let shown: Vec<&str> = reply
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Thinking { thinking, .. } => Some(thinking.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        shown,
        ["Deadline 2026-12-08T14:00:00Z (activated)", "Checking the clock", "Clock 2026-12-07T14:20:00Z"]
    );

    let request =
        body(&model, &[Message::user("hi"), Message::Assistant(reply), Message::user("more")], &persistent("sk-test"));
    let input = request["input"].as_array().unwrap();
    let replayed: Vec<&Value> =
        input.iter().filter(|item| item["type"].as_str().is_some_and(super::is_timing_item)).collect();
    assert_eq!(replayed, [&deadline, &clock, &clock_output]);
}

#[tokio::test]
async fn deadline_exceeded_says_how_to_continue() {
    let incomplete = json!({"type": "response.incomplete", "response": {"id": "resp_1", "status": "incomplete",
        "incomplete_details": {"reason": "reasoning_deadline_exceeded"}, "output": []}});
    let mut server = MockServer::start(MockResponse::Sse(vec![event(incomplete)])).await;
    let model = server_model(&server.base_url);
    let (_, reply) = collect(OpenAIResponses.stream(&model, &context(), persistent("sk-test"))).await;
    server.request().await;
    assert_eq!(reply.stop_reason, StopReason::Error);
    assert!(reply.error_message.unwrap().contains("24-hour deadline"));
}

fn text_frames(sequence: &mut u64, frames: Vec<Value>) -> Vec<String> {
    frames
        .into_iter()
        .map(|mut data| {
            if data["type"] != "keepalive" {
                data["sequence_number"] = json!(*sequence);
                *sequence += 1;
            }
            event(data)
        })
        .collect()
}

#[tokio::test]
async fn a_background_stream_resumes_after_the_connection_drops() {
    let message = json!({"type": "message", "id": "msg_1", "content": []});
    let done = json!({"type": "message", "id": "msg_1", "content": [{"type": "output_text", "text": "Hello"}]});
    let mut sequence = 0;
    let first = text_frames(
        &mut sequence,
        vec![
            json!({"type": "response.created", "response": {"id": "resp_1", "status": "queued", "background": true}}),
            json!({"type": "response.output_item.added", "output_index": 0, "item": message}),
            json!({"type": "response.output_text.delta", "output_index": 0, "delta": "Hel"}),
            json!({"type": "keepalive", "sequence_number": 99}),
        ],
    );
    let rest = text_frames(
        &mut sequence,
        vec![
            json!({"type": "response.output_text.delta", "output_index": 0, "delta": "lo"}),
            json!({"type": "response.output_item.done", "output_index": 0, "item": done}),
            json!({"type": "response.completed", "response": {"id": "resp_1", "status": "completed", "output": []}}),
        ],
    );
    let server = MockServer::routed(move |request| {
        if request.path == "/responses" { MockResponse::Sse(first.clone()) } else { MockResponse::Sse(rest.clone()) }
    })
    .await;
    let model = server_model(&server.base_url);
    let (_, reply) = collect(OpenAIResponses.stream(&model, &context(), persistent("sk-test"))).await;
    assert_eq!(reply.stop_reason, StopReason::Stop, "{:?}", reply.error_message);
    assert_eq!(reply.content.last().and_then(ContentBlock::as_text), Some("Hello"));
    assert_eq!(reply.thinking_level, Some(ThinkingLevel::Persistent), "later requests find the persistent turn");
    let paths: Vec<String> = server.requests().into_iter().map(|request| request.path).collect();
    assert_eq!(paths, ["/responses", "/responses/resp_1?stream=true&starting_after=2"]);
    let requests = server.requests();
    assert_eq!(requests[1].headers["authorization"], "Bearer sk-test");
}

#[tokio::test]
async fn aborting_a_background_stream_cancels_the_response() {
    let message = json!({"type": "message", "id": "msg_1", "content": []});
    let frames = text_frames(
        &mut 0,
        vec![
            json!({"type": "response.created", "response": {"id": "resp_1", "status": "queued", "background": true}}),
            json!({"type": "response.output_item.added", "output_index": 0, "item": message}),
            json!({"type": "response.output_text.delta", "output_index": 0, "delta": "Hel"}),
        ],
    );
    let mut server = MockServer::routed(move |request| {
        if request.path == "/responses" {
            MockResponse::SseThenHang(frames.clone())
        } else {
            MockResponse::json(&json!({}))
        }
    })
    .await;
    let model = server_model(&server.base_url);
    let options = persistent("sk-test");
    let cancel = options.cancel.clone();
    let reply = cancel_after_first_text(OpenAIResponses.stream(&model, &context(), options), cancel).await;
    assert_eq!(reply.stop_reason, StopReason::Aborted);
    assert_eq!(server.request().await.path, "/responses");
    assert_eq!(server.request().await.path, "/responses/resp_1/cancel");
}

#[test]
fn response_urls_keep_the_azure_query() {
    use super::super::background::{cancel_url, resume_url};
    let azure = "https://x.openai.azure.com/openai/v1/responses?api-version=preview";
    assert_eq!(
        resume_url(azure, "resp_1", Some(7)),
        "https://x.openai.azure.com/openai/v1/responses/resp_1?api-version=preview&stream=true&starting_after=7"
    );
    assert_eq!(
        cancel_url(azure, "resp_1"),
        "https://x.openai.azure.com/openai/v1/responses/resp_1/cancel?api-version=preview"
    );
    assert_eq!(
        resume_url("https://api.openai.com/v1/responses", "r", None),
        "https://api.openai.com/v1/responses/r?stream=true"
    );
}

#[test]
fn timing_items_replay_only_to_hosted_persistent_requests() {
    let model = catalog("openai");
    let deadline =
        json!({"type": "reasoning_deadline", "id": "rd_1", "deadline": iso(START_MS), "reason": "activated"});
    let messages = [user(START_MS), call(&model, vec![timing(deadline.clone())]), result(START_MS + 1)];
    let replayed =
        |options: &StreamOptions| body(&model, &messages, options)["input"].as_array().unwrap().contains(&deadline);
    assert!(replayed(&persistent("sk-test")));
    let high = StreamOptions { reasoning: Some(ThinkingLevel::High), ..persistent("sk-test") };
    assert!(!replayed(&high), "without the hosted clock the items would point at an undeclared tool");
    assert!(!replayed(&persistent("chatgpt-oauth-token")));
}

#[tokio::test]
async fn a_cut_frame_resumes_and_a_failed_stream_cancels_the_response() {
    let message = json!({"type": "message", "id": "msg_1", "content": []});
    let done = json!({"type": "message", "id": "msg_1", "content": [{"type": "output_text", "text": "Hello"}]});
    let mut sequence = 0;
    let mut first = text_frames(
        &mut sequence,
        vec![
            json!({"type": "response.created", "response": {"id": "resp_1", "status": "queued"}}),
            json!({"type": "response.output_item.added", "output_index": 0, "item": message}),
        ],
    );
    first.push("event: response.output_text.delta\ndata: {\"type\":\"response.out".into());
    let rest = text_frames(
        &mut sequence,
        vec![
            json!({"type": "response.output_text.delta", "output_index": 0, "delta": "Hello"}),
            json!({"type": "response.output_item.done", "output_index": 0, "item": done}),
            json!({"type": "response.completed", "response": {"id": "resp_1", "status": "completed", "output": []}}),
        ],
    );
    let server = MockServer::routed(move |request| {
        if request.path == "/responses" { MockResponse::Sse(first.clone()) } else { MockResponse::Sse(rest.clone()) }
    })
    .await;
    let model = server_model(&server.base_url);
    let (_, reply) = collect(OpenAIResponses.stream(&model, &context(), persistent("sk-test"))).await;
    assert_eq!(reply.stop_reason, StopReason::Stop, "{:?}", reply.error_message);
    let paths: Vec<String> = server.requests().into_iter().map(|request| request.path).collect();
    assert_eq!(paths, ["/responses", "/responses/resp_1?stream=true&starting_after=1"]);

    let failing = text_frames(
        &mut 0,
        vec![
            json!({"type": "response.created", "response": {"id": "resp_2", "status": "queued"}}),
            json!({"type": "error", "code": "server_error", "message": "boom"}),
        ],
    );
    let server = MockServer::routed(move |request| {
        if request.path == "/responses" { MockResponse::Sse(failing.clone()) } else { MockResponse::json(&json!({})) }
    })
    .await;
    let model = server_model(&server.base_url);
    let (_, reply) = collect(OpenAIResponses.stream(&model, &context(), persistent("sk-test"))).await;
    assert_eq!(reply.stop_reason, StopReason::Error);
    let paths: Vec<String> = server.requests().into_iter().map(|request| request.path).collect();
    assert_eq!(paths, ["/responses", "/responses/resp_2/cancel"], "a failed background response is cancelled");
}

#[tokio::test]
async fn an_abort_before_the_response_headers_still_cancels_the_response() {
    let frames = text_frames(
        &mut 0,
        vec![json!({"type": "response.created", "response": {"id": "resp_3", "status": "queued"}})],
    );
    let delayed =
        MockResponse::Delayed(std::time::Duration::from_millis(500), Box::new(MockResponse::SseThenHang(frames)));
    let mut server =
        MockServer::routed(
            move |request| {
                if request.path == "/responses" { delayed.clone() } else { MockResponse::json(&json!({})) }
            },
        )
        .await;
    let model = server_model(&server.base_url);
    let options = persistent("sk-test");
    let cancel = options.cancel.clone();
    let stream = OpenAIResponses.stream(&model, &context(), options);
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        cancel.cancel();
    });
    let (_, reply) = collect(stream).await;
    assert_eq!(reply.stop_reason, StopReason::Aborted);
    assert_eq!(server.request().await.path, "/responses");
    assert_eq!(
        server.request().await.path,
        "/responses/resp_3/cancel",
        "the response the server accepted is cancelled"
    );
    crate::settle_background_responses(std::time::Duration::from_secs(1)).await;
}

#[test]
fn a_chatgpt_token_on_an_aliased_openai_provider_takes_the_harness_wire() {
    let model =
        Model { provider: "openai-work".into(), base_url: "https://api.openai.com/v1/".into(), ..catalog("openai") };
    let request = body(&model, &[user(START_MS)], &persistent("chatgpt-oauth-token"));
    assert_eq!(request["reasoning"], json!({"effort": "disabled", "summary": "auto"}));
    assert!(request.get("tools").is_none() && request.get("background").is_none());
    let hosted = body(&model, &[user(START_MS)], &persistent("sk-test"));
    assert_eq!(hosted["background"], true);
}
