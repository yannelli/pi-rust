//! History normalization before conversion, ported from upstream `api/transform-messages.ts`:
//! downgrade unsupported images, drop foreign thinking, normalize foreign tool call
//! ids, drop failed turns and unmatched results, and close calls missing a result.

use std::borrow::Cow;

use crate::types::{
    AssistantMessage, ContentBlock, Message, Model, StopReason, ToolCall, ToolResultMessage, UserContent, now_ms,
};

const USER_IMAGE_PLACEHOLDER: &str = "(image omitted: model does not support images)";
const TOOL_IMAGE_PLACEHOLDER: &str = "(tool image omitted: model does not support images)";
const ERROR_TOOL_IMAGE_PLACEHOLDER: &str = "(image attached after the tool results)";

/// An error tool result split into text-only content and the images to send after all tool results.
pub(crate) struct SplitErrorToolResult {
    pub content: Vec<ContentBlock>,
    /// Names the tool call; goes before `images`.
    pub caption: String,
    pub images: Vec<ContentBlock>,
}

/// Split the images out of an error tool result, for APIs that reject images in error results
/// (Anthropic, and Claude on Bedrock). `None` when the result needs no split.
pub(crate) fn split_error_tool_result_images(result: &ToolResultMessage) -> Option<SplitErrorToolResult> {
    if !result.is_error {
        return None;
    }
    let images: Vec<ContentBlock> =
        result.content.iter().filter(|block| matches!(block, ContentBlock::Image { .. })).cloned().collect();
    if images.is_empty() {
        return None;
    }
    Some(SplitErrorToolResult {
        content: replace_images(&result.content, ERROR_TOOL_IMAGE_PLACEHOLDER),
        caption: format!("Images from the error result of tool call {} ({}):", result.tool_call_id, result.tool_name),
        images,
    })
}

fn replace_images(content: &[ContentBlock], placeholder: &str) -> Vec<ContentBlock> {
    let mut result = Vec::new();
    let mut previous_was_placeholder = false;
    for block in content {
        if matches!(block, ContentBlock::Image { .. }) {
            if !previous_was_placeholder {
                result.push(ContentBlock::text(placeholder));
            }
            previous_was_placeholder = true;
            continue;
        }
        previous_was_placeholder = block.as_text() == Some(placeholder);
        result.push(block.clone());
    }
    result
}

/// Borrow the common same-model transcript. Only take the fast path for tool calls
/// immediately followed by their matching results, with no intervening system updates.
pub(crate) fn transformed_messages<'a>(
    messages: &'a [Message],
    model: &Model,
    normalize_id: &dyn Fn(&str, &AssistantMessage) -> String,
) -> Cow<'a, [Message]> {
    if already_transformed(messages, model) {
        Cow::Borrowed(messages)
    } else {
        Cow::Owned(transform_messages(messages, model, normalize_id))
    }
}

