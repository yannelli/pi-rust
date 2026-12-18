//! Assistant event protocol and the builder that providers use to emit it.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context as TaskContext, Poll, ready};
use std::time::Instant;

use futures::Stream;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::streaming_json::{StreamingJsonParser, ToolCallArgumentsStream};
use crate::types::{AssistantMessage, ContentBlock, DeferredHandle, JsonObject, Model, StopReason, ToolCall};

/// Streaming events. A stream emits `Start` first and ends with exactly one
/// `Done` or `Error`; setup failures may emit `Error` without `Start`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum AssistantMessageEvent {
    Start { partial: AssistantMessage },
    TextStart { content_index: usize, partial: AssistantMessage },
    TextDelta { content_index: usize, delta: String, partial: AssistantMessage },
    TextEnd { content_index: usize, content: String, partial: AssistantMessage },
    ThinkingStart { content_index: usize, partial: AssistantMessage },
    ThinkingDelta { content_index: usize, delta: String, partial: AssistantMessage },
    ThinkingEnd { content_index: usize, content: String, partial: AssistantMessage },
    ToolcallStart { content_index: usize, partial: AssistantMessage },
    ToolcallDelta { content_index: usize, delta: String, partial: AssistantMessage },
    ToolcallEnd { content_index: usize, tool_call: ToolCall, partial: AssistantMessage },
    Done { reason: StopReason, message: AssistantMessage },
    Error { reason: StopReason, error: AssistantMessage },
}

impl AssistantMessageEvent {
    /// The final message carried by `Done` or `Error`.
    pub fn final_message(&self) -> Option<&AssistantMessage> {
        match self {
            Self::Done { message, .. } => Some(message),
            Self::Error { error, .. } => Some(error),
            _ => None,
        }
    }
}

/// Receiving half of a provider response.
pub struct AssistantMessageEventStream {
    source: Source,
    finished: bool,
}

enum Source {
    Channel(mpsc::UnboundedReceiver<QueuedEvent>),
    Setup(JoinHandle<AssistantMessageEventStream>),
}

impl AssistantMessageEventStream {
    /// Start setup immediately on Tokio, then read the provider's events directly.
    /// Dropping the stream detaches setup; a panic or cancellation of the task closes the stream.
    pub fn spawn_setup(setup: impl Future<Output = Self> + Send + 'static) -> Self {
        Self { source: Source::Setup(tokio::spawn(setup)), finished: false }
    }

    /// Drain the stream and return the final message. A stream that closes
    /// without a terminal event yields an `Error` message for `fallback`.
    pub async fn result(mut self, fallback: &Model) -> AssistantMessage {
        let mut last = None;
        while let Some(queued) = self.next_queued().await {
            // No consumer needs the partials on this path. Do not reconstruct them.
            match queued.event {
                AssistantMessageEvent::Done { message, .. } | AssistantMessageEvent::Error { error: message, .. } => {
                    return message;
                }
                event => last = Some(event),
            }
        }
        let mut message = match last {
            Some(AssistantMessageEvent::Start { partial }) => partial,
            _ => AssistantMessage::empty(fallback),
        };
        message.stop_reason = StopReason::Error;
        message.error_message = Some("Provider stream ended without a final event".into());
        message
    }

    /// Forward in order after each observer barrier, without expanding queued partials.
    /// Keep draining after the destination closes so the observers still settle.
    pub async fn forward_after<F: Future<Output = ()>>(mut self, sender: EventSender, mut barrier: impl FnMut() -> F) {
        while let Some(queued) = self.next_queued().await {
            barrier().await;
            sender.push_queued(queued);
        }
    }

    pub(crate) async fn next_queued(&mut self) -> Option<QueuedEvent> {
        std::future::poll_fn(|cx| self.poll_queued(cx)).await
    }

