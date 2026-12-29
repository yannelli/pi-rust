//! Assistant event protocol and the builder that providers use to emit it.

mod partial;
mod producer;
mod replay;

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

pub use partial::{ArgumentDelta, Partial};
use producer::Producer;
use replay::Edit;

use crate::streaming_json::{ArgumentsEdit, ToolCallArgumentsStream};
use crate::types::{AssistantMessage, ContentBlock, DeferredHandle, JsonObject, Model, StopReason, ToolCall};

/// Streaming events. A stream emits `Start` first and ends with exactly one
/// `Done` or `Error`; setup failures may emit `Error` without `Start`. Each `partial` is the
/// message right after the event, shared by every consumer that receives it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum AssistantMessageEvent {
    Start { partial: Partial },
    TextStart { content_index: usize, partial: Partial },
    TextDelta { content_index: usize, delta: String, partial: Partial },
    TextEnd { content_index: usize, content: String, partial: Partial },
    ThinkingStart { content_index: usize, partial: Partial },
    ThinkingDelta { content_index: usize, delta: String, partial: Partial },
    ThinkingEnd { content_index: usize, content: String, partial: Partial },
    ToolcallStart { content_index: usize, partial: Partial },
    ToolcallDelta { content_index: usize, delta: String, partial: Partial },
    ToolcallEnd { content_index: usize, tool_call: ToolCall, partial: Partial },
    Done { reason: StopReason, message: AssistantMessage },
    Error { reason: StopReason, error: AssistantMessage },
}

impl AssistantMessageEvent {
    /// The partial every event but `Done` and `Error` carries.
    pub fn partial(&self) -> Option<&Partial> {
        match self {
            Self::Start { partial }
            | Self::TextStart { partial, .. }
            | Self::TextDelta { partial, .. }
            | Self::TextEnd { partial, .. }
            | Self::ThinkingStart { partial, .. }
            | Self::ThinkingDelta { partial, .. }
            | Self::ThinkingEnd { partial, .. }
            | Self::ToolcallStart { partial, .. }
            | Self::ToolcallDelta { partial, .. }
            | Self::ToolcallEnd { partial, .. } => Some(partial),
            Self::Done { .. } | Self::Error { .. } => None,
        }
    }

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
    producer: Producer,
    /// Events come from another thread; see [`Self::fed_from_another_thread`].
    remote: bool,
}

enum Source {
    Channel(mpsc::UnboundedReceiver<QueuedEvent>),
    Setup(JoinHandle<AssistantMessageEventStream>),
}

impl AssistantMessageEventStream {
    /// Start setup immediately on Tokio, then read the provider's events directly.
    /// Dropping the stream detaches setup; a panic or cancellation of the task closes the stream.
    pub fn spawn_setup(setup: impl Future<Output = Self> + Send + 'static) -> Self {
        Self {
            source: Source::Setup(tokio::spawn(setup)),
            finished: false,
            producer: Producer::default(),
            remote: false,
        }
    }

    /// Mark the stream as fed by another thread, such as a provider's written in JavaScript,
    /// which sends each event sooner than the reader's thread could sleep and be woken for it:
    /// the reader then polls for a moment before it waits.
    pub fn fed_from_another_thread(mut self) -> Self {
        self.remote = true;
        self
    }