fn already_transformed(messages: &[Message], model: &Model) -> bool {
    let images = model.supports_images();
    let needs_images =
        |blocks: &[ContentBlock]| !images && blocks.iter().any(|b| matches!(b, ContentBlock::Image { .. }));
    let mut iter = messages.iter();
    while let Some(message) = iter.next() {
        match message {
            Message::Custom(_) => return false,
            Message::System(_) => {}
            Message::User(user) => {
                if let UserContent::Blocks(blocks) = &user.content
                    && needs_images(blocks)
                {
                    return false;
                }
            }
            // Matching results were already consumed with their assistant turn.
            Message::ToolResult(_) => return false,
            Message::Assistant(assistant) => {
                if assistant.provider != model.provider
                    || assistant.api != model.api
                    || assistant.model != model.id
                    || matches!(assistant.stop_reason, StopReason::Aborted | StopReason::Error)
                {
                    return false;
                }
                for block in &assistant.content {
                    match block {
                        ContentBlock::Thinking { .. } => return false,
                        ContentBlock::ToolCall(call) => {
                            let Some(Message::ToolResult(result)) = iter.next() else { return false };
                            if result.tool_call_id != call.id || needs_images(&result.content) {
                                return false;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    true
}

/// Prepare history for `model`. System messages pass through; one that arrives while tool
/// calls wait for results moves after those results. App-defined messages are dropped.
pub(crate) fn transform_messages(
    messages: &[Message],
    model: &Model,
    normalize_id: &dyn Fn(&str, &AssistantMessage) -> String,
) -> Vec<Message> {
    let images = model.supports_images();
    let mut pending: Vec<(&ToolCall, String)> = Vec::new();
    let mut held = Vec::new();
    let mut transformed = Vec::with_capacity(messages.len());
    for message in messages {
        match message {
            Message::Custom(_) => {}
            Message::System(_) if !pending.is_empty() => held.push(message.clone()),
            Message::System(_) => transformed.push(message.clone()),
            Message::User(user) => {
                flush_pending(&mut pending, &mut held, &mut transformed);
                let mut user = user.clone();
                if let (false, UserContent::Blocks(blocks)) = (images, &user.content) {
                    user.content = UserContent::Blocks(replace_images(blocks, USER_IMAGE_PLACEHOLDER));
                }
                transformed.push(Message::User(user));
            }
            Message::ToolResult(result) => {
                // Normalization can turn distinct source IDs into the same wire ID.
                let Some(index) = pending.iter().position(|(call, _)| call.id == result.tool_call_id) else {
                    continue;
                };
                let (_, id) = pending.remove(index);
                let mut result = result.clone();
                result.tool_call_id = id;
                if !images {
                    result.content = replace_images(&result.content, TOOL_IMAGE_PLACEHOLDER);
                }
                transformed.push(Message::ToolResult(result));
            }
            Message::Assistant(assistant) => {
                flush_pending(&mut pending, &mut held, &mut transformed);
                if matches!(assistant.stop_reason, StopReason::Error | StopReason::Aborted) {
                    continue;
                }
                let same_model =
                    assistant.provider == model.provider && assistant.api == model.api && assistant.model == model.id;
                let mut converted = assistant.clone();
                converted.content = assistant
                    .content
                    .iter()
                    .filter_map(|block| transform_block(block, assistant, same_model, normalize_id, &mut pending))
                    .collect();
                transformed.push(Message::Assistant(converted));
            }
        }
    }
    flush_pending(&mut pending, &mut held, &mut transformed);
    transformed
}

fn flush_pending(pending: &mut Vec<(&ToolCall, String)>, held: &mut Vec<Message>, messages: &mut Vec<Message>) {
    messages.extend(pending.drain(..).map(|(call, id)| missing_result(id, call.name.clone())));
    messages.append(held);
}

fn transform_block<'a>(
    block: &'a ContentBlock,
    source: &AssistantMessage,
    same_model: bool,
    normalize_id: &dyn Fn(&str, &AssistantMessage) -> String,
    pending: &mut Vec<(&'a ToolCall, String)>,
) -> Option<ContentBlock> {
    match block {
        ContentBlock::Thinking { thinking, thinking_signature, redacted } => {
            // Another model's thinking would read as part of its visible reply, and its signatures are invalid here.
            if !same_model {
                return None;
            }
            let signed = thinking_signature.as_deref().is_some_and(|signature| !signature.is_empty());
            if *redacted || signed {
                return Some(block.clone());
            }
            (!thinking.trim().is_empty()).then(|| block.clone())
        }
        ContentBlock::Text { text, .. } if !same_model => Some(ContentBlock::text(text.clone())),
        ContentBlock::ToolCall(call) => {
            let mut converted = call.clone();
            if !same_model {
                converted.thought_signature = None;
                converted.id = normalize_id(&call.id, source);
            }
            pending.push((call, converted.id.clone()));
            Some(ContentBlock::ToolCall(converted))
        }
        _ => Some(block.clone()),
    }
}

fn missing_result(id: String, name: String) -> Message {
    Message::ToolResult(ToolResultMessage {
        tool_call_id: id,
        tool_name: name,
        content: vec![ContentBlock::text("No result provided")],
        details: None,
        usage: None,
        nested_calls: None,
        is_error: true,
        timestamp: now_ms(),
        duration_ms: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{SystemMessage, ToolCall};

    fn assistant(stop_reason: StopReason, id: &str) -> Message {
        Message::Assistant(AssistantMessage {
            content: vec![ContentBlock::ToolCall(ToolCall {
                id: id.into(),
                name: "read".into(),
                ..Default::default()
            })],
            api: "other".into(),
            provider: "other".into(),
            model: "x".into(),
            stop_reason,
            ..Default::default()
        })
    }

    fn system(text: &str) -> Message {
        Message::System(SystemMessage {
            content: UserContent::Text(text.into()),
            sections: None,
            tools_added: None,
            tools_removed: None,
            timestamp: 1,
        })
    }

    #[test]
    fn borrows_complete_transcripts_but_still_repairs_history() {
        let model = Model { provider: "other".into(), api: "other".into(), id: "x".into(), ..Default::default() };
        let normalize = |id: &str, _: &AssistantMessage| id.to_string();
        let mut messages = vec![
            system("lead"),
            assistant(StopReason::ToolUse, "c"),
            Message::ToolResult(ToolResultMessage {
                tool_call_id: "c".into(),
                content: vec![ContentBlock::text("ok")],
                ..Default::default()
            }),
        ];
        assert!(matches!(transformed_messages(&messages, &model, &normalize), Cow::Borrowed(_)));
        assert_eq!(
            &*transformed_messages(&messages, &model, &normalize),
            transform_messages(&messages, &model, &normalize)
        );
        messages.insert(2, system("held"));
        assert!(matches!(transformed_messages(&messages, &model, &normalize), Cow::Owned(_)));
        assert_eq!(
            &*transformed_messages(&messages, &model, &normalize),
            transform_messages(&messages, &model, &normalize)
        );
        messages.truncate(2);
        assert!(matches!(transformed_messages(&messages, &model, &normalize), Cow::Owned(_)));
        messages[1] = Message::ToolResult(ToolResultMessage {
            content: vec![ContentBlock::Image { data: "a".into(), mime_type: "image/png".into() }],
            ..Default::default()
        });
        assert!(matches!(transformed_messages(&messages, &model, &normalize), Cow::Owned(_)));
    }

    /// Every transcript of up to 4 messages built from these shapes: the fast path may only
    /// borrow a history that `transform_messages` would return unchanged.
    #[test]
    fn borrowed_transcripts_always_match_the_full_transform() {
        fn reply(content: Vec<ContentBlock>, model: &str, stop_reason: StopReason) -> Message {
            Message::Assistant(AssistantMessage {
                content,
                api: "api".into(),
                provider: "provider".into(),
                model: model.into(),
                stop_reason,
                ..Default::default()
            })
        }
        fn call(id: &str) -> ContentBlock {
            ContentBlock::ToolCall(ToolCall {
                id: id.into(),
                name: "read".into(),
                thought_signature: Some("sig".into()),
                ..Default::default()
            })
        }
        fn result(id: &str, content: ContentBlock) -> Message {
            Message::ToolResult(ToolResultMessage {
                tool_call_id: id.into(),
                content: vec![content],
                ..Default::default()
            })
        }
        let image = || ContentBlock::Image { data: "a".into(), mime_type: "image/png".into() };
        let thinking = |text: &str, signature: Option<&str>| ContentBlock::Thinking {
            thinking: text.into(),
            thinking_signature: signature.map(Into::into),
            redacted: false,
        };
        let shapes = [
            Message::user("hi"),
            Message::User(crate::types::UserMessage {
                content: UserContent::Blocks(vec![ContentBlock::text("look"), image()]),
                timestamp: 1,
            }),
            system("update"),
            reply(vec![ContentBlock::text("done")], "m", StopReason::Stop),
            reply(vec![call("c1")], "m", StopReason::ToolUse),
            reply(vec![call("c1"), call("c2")], "m", StopReason::ToolUse),
            reply(vec![ContentBlock::text("partial"), call("c1")], "m", StopReason::Length),
            result("c1", ContentBlock::text("ok")),
            result("c2", ContentBlock::text("ok")),
            result("c1", image()),
            result("orphan", ContentBlock::text("ok")),
            result("c1|x", ContentBlock::text("ok")),
            reply(vec![thinking("plan", Some("sig")), call("c1")], "m", StopReason::ToolUse),
            reply(vec![thinking(" ", None), ContentBlock::text("done")], "m", StopReason::Stop),
            reply(vec![ContentBlock::text("done"), call("c1|x")], "other", StopReason::ToolUse),
            reply(vec![call("c1")], "m", StopReason::Aborted),
            reply(vec![ContentBlock::text("oops")], "m", StopReason::Error),
            Message::Custom(crate::types::CustomMessage::new("bashExecution", Default::default())),
        ];
        let normalize = |id: &str, _: &AssistantMessage| id.replace('|', "_");
        for (input, expected_borrowed) in [(vec![], 200), (vec!["text".to_string(), "image".to_string()], 603)] {
            let model =
                Model { provider: "provider".into(), api: "api".into(), id: "m".into(), input, ..Default::default() };
            let (mut borrowed, mut owned) = (0, 0);
            let mut indices = Vec::new();
            loop {
                let messages: Vec<Message> = indices.iter().map(|&i: &usize| shapes[i].clone()).collect();
                if let Cow::Borrowed(history) = transformed_messages(&messages, &model, &normalize) {
                    assert_eq!(history, transform_messages(&messages, &model, &normalize), "{messages:#?}");
                    borrowed += 1;
                } else {
                    owned += 1;
                }
                // Next sequence in shortlex order; stop after the last one of length 4.
                let mut position = indices.len();
                loop {
                    if position == 0 {
                        indices.insert(0, 0);
                        break;
                    }
                    position -= 1;
                    indices[position] += 1;
                    if indices[position] < shapes.len() {
                        break;
                    }
                    indices[position] = 0;
                }
                if indices.len() > 4 {
                    break;
                }
            }
            // Count only standalone messages and complete call/result groups of up to four messages.
            assert_eq!(borrowed, expected_borrowed);
            assert_eq!(borrowed + owned, 111_151);
        }
    }

    #[test]
    fn adds_missing_tool_results_and_drops_failed_turns() {
        let model = crate::providers::faux::FauxProvider::model();
        let messages =
            vec![assistant(StopReason::Aborted, "a|1"), assistant(StopReason::ToolUse, "b|2"), Message::user("next")];
        let normalize = |id: &str, _: &AssistantMessage| id.replace('|', "_");
        let result = transform_messages(&messages, &model, &normalize);
        assert_eq!(result.len(), 3);
        let Message::ToolResult(synthetic) = &result[1] else { panic!("expected tool result") };
        assert_eq!(synthetic.tool_call_id, "b_2");
        assert!(synthetic.is_error);
    }

    #[test]
    fn system_messages_wait_for_pending_tool_results() {
        let model = crate::providers::faux::FauxProvider::model();
        let messages = vec![
            system("lead"),
            assistant(StopReason::ToolUse, "c1"),
            system("update"),
            Message::ToolResult(ToolResultMessage { tool_call_id: "c1".into(), ..Default::default() }),
            Message::user("next"),
        ];
        let roles: Vec<String> = transform_messages(&messages, &model, &|id, _| id.to_string())
            .iter()
            .map(|message| message.role().to_string())
            .collect();
        assert_eq!(roles, ["system", "assistant", "toolResult", "system", "user"]);
    }
}

#[cfg(test)]
mod replay_tests;