    fn poll_queued(&mut self, context: &mut TaskContext<'_>) -> Poll<Option<QueuedEvent>> {
        loop {
            if self.finished {
                return Poll::Ready(None);
            }
            let polled = match &mut self.source {
                Source::Channel(receiver) => receiver.poll_recv(context),
                Source::Setup(task) => {
                    let Ok(stream) = ready!(Pin::new(task).poll(context)) else {
                        self.finished = true;
                        return Poll::Ready(None);
                    };
                    *self = stream;
                    continue;
                }
            };
            if let Poll::Ready(Some(event)) = &polled
                && event.event.final_message().is_some()
            {
                self.finished = true;
            }
            return polled;
        }
    }
}

impl Stream for AssistantMessageEventStream {
    type Item = AssistantMessageEvent;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<Option<Self::Item>> {
        self.poll_queued(context).map(|item| item.map(QueuedEvent::resolve))
    }
}

// Only the final receiver advances a run's content in channel order. Forwarders
// can read event metadata, but the partial's content stays empty until resolve.
type Replay = Arc<Mutex<ReplayState>>;

struct ReplayState {
    content: Vec<ContentBlock>,
    tools: BTreeMap<usize, StreamingJsonParser>,
}

pub(crate) struct QueuedEvent {
    pub(crate) event: AssistantMessageEvent,
    replay: Option<Replay>,
    // Only needed when a tool started before the current run (e.g. a late ID).
    prefix: Option<String>,
}

impl QueuedEvent {
    fn resolve(mut self) -> AssistantMessageEvent {
        use AssistantMessageEvent::*;
        let Some(replay) = self.replay else { return self.event };
        let mut state = replay.lock().unwrap_or_else(|error| error.into_inner());
        let ReplayState { content, tools } = &mut *state;
        let partial = match &mut self.event {
            TextDelta { content_index, delta, partial } => {
                OpenBlock::Text(*content_index).append(content, delta);
                partial
            }
            ThinkingDelta { content_index, delta, partial } => {
                OpenBlock::Thinking(*content_index).append(content, delta);
                partial
            }
            ToolcallDelta { content_index, delta, partial } => {
                let parser = tools.entry(*content_index).or_insert_with(|| {
                    let mut parser = StreamingJsonParser::new();
                    if let Some(prefix) = self.prefix {
                        parser.append(&prefix);
                    }
                    if let ContentBlock::ToolCall(call) = &mut content[*content_index] {
                        call.arguments.clear();
                    }
                    parser
                });
                parser.append(delta);
                partial
            }
            _ => unreachable!("only deltas have a replay buffer"),
        };
        partial.content = content.clone();
        for (index, parser) in tools {
            if let ContentBlock::ToolCall(call) = &mut partial.content[*index]
                && let Some(Value::Object(arguments)) = parser.snapshot()
            {
                call.arguments = arguments.clone();
            }
        }
        self.event
    }
}

/// Sending half of a provider response.
#[derive(Clone)]
pub struct EventSender {
    sender: mpsc::UnboundedSender<QueuedEvent>,
}

impl EventSender {
    pub fn push(&self, event: AssistantMessageEvent) {
        self.push_queued(QueuedEvent { event, replay: None, prefix: None });
    }

    pub(crate) fn push_queued(&self, queued: QueuedEvent) {
        let _ = self.sender.send(queued);
    }
}

pub fn event_channel() -> (EventSender, AssistantMessageEventStream) {
    let (sender, receiver) = mpsc::unbounded_channel();
    (EventSender { sender }, AssistantMessageEventStream { source: Source::Channel(receiver), finished: false })
}

/// A stream that fails immediately, for request setup errors.
pub fn error_stream(model: &Model, reason: StopReason, error: impl Into<String>) -> AssistantMessageEventStream {
    let (sender, stream) = event_channel();
    let mut message = AssistantMessage::empty(model);
    message.stop_reason = reason;
    message.error_message = Some(error.into());
    sender.push(AssistantMessageEvent::Error { reason, error: message });
    stream
}