    /// Run `task`, which sends this stream's events, as a spawned task would: it starts on Tokio
    /// now and runs on if the stream is dropped. Once the stream is read, the reader drives it on
    /// its own task, so the events it sends reach the reader without waking another thread.
    pub fn with_producer(mut self, task: impl Future<Output = ()> + Send + 'static) -> Self {
        self.producer = Producer::start(task);
        self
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
            Some(AssistantMessageEvent::Start { partial }) => partial.into_message(),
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
                Source::Channel(receiver) => match receiver.poll_recv(context) {
                    // Nothing queued: run the producer here until it waits or has sent more.
                    Poll::Pending if self.producer.drive(context) => receiver.poll_recv(context),
                    Poll::Pending if self.remote => poll_briefly(receiver),
                    polled => polled,
                },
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

// Only the final receiver advances a run, in channel order. Forwarders can read event
// metadata, but a delta's partial holds no content until it is resolved.
type Replay = Arc<Mutex<replay::Replay>>;

pub(crate) struct QueuedEvent {
    pub(crate) event: AssistantMessageEvent,
    replay: Option<Replay>,
    /// The edit a tool call delta makes to the call's partial arguments.
    edit: Option<Edit>,
}

impl QueuedEvent {
    fn resolve(self) -> AssistantMessageEvent {
        use AssistantMessageEvent::*;
        let Some(replay) = self.replay else { return self.event };
        let mut replay = replay.lock().unwrap_or_else(|error| error.into_inner());
        match self.event {
            TextDelta { content_index, delta, partial } => {
                let partial = replay.advance(Edit::Text(content_index, delta.clone()), partial.into_message());
                TextDelta { content_index, delta, partial }
            }
            ThinkingDelta { content_index, delta, partial } => {
                let partial = replay.advance(Edit::Thinking(content_index, delta.clone()), partial.into_message());
                ThinkingDelta { content_index, delta, partial }
            }
            ToolcallDelta { content_index, delta, partial } => {
                let edit = self.edit.expect("a queued tool delta carries its argument edit");
                let partial = replay.advance(edit, partial.into_message());
                ToolcallDelta { content_index, delta, partial }
            }
            _ => unreachable!("only deltas have a replay buffer"),
        }
    }
}

/// Sending half of a provider response.
#[derive(Clone)]
pub struct EventSender {
    sender: mpsc::UnboundedSender<QueuedEvent>,
}

impl EventSender {
    pub fn push(&self, event: AssistantMessageEvent) {
        self.push_queued(QueuedEvent { event, replay: None, edit: None });
    }

    pub(crate) fn push_queued(&self, queued: QueuedEvent) {
        let _ = self.sender.send(queued);
    }
}

pub fn event_channel() -> (EventSender, AssistantMessageEventStream) {
    let (sender, receiver) = mpsc::unbounded_channel();
    let source = Source::Channel(receiver);
    let stream = AssistantMessageEventStream { source, finished: false, producer: Producer::default(), remote: false };
    (EventSender { sender }, stream)
}

/// Poll `receiver` for a moment before the reader waits. Pointless with a single CPU, where the
/// sending thread cannot run meanwhile.
fn poll_briefly(receiver: &mut mpsc::UnboundedReceiver<QueuedEvent>) -> Poll<Option<QueuedEvent>> {
    /// Longer than a provider on another thread takes between events, shorter than a wait for
    /// the network.
    const REMOTE_POLL: std::time::Duration = std::time::Duration::from_micros(50);
    static PAYS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*PAYS.get_or_init(|| std::thread::available_parallelism().is_ok_and(|cpus| cpus.get() > 1)) {
        return Poll::Pending;
    }
    let start = Instant::now();
    loop {
        match receiver.try_recv() {
            Ok(event) => return Poll::Ready(Some(event)),
            Err(mpsc::error::TryRecvError::Disconnected) => return Poll::Ready(None),
            Err(mpsc::error::TryRecvError::Empty) if start.elapsed() < REMOTE_POLL => std::hint::spin_loop(),
            Err(mpsc::error::TryRecvError::Empty) => return Poll::Pending,
        }
    }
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
}

impl DeltaQueue {
    /// The message's fields other than its content, and the run's replay.
    fn snapshot(&mut self, message: &AssistantMessage) -> (Partial, Replay) {
        let meta = Partial::new(message.without_content());
        let replay =
            self.replay.get_or_insert_with(|| Arc::new(Mutex::new(replay::Replay::new(message.content.clone()))));
        (meta, replay.clone())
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
        sender.push_queued(QueuedEvent { event, replay: Some(replay), edit: None });
    }

    fn append_json(
        &mut self,
        message: &mut AssistantMessage,
        sender: &EventSender,
        content_index: usize,
        arguments: &mut ToolCallArgumentsStream,
        delta: &str,
    ) {
        // Most providers send a call's arguments in one piece: outside a run, a call's first piece
        // goes out whole.
        let run = self.replay.is_some() || !arguments.text().is_empty();
        let edit = Edit::Arguments(content_index, ArgumentDelta::Changes(Arc::new(arguments.append_edit(delta))));
        self.edit_tool_call(message, sender, content_index, delta.to_owned(), edit, run);
    }

    /// Apply `edit` to a call's arguments and emit it. A run starts from the content before it.
    fn edit_tool_call(
        &mut self,
        message: &mut AssistantMessage,
        sender: &EventSender,
        content_index: usize,
        delta: String,
        edit: Edit,
        run: bool,
    ) {
        let run = run.then(|| self.snapshot(message));
        edit.apply(&mut message.content);
        let Some((partial, replay)) = run else {
            let partial = Partial::new(message.clone());
            sender.push(AssistantMessageEvent::ToolcallDelta { content_index, delta, partial });
            return;
        };
        let event = AssistantMessageEvent::ToolcallDelta { content_index, delta, partial };
        sender.push_queued(QueuedEvent { event, replay: Some(replay), edit: Some(edit) });
    }
}

/// Emits the deltas of a message rebuilt from another event stream, such as a proxy's or a
/// gateway's, without copying the message for each one. Call [`reset`](Self::reset) after any
/// other change to the message.
#[derive(Default)]
pub struct DeltaEvents(DeltaQueue);

impl DeltaEvents {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start over after an edit other than these appends.
    pub fn reset(&mut self) {
        self.0 = DeltaQueue::default();
    }

    /// Append `delta` to the text block at `index` and emit `TextDelta`. `false`, emitting nothing,
    /// when the block there is not text.
    pub fn text(&mut self, message: &mut AssistantMessage, sender: &EventSender, index: usize, delta: &str) -> bool {
        let is_text = matches!(message.content.get(index), Some(ContentBlock::Text { .. }));
        if is_text {
            self.0.append(message, sender, OpenBlock::Text(index), delta);
        }
        is_text
    }

    /// Append `delta` to the thinking block at `index` and emit `ThinkingDelta`. `false`, emitting
    /// nothing, when the block there is not thinking.
    pub fn thinking(
        &mut self,
        message: &mut AssistantMessage,
        sender: &EventSender,
        index: usize,
        delta: &str,
    ) -> bool {
        let is_thinking = matches!(message.content.get(index), Some(ContentBlock::Thinking { .. }));
        if is_thinking {
            self.0.append(message, sender, OpenBlock::Thinking(index), delta);
        }
        is_thinking
    }

    /// Append `delta` to the arguments of the tool call at `index`, whose text `arguments` streams,
    /// and emit `ToolcallDelta`. `false`, emitting nothing, when the block there is not a call.
    pub fn tool_arguments(
        &mut self,
        message: &mut AssistantMessage,
        sender: &EventSender,
        index: usize,
        arguments: &mut ToolCallArgumentsStream,
        delta: &str,
    ) -> bool {
        let is_call = matches!(message.content.get(index), Some(ContentBlock::ToolCall(_)));
        if is_call {
            self.0.append_json(message, sender, index, arguments, delta);
        }
        is_call
    }

    /// Set the partial arguments of the tool call at `index`, parsed by the stream itself, and emit
    /// `ToolcallDelta` with `delta`. `false`, emitting nothing, when the block there is not a call.
    pub fn tool_arguments_parsed(
        &mut self,
        message: &mut AssistantMessage,
        sender: &EventSender,
        index: usize,
        arguments: JsonObject,
        delta: &str,
    ) -> bool {
        let is_call = matches!(message.content.get(index), Some(ContentBlock::ToolCall(_)));
        if is_call {
            let edit = Edit::Arguments(index, ArgumentDelta::Replacement(Arc::new(arguments)));
            self.0.edit_tool_call(message, sender, index, delta.to_owned(), edit, true);
        }
        is_call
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

    /// Append `text` to the string argument `key` of the call at `index`, emitting `delta`.
    pub(crate) fn append_tool_string(&mut self, index: usize, key: &str, text: &str, delta: String) {
        let edit = Edit::Arguments(index, ArgumentDelta::Changes(Arc::new(ArgumentsEdit::append_string(key, text))));
        self.deltas.edit_tool_call(&mut self.message, &self.sender, index, delta, edit, true);
    }

    pub fn start(&mut self) {
        self.sender.push(AssistantMessageEvent::Start { partial: Partial::new(self.message.clone()) });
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
                self.sender.push(AssistantMessageEvent::TextStart {
                    content_index: index,
                    partial: Partial::new(self.message.clone()),
                });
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
        self.sender.push(AssistantMessageEvent::ThinkingStart {
            content_index: index,
            partial: Partial::new(self.message.clone()),
        });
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
                    partial: Partial::new(self.message.clone()),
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
                    partial: Partial::new(self.message.clone()),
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
        self.sender
            .push(AssistantMessageEvent::ToolcallStart { content_index, partial: Partial::new(self.message.clone()) });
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
            partial: Partial::new(self.message.clone()),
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
    use std::time::Duration;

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
    async fn tool_partials_share_edits_without_changing_the_serialized_message() {
        let (sender, mut stream) = event_channel();
        let mut builder = MessageBuilder::new(&model(), sender);
        builder.start();
        let handle = builder.tool_call_start("a", "write");
        builder.tool_call_delta(handle, r#"{"items":[1"#);
        builder.tool_call_delta(handle, "2");
        builder.tool_call_delta(handle, r#","a"#);
        builder.tool_call_delta(handle, r#"b"]}"#);
        builder.finish(StopReason::ToolUse);
        let mut edits = Vec::new();
        while let Some(event) = stream.next().await {
            if let AssistantMessageEvent::ToolcallDelta { partial, .. } = event {
                assert_eq!(serde_json::json!(partial), serde_json::json!(*partial));
                if let Some(ArgumentDelta::Changes(changes)) = partial.argument_delta() {
                    edits.push(changes.to_json());
                }
            }
        }
        assert_eq!(edits.len(), 3);
        assert_eq!(
            edits[0],
            serde_json::json!([
                {"op":"pop", "path":["items"]},
                {"op":"set", "path":["items",0], "value":12}
            ])
        );
        assert_eq!(edits[2], serde_json::json!([{"op":"append", "path":["items",1], "text":"b"}]));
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
        assert_eq!(replay.lock().unwrap().replicas(), 0);
    }

    #[tokio::test]
    async fn held_snapshots_never_change_and_released_ones_are_reused() {
        let (sender, mut stream) = event_channel();
        let mut builder = MessageBuilder::new(&model(), sender);
        builder.start();
        let call = builder.tool_call_start("c", "write");
        builder.thinking_delta("plan");
        let mut expected = Vec::new();
        for step in 0..3000 {
            match step % 3 {
                0 => builder.thinking_delta(&format!(" {step}")),
                1 => builder.tool_call_delta(call, if step == 1 { "{\"a\":[" } else { "1," }),
                _ => builder.thinking_delta("\u{1f980}"),
            }
            expected.push(builder.message().clone());
        }
        builder.finish(StopReason::Stop);
        let mut held = Vec::new();
        let (mut seen, mut released) = (0, std::collections::HashSet::new());
        while let Some(event) = stream.next().await {
            let (AssistantMessageEvent::ThinkingDelta { partial, .. }
            | AssistantMessageEvent::ToolcallDelta { partial, .. }) = event
            else {
                continue;
            };
            if seen == 0 {
                // The block's first delta comes before the loop.
                seen += 1;
                continue;
            }
            assert_eq!(partial, expected[seen - 1], "delta {seen}");
            if seen % 7 == 0 {
                held.push((seen - 1, partial));
            } else {
                released.insert(Arc::as_ptr(partial.message()));
            }
            seen += 1;
        }
        assert_eq!(seen, 3001);
        for (step, partial) in &held {
            assert_eq!(partial, &expected[*step], "held snapshot {step} changed");
        }
        // Released snapshots come from a handful of replicas; each held one keeps its own.
        assert!(released.len() <= 4 + held.len(), "{} allocations for {} held", released.len(), held.len());
        assert!(released.len() < 3000 / 2);
    }

    #[tokio::test]
    async fn a_reader_that_drops_each_snapshot_reuses_one_replica() {
        let (sender, mut stream) = event_channel();
        let mut builder = MessageBuilder::new(&model(), sender);
        builder.start();
        for step in 0..20_000 {
            builder.text_delta(&format!("{step} "));
        }
        let replay = builder.deltas.replay.clone().unwrap();
        builder.finish(StopReason::Stop);
        let (mut text, mut addresses) = (String::new(), std::collections::HashSet::new());
        while let Some(event) = stream.next().await {
            if let AssistantMessageEvent::TextDelta { delta, partial, .. } = event {
                text.push_str(&delta);
                assert_eq!(partial.text(), text);
                addresses.insert(Arc::as_ptr(partial.message()));
            }
        }
        assert_eq!(addresses.len(), 1);
        assert_eq!(replay.lock().unwrap().replicas(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stream_fed_from_another_thread_delivers_every_event_in_order_and_ends() {
        let (sender, stream) = event_channel();
        let mut stream = stream.fed_from_another_thread();
        let model = model();
        let feeder = std::thread::spawn(move || {
            let mut builder = MessageBuilder::new(&model, sender);
            builder.start();
            for index in 0..500 {
                builder.text_delta(&format!("{index} "));
                if index % 50 == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            }
            builder.finish(StopReason::Stop);
        });
        let mut text = String::new();
        let mut last = None;
        while let Some(event) = stream.next().await {
            if let AssistantMessageEvent::TextDelta { delta, .. } = &event {
                text.push_str(delta);
            }
            last = Some(event);
        }
        feeder.join().unwrap();
        let expected: String = (0..500).map(|index| format!("{index} ")).collect();
        assert_eq!(text, expected);
        assert!(matches!(last, Some(AssistantMessageEvent::Done { .. })));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_reader_drives_its_producer_after_the_first_read() {
        let (sender, stream) = event_channel();
        let (started, mut start) = tokio::sync::oneshot::channel();
        let (release, mut gate) = tokio::sync::oneshot::channel::<()>();
        let gate_poller: Arc<Mutex<Option<tokio::task::Id>>> = Arc::default();
        let poller = Arc::clone(&gate_poller);
        let stream = stream.with_producer(async move {
            let _ = started.send(());
            let _ = std::future::poll_fn(|context| {
                *poller.lock().unwrap() = tokio::task::try_id();
                Pin::new(&mut gate).poll(context)
            })
            .await;
            for round in 0..200 {
                tokio::task::yield_now().await;
                let mut message = AssistantMessage::empty(&model());
                message.response_id = tokio::task::try_id().map(|id| id.to_string());
                let partial = message.into();
                sender.push(AssistantMessageEvent::TextStart { content_index: round, partial });
            }
        });
        // It starts as a spawned task, before anything reads the stream.
        tokio::time::timeout(Duration::from_secs(5), &mut start).await.unwrap().unwrap();
        let reader = tokio::spawn(async move {
            let id = tokio::task::id();
            let mut stream = stream;
            // A read leaves the producer with its spawned task while that task is still
            // returning from its first poll, so read until this task polls the gate itself.
            while *gate_poller.lock().unwrap() != Some(id) {
                assert!(futures::poll!(stream.next()).is_pending());
                tokio::task::yield_now().await;
            }
            let _ = release.send(());
            let id = id.to_string();
            let mut ids = Vec::new();
            while let Some(event) = stream.next().await {
                ids.push(event.partial().unwrap().response_id.clone().unwrap());
            }
            (id, ids)
        });
        let (id, ids) = reader.await.unwrap();
        assert_eq!(ids.len(), 200);
        assert!(ids.iter().all(|seen| *seen == id), "the producer ran outside the reader's task");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn producers_run_on_without_a_reader_and_after_one_stops() {
        for read_first in [false, true] {
            let (sender, stream) = event_channel();
            let (done, finished) = tokio::sync::oneshot::channel();
            let mut stream = stream.with_producer(async move {
                for round in 0..50 {
                    tokio::task::yield_now().await;
                    let partial = AssistantMessage::empty(&model()).into();
                    sender.push(AssistantMessageEvent::TextStart { content_index: round, partial });
                }
                let _ = done.send(());
            });
            if read_first {
                assert!(stream.next().await.is_some());
            }
            drop(stream);
            tokio::time::timeout(Duration::from_secs(5), finished).await.unwrap().unwrap();
        }
    }

    #[tokio::test]
    async fn a_panicking_producer_ends_the_stream() {
        let (sender, stream) = event_channel();
        let mut stream = stream.with_producer(async move {
            sender.push(AssistantMessageEvent::Start { partial: AssistantMessage::empty(&model()).into() });
            tokio::task::yield_now().await;
            panic!("producer failed");
        });
        assert!(matches!(stream.next().await, Some(AssistantMessageEvent::Start { .. })));
        assert!(stream.next().await.is_none());
        let (sender, stream) = event_channel();
        let stream = stream.with_producer(async move {
            let _sender = sender;
            panic!("before any event");
        });
        let result = stream.result(&model()).await;
        assert_eq!(result.error_message.as_deref(), Some("Provider stream ended without a final event"));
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
            sender.push(AssistantMessageEvent::Start { partial: AssistantMessage::empty(&model()).into() });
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