/// An assistant message diagnostic (`{type, timestamp, error?, details?}`), as upstream
/// `createAssistantMessageDiagnostic` builds it.
pub fn diagnostic(kind: &str, error: Option<&str>, details: Option<JsonObject>) -> Value {
    let mut value = serde_json::json!({"type": kind, "timestamp": crate::types::now_ms()});
    if let Some(message) = error {
        value["error"] = serde_json::json!({"message": message});
    }
    if let Some(details) = details {
        value["details"] = Value::Object(details);
    }
    value
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpenBlock {
    Text(usize),
    Thinking(usize),
}

impl OpenBlock {
    fn append(self, content: &mut [ContentBlock], delta: &str) {
        match self {
            Self::Text(index) => {
                if let ContentBlock::Text { text, .. } = &mut content[index] {
                    text.push_str(delta);
                }
            }
            Self::Thinking(index) => {
                if let ContentBlock::Thinking { thinking, .. } = &mut content[index] {
                    thinking.push_str(delta);
                }
            }
        }
    }
}

/// A sequence of appends between edits of the underlying message.
#[derive(Default)]
pub(crate) struct DeltaQueue {
    replay: Option<Replay>,
    tools: Vec<usize>,
}

impl DeltaQueue {
    fn snapshot(&mut self, message: &mut AssistantMessage) -> (AssistantMessage, Replay) {
        let content = std::mem::take(&mut message.content);
        let partial = message.clone();
        message.content = content;
        let replay = self.replay.get_or_insert_with(|| {
            Arc::new(Mutex::new(ReplayState { content: message.content.clone(), tools: BTreeMap::new() }))
        });
        (partial, replay.clone())
    }

    pub(crate) fn append(
        &mut self,
        message: &mut AssistantMessage,
        sender: &EventSender,
        block: OpenBlock,
        delta: &str,
    ) {
        let (partial, replay) = self.snapshot(message);
        block.append(&mut message.content, delta);
        let delta = delta.to_owned();
        let event = match block {
            OpenBlock::Text(content_index) => AssistantMessageEvent::TextDelta { content_index, delta, partial },
            OpenBlock::Thinking(content_index) => {
                AssistantMessageEvent::ThinkingDelta { content_index, delta, partial }
            }
        };
        sender.push_queued(QueuedEvent { event, replay: Some(replay), prefix: None });
    }

    fn append_json(
        &mut self,
        message: &mut AssistantMessage,
        sender: &EventSender,
        content_index: usize,
        arguments: &mut ToolCallArgumentsStream,
        delta: &str,
    ) {
        // A single complete fragment needs no second parser. Repeated fragments
        // share a run even when several calls are interleaved with text.
        let first = self.replay.is_none() && arguments.text().is_empty();
        let prefix = if first || self.tools.contains(&content_index) {
            None
        } else {
            self.tools.push(content_index);
            (!arguments.text().is_empty()).then(|| arguments.text().to_owned())
        };
        let parsed = arguments.append(delta);
        if let ContentBlock::ToolCall(call) = &mut message.content[content_index] {
            call.arguments = parsed.clone();
        }
        let delta = delta.to_owned();
        if first {
            sender.push(AssistantMessageEvent::ToolcallDelta { content_index, delta, partial: message.clone() });
            return;
        }
        let (partial, replay) = self.snapshot(message);
        let event = AssistantMessageEvent::ToolcallDelta { content_index, delta, partial };
        sender.push_queued(QueuedEvent { event, replay: Some(replay), prefix });
    }
}

struct PendingToolCall {
    content_index: usize,
    arguments: ToolCallArgumentsStream,
    ended: bool,
}

/// Builds the partial message and emits ordered events. Providers call the
/// delta methods as chunks arrive; open text and thinking blocks close automatically.
pub struct MessageBuilder {
    sender: EventSender,
    message: AssistantMessage,
    open: Option<OpenBlock>,
    deltas: DeltaQueue,
    tool_calls: Vec<PendingToolCall>,
    started: Instant,
    finished: bool,
}

impl MessageBuilder {
    pub fn new(model: &Model, sender: EventSender) -> Self {
        Self {
            sender,
            message: AssistantMessage::empty(model),
            open: None,
            deltas: DeltaQueue::default(),
            tool_calls: Vec::new(),
            started: Instant::now(),
            finished: false,
        }
    }

    pub fn message(&self) -> &AssistantMessage {
        &self.message
    }

    pub fn message_mut(&mut self) -> &mut AssistantMessage {
        // An arbitrary edit can change content, so subsequent deltas need a new run.
        self.deltas = DeltaQueue::default();
        &mut self.message
    }

    pub(crate) fn set_usage(&mut self, usage: crate::types::Usage) {
        self.message.usage = usage;
    }

    pub(crate) fn append_delta(&mut self, block: OpenBlock, delta: &str) {
        self.deltas.append(&mut self.message, &self.sender, block, delta);
    }

    pub(crate) fn append_tool_json(&mut self, index: usize, arguments: &mut ToolCallArgumentsStream, delta: &str) {
        self.deltas.append_json(&mut self.message, &self.sender, index, arguments, delta);
    }

    pub fn start(&mut self) {
        self.sender.push(AssistantMessageEvent::Start { partial: self.message.clone() });
    }

    pub fn text_delta(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        let index = match self.open {
            Some(OpenBlock::Text(index)) => index,
            _ => {
                self.close_open_block();
                self.message_mut().content.push(ContentBlock::text(""));
                let index = self.message.content.len() - 1;
                self.open = Some(OpenBlock::Text(index));
                self.sender
                    .push(AssistantMessageEvent::TextStart { content_index: index, partial: self.message.clone() });
                index
            }
        };
        self.append_delta(OpenBlock::Text(index), delta);
    }

    /// Set the signature of the open text block, if any.
    pub fn text_signature(&mut self, signature: String) {
        if let Some(OpenBlock::Text(index)) = self.open
            && let ContentBlock::Text { text_signature, .. } = &mut self.message_mut().content[index]
        {
            *text_signature = Some(signature);
        }
    }

    pub fn thinking_delta(&mut self, delta: &str) {
        let index = self.open_thinking();
        if delta.is_empty() {
            return;
        }
        self.append_delta(OpenBlock::Thinking(index), delta);
    }

    /// Attach a signature to the open thinking block, opening one if needed.
    pub fn thinking_signature(&mut self, signature: String, redacted: bool) {
        let index = self.open_thinking();
        if let ContentBlock::Thinking { thinking_signature, redacted: block_redacted, .. } =
            &mut self.message_mut().content[index]
        {
            *thinking_signature = Some(signature);
            *block_redacted |= redacted;
        }
    }

    fn open_thinking(&mut self) -> usize {
        if let Some(OpenBlock::Thinking(index)) = self.open {
            return index;
        }
        self.close_open_block();
        self.message_mut().content.push(ContentBlock::Thinking {
            thinking: String::new(),
            thinking_signature: None,
            redacted: false,
        });
        let index = self.message.content.len() - 1;
        self.open = Some(OpenBlock::Thinking(index));
        self.sender.push(AssistantMessageEvent::ThinkingStart { content_index: index, partial: self.message.clone() });
        index
    }

    /// Close the open text or thinking block, emitting its end event.
    pub fn close_open_block(&mut self) {
        match self.open.take() {
            Some(OpenBlock::Text(index)) => {
                let content = self.message.content[index].as_text().unwrap_or_default().to_string();
                self.sender.push(AssistantMessageEvent::TextEnd {
                    content_index: index,
                    content,
                    partial: self.message.clone(),
                });
            }
            Some(OpenBlock::Thinking(index)) => {
                let content = match &self.message.content[index] {
                    ContentBlock::Thinking { thinking, .. } => thinking.clone(),
                    _ => String::new(),
                };
                self.sender.push(AssistantMessageEvent::ThinkingEnd {
                    content_index: index,
                    content,
                    partial: self.message.clone(),
                });
            }
            None => {}
        }
    }

    /// Start a tool call and return its handle for `tool_call_delta`.
    pub fn tool_call_start(&mut self, id: impl Into<String>, name: impl Into<String>) -> usize {
        self.close_open_block();
        self.message_mut().content.push(ContentBlock::ToolCall(ToolCall {
            id: id.into(),
            name: name.into(),
            arguments: JsonObject::new(),
            thought_signature: None,
            ..Default::default()
        }));
        let content_index = self.message.content.len() - 1;
        self.tool_calls.push(PendingToolCall {
            content_index,
            arguments: ToolCallArgumentsStream::new(),
            ended: false,
        });
        self.sender.push(AssistantMessageEvent::ToolcallStart { content_index, partial: self.message.clone() });
        self.tool_calls.len() - 1
    }

    /// Mutable access to a started tool call, for ids or names that arrive later.
    pub fn tool_call_mut(&mut self, handle: usize) -> Option<&mut ToolCall> {
        let index = self.tool_calls.get(handle)?.content_index;
        match &mut self.message_mut().content[index] {
            ContentBlock::ToolCall(call) => Some(call),
            _ => None,
        }
    }

    /// Append a raw JSON fragment of the tool arguments. Both previews advance incrementally.
    pub fn tool_call_delta(&mut self, handle: usize, delta: &str) {
        let Some(pending) = self.tool_calls.get_mut(handle) else { return };
        self.deltas.append_json(&mut self.message, &self.sender, pending.content_index, &mut pending.arguments, delta);
    }

    /// Replace a tool call's raw arguments text. The call parses it strictly when it ends.
    pub fn tool_call_json(&mut self, handle: usize, json: &str) {
        let Some(pending) = self.tool_calls.get_mut(handle) else { return };
        let arguments = pending.arguments.replace(json).1.clone();
        if let Some(call) = self.tool_call_mut(handle) {
            call.arguments = arguments;
        }
    }

    /// Replace a tool call's arguments with a complete object.
    pub fn tool_call_arguments(&mut self, handle: usize, arguments: JsonObject) {
        if let Some(pending) = self.tool_calls.get_mut(handle) {
            pending.arguments = ToolCallArgumentsStream::new();
            pending.arguments.append(&Value::Object(arguments.clone()).to_string());
        }
        if let Some(call) = self.tool_call_mut(handle) {
            call.arguments = arguments;
        }
    }

    /// Finish one tool call: parse its arguments and emit `ToolcallEnd`. Calls that are still
    /// open when the message finishes end automatically.
    pub fn end_tool_call(&mut self, handle: usize) {
        let Some(pending) = self.tool_calls.get_mut(handle).filter(|pending| !pending.ended) else { return };
        pending.ended = true;
        let content_index = pending.content_index;
        // Arguments set through `tool_call_mut` have no JSON text and stay as they are.
        let arguments = std::mem::take(&mut pending.arguments);
        let parsed = (!arguments.text().trim().is_empty()).then(|| arguments.finish());
        let ContentBlock::ToolCall(call) = &mut self.message_mut().content[content_index] else { return };
        if let Some((arguments, arguments_error)) = parsed {
            call.arguments = arguments;
            call.arguments_error = arguments_error;
        }
        let tool_call = call.clone();
        self.sender.push(AssistantMessageEvent::ToolcallEnd {
            content_index,
            tool_call,
            partial: self.message.clone(),
        });
    }

    fn end_tool_calls(&mut self) {
        for handle in 0..self.tool_calls.len() {
            self.end_tool_call(handle);
        }
    }

    /// Emit `Done` with reason `Deferred`: the provider continues the request later.
    pub fn defer(mut self, handle: DeferredHandle) {
        self.message.deferred = Some(handle);
        self.finish(StopReason::Deferred);
    }

    /// Append a redacted diagnostic to the message, see [`diagnostic`].
    pub fn add_diagnostic(&mut self, diagnostic: Value) {
        self.message.diagnostics.push(diagnostic);
    }

    /// Emit `Done`. `reason` must be `Stop`, `Length`, `ToolUse`, or `Deferred`; a `Stop`
    /// response that contains tool calls is reported as `ToolUse`.
    pub fn finish(mut self, reason: StopReason) {
        self.close_open_block();
        self.end_tool_calls();
        let reason = if reason == StopReason::Stop && self.message.tool_calls().next().is_some() {
            StopReason::ToolUse
        } else {
            reason
        };
        self.message.stop_reason = reason;
        self.message.duration_ms = Some(self.started.elapsed().as_millis() as u64);
        self.finished = true;
        self.sender.push(AssistantMessageEvent::Done { reason, message: std::mem::take(&mut self.message) });
    }

    /// Emit `Error` with `reason` `Error` or `Aborted`.
    pub fn fail(mut self, reason: StopReason, error: impl Into<String>) {
        self.close_open_block();
        self.message.stop_reason = reason;
        self.message.error_message = Some(error.into());
        self.message.duration_ms = Some(self.started.elapsed().as_millis() as u64);
        self.finished = true;
        self.sender.push(AssistantMessageEvent::Error { reason, error: std::mem::take(&mut self.message) });
    }
}

impl Drop for MessageBuilder {
    fn drop(&mut self) {
        if !self.finished {
            self.message.stop_reason = StopReason::Error;
            self.message.error_message = Some("Provider stopped before completing the response".into());
            self.sender.push(AssistantMessageEvent::Error {
                reason: StopReason::Error,
                error: std::mem::take(&mut self.message),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use futures::StreamExt;

    use super::*;
    use crate::types::{Model, ModelCost};

    fn model() -> Model {
        Model {
            id: "m".into(),
            name: "M".into(),
            api: "faux".into(),
            provider: "faux".into(),
            base_url: String::new(),
            reasoning: false,
            input: vec!["text".into()],
            cost: ModelCost::default(),
            context_window: 1000,
            max_tokens: 100,
            headers: Default::default(),
            compat: None,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn delayed_reader_sees_the_exact_partial_at_each_delta() {
        let (sender, stream) = event_channel();
        let mut builder = MessageBuilder::new(&model(), sender);
        let mut expected = Vec::new();
        builder.start();
        builder.thinking_delta("π");
        expected.push(builder.message().clone());
        builder.thinking_signature("sig".into(), true);
        builder.thinking_delta("?");
        expected.push(builder.message().clone());
        builder.text_delta("a");
        expected.push(builder.message().clone());
        builder.text_delta("🦀");
        expected.push(builder.message().clone());
        builder.text_signature("signed".into());
        builder.message_mut().response_id = Some("changed".into());
        builder.text_delta("b");
        expected.push(builder.message().clone());
        builder.message_mut().content[1] = ContentBlock::text("replacement");
        builder.text_delta("!");
        expected.push(builder.message().clone());
        builder.finish(StopReason::Stop);

        let actual: Vec<_> = stream
            .collect::<Vec<_>>()
            .await
            .into_iter()
            .filter_map(|event| match event {
                AssistantMessageEvent::TextDelta { partial, .. }
                | AssistantMessageEvent::ThinkingDelta { partial, .. } => Some(partial),
                _ => None,
            })
            .collect();
        assert_eq!(actual, expected);
    }

    #[tokio::test]
    async fn forwarding_keeps_usage_and_replay_compact_until_the_final_reader() {
        let (sender, source) = event_channel();
        let mut builder = MessageBuilder::new(&model(), sender);
        builder.start();
        for output in 1..=256 {
            builder.set_usage(crate::types::Usage { output, ..Default::default() });
            builder.text_delta("🦀");
        }
        let replay = builder.deltas.replay.clone().unwrap();
        builder.finish(StopReason::Stop);
        let (sender, mut forwarded) = event_channel();
        let mut barriers = 0;
        source
            .forward_after(sender, || {
                barriers += 1;
                std::future::ready(())
            })
            .await;
        assert_eq!(barriers, 260);
        let mut count = 0;
        while let Some(queued) = forwarded.next_queued().await {
            if let AssistantMessageEvent::TextDelta { partial, .. } = &queued.event {
                assert!(partial.content.is_empty());
                assert!(Arc::ptr_eq(queued.replay.as_ref().unwrap(), &replay));
            }
            if let AssistantMessageEvent::TextDelta { partial, .. } = queued.resolve() {
                count += 1;
                assert_eq!(partial.usage.output, count);
                assert_eq!(partial.text(), "🦀".repeat(count as usize));
            }
        }
        assert_eq!(count, 256);
    }

    #[tokio::test]
    async fn delayed_tool_previews_match_the_builder_across_edits_and_interleaved_calls() {
        let (sender, mut stream) = event_channel();
        let mut builder = MessageBuilder::new(&model(), sender);
        builder.start();
        let a = builder.tool_call_start("a", "write");
        let b = builder.tool_call_start("b", "read");
        let mut expected = Vec::new();
        for (handle, fragment) in [(a, "{\"a\":1"), (b, "{\"b\":tr"), (a, "2"), (b, "ue}"), (a, ",\"t\":\"π")] {
            builder.tool_call_delta(handle, fragment);
            expected.push(builder.message().clone());
        }
        builder.tool_call_mut(a).unwrap().id = "changed".into();
        builder.tool_call_delta(a, "🙂\"}");
        expected.push(builder.message().clone());
        builder.tool_call_json(b, "{\"n\":[0");
        for fragment in [",1", ",2", "]}"] {
            builder.tool_call_delta(b, fragment);
            expected.push(builder.message().clone());
        }
        builder.finish(StopReason::ToolUse);
        let mut actual = Vec::new();
        while let Some(event) = stream.next().await {
            if let AssistantMessageEvent::ToolcallDelta { partial, .. } = event {
                actual.push(partial);
            }
        }
        assert_eq!(actual, expected);
    }

    #[tokio::test]
    async fn final_only_tool_result_does_not_expand_queued_snapshots() {
        let (sender, stream) = event_channel();
        let mut builder = MessageBuilder::new(&model(), sender);
        builder.start();
        let call = builder.tool_call_start("a", "write");
        builder.tool_call_delta(call, "{\"data\":\"");
        for _ in 0..1024 {
            builder.tool_call_delta(call, "🦀");
        }
        builder.tool_call_delta(call, "\"}");
        let replay = builder.deltas.replay.clone().unwrap();
        assert_eq!(Arc::strong_count(&replay), 1027);
        builder.finish(StopReason::ToolUse);
        let result = stream.result(&model()).await;
        assert_eq!(result.tool_calls().next().unwrap().arguments["data"], "🦀".repeat(1024));
        assert!(replay.lock().unwrap().tools.is_empty());
    }

    #[test]
    fn unread_deltas_store_one_shared_prefix_instead_of_all_snapshots() {
        let (sender, stream) = event_channel();
        let mut builder = MessageBuilder::new(&model(), sender);
        builder.start();
        for _ in 0..1024 {
            builder.text_delta("tok");
        }
        let Source::Channel(mut receiver) = stream.source else { panic!() };
        let mut count = 0;
        while let Ok(event) = receiver.try_recv() {
            if let AssistantMessageEvent::TextDelta { partial, .. } = event.event {
                assert!(partial.content.is_empty());
                assert!(Arc::ptr_eq(event.replay.as_ref().unwrap(), builder.deltas.replay.as_ref().unwrap()));
                count += 1;
            }
        }
        assert_eq!(count, 1024);
    }

    #[tokio::test]
    async fn malformed_finished_tool_arguments_keep_no_partial_fields() {
        let (sender, stream) = event_channel();
        let mut builder = MessageBuilder::new(&model(), sender);
        builder.start();
        let call = builder.tool_call_start("c1", "write");
        builder.tool_call_delta(call, r#"{"path":"a.txt","content": oops}"#);
        builder.finish(StopReason::Stop);
        let events: Vec<_> = stream.collect().await;
        let AssistantMessageEvent::Done { message, .. } = events.last().unwrap() else { panic!() };
        let call = message.tool_calls().next().unwrap();
        assert!(call.arguments.is_empty(), "{:?}", call.arguments);
        assert!(call.arguments_error.as_deref().unwrap().contains("Received arguments:\n{\"path\""));
    }

    #[tokio::test]
    async fn builder_emits_ordered_events_and_parses_tool_arguments() {
        let (sender, stream) = event_channel();
        let mut builder = MessageBuilder::new(&model(), sender);
        builder.start();
        builder.thinking_delta("plan");
        builder.text_delta("Hello");
        builder.text_delta(" world");
        let call = builder.tool_call_start("c1", "read");
        builder.tool_call_delta(call, "{\"path\":\"a");
        builder.tool_call_delta(call, ".txt\"}");
        builder.finish(StopReason::Stop);
        let events: Vec<_> = stream.collect().await;
        let kinds: Vec<_> = events
            .iter()
            .map(|event| serde_json::to_value(event).unwrap()["type"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            kinds,
            [
                "start",
                "thinking_start",
                "thinking_delta",
                "thinking_end",
                "text_start",
                "text_delta",
                "text_delta",
                "text_end",
                "toolcall_start",
                "toolcall_delta",
                "toolcall_delta",
                "toolcall_end",
                "done"
            ]
        );
        let AssistantMessageEvent::Done { reason, message } = events.last().unwrap() else { panic!() };
        assert_eq!(*reason, StopReason::ToolUse);
        assert_eq!(message.text(), "Hello world");
        assert_eq!(message.tool_calls().next().unwrap().arguments["path"], "a.txt");
    }

    #[tokio::test]
    async fn setup_preserves_provider_event_order_and_stops_at_done() {
        let stream = AssistantMessageEventStream::spawn_setup(async {
            let (sender, stream) = event_channel();
            let mut builder = MessageBuilder::new(&model(), sender.clone());
            builder.start();
            builder.text_delta("Hi");
            builder.finish(StopReason::Stop);
            sender.push(AssistantMessageEvent::Start { partial: AssistantMessage::empty(&model()) });
            stream
        });
        let events: Vec<_> = stream.collect().await;
        use AssistantMessageEvent::*;
        assert!(matches!(
            events.as_slice(),
            [Start { .. }, TextStart { .. }, TextDelta { delta, .. }, TextEnd { content, .. }, Done { message, .. }]
            if delta == "Hi" && content == delta && message.text() == *delta
        ));
    }

    #[tokio::test]
    async fn setup_panic_closes_the_stream_without_repolling_the_task() {
        let mut stream = AssistantMessageEventStream::spawn_setup(async { panic!("setup failed") });
        assert!(stream.next().await.is_none());
        assert!(stream.next().await.is_none());
        let message = stream.result(&model()).await;
        assert_eq!(message.stop_reason, StopReason::Error);
        assert_eq!(message.error_message.as_deref(), Some("Provider stream ended without a final event"));
    }

    #[tokio::test]
    async fn dropped_builder_reports_an_error() {
        let (sender, stream) = event_channel();
        let builder = MessageBuilder::new(&model(), sender);
        drop(builder);
        let message = stream.result(&model()).await;
        assert_eq!(message.stop_reason, StopReason::Error);
    }
}
