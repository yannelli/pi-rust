//! Direct event emission for adapters whose block indices or event order come from the
//! wire, where `MessageBuilder` would reorder events.

use std::time::Instant;

use crate::stream::{AssistantMessageEvent, DeltaQueue, EventSender, OpenBlock, Partial};
use crate::types::{AssistantMessage, ContentBlock, Model, StopReason, Usage};

pub(crate) struct Emitter {
    sender: EventSender,
    message: AssistantMessage,
    deltas: DeltaQueue,
    started: Instant,
    finished: bool,
}

impl Emitter {
    pub fn new(model: &Model, sender: EventSender) -> Self {
        Self {
            sender,
            message: AssistantMessage::empty(model),
            deltas: DeltaQueue::default(),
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

    /// Usage arrives with most chunks; it is outside the content, so the run continues.
    pub fn set_usage(&mut self, usage: Usage) {
        self.message.usage = usage;
    }

    /// Push an event built from a snapshot of the current message.
    pub fn emit(&self, event: impl FnOnce(Partial) -> AssistantMessageEvent) {
        self.sender.push(event(Partial::new(self.message.clone())));
    }

    pub fn start(&self) {
        self.emit(|partial| AssistantMessageEvent::Start { partial });
    }

    /// Append `block` and emit its start event; returns the content index.
    pub fn open(&mut self, block: ContentBlock) -> usize {
        self.deltas = DeltaQueue::default();
        self.message.content.push(block);
        let content_index = self.message.content.len() - 1;
        match &self.message.content[content_index] {
            ContentBlock::Thinking { .. } => {
                self.emit(|partial| AssistantMessageEvent::ThinkingStart { content_index, partial })
            }
            ContentBlock::ToolCall(_) => {
                self.emit(|partial| AssistantMessageEvent::ToolcallStart { content_index, partial })
            }
            _ => self.emit(|partial| AssistantMessageEvent::TextStart { content_index, partial }),
        }
        content_index
    }

    /// A signed text or thinking fragment at a provider-selected index.
    pub fn append(&mut self, index: usize, delta: &str, signature: Option<&str>) {
        let (block, previous) = match &mut self.message.content[index] {
            ContentBlock::Thinking { thinking_signature, .. } => (OpenBlock::Thinking(index), thinking_signature),
            ContentBlock::Text { text_signature, .. } => (OpenBlock::Text(index), text_signature),
            _ => return,
        };
        if let Some(signature) = signature
            && previous.as_deref() != Some(signature)
        {
            *previous = Some(signature.to_owned());
            self.deltas = DeltaQueue::default();
        }
        self.deltas.append(&mut self.message, &self.sender, block, delta);
    }

    /// Emit the end event of the text or thinking block at `content_index`.
    pub fn close(&self, content_index: usize) {
        match self.message.content.get(content_index) {
            Some(ContentBlock::Text { text, .. }) => {
                let content = text.clone();
                self.emit(|partial| AssistantMessageEvent::TextEnd { content_index, content, partial });
            }
            Some(ContentBlock::Thinking { thinking, .. }) => {
                let content = thinking.clone();
                self.emit(|partial| AssistantMessageEvent::ThinkingEnd { content_index, content, partial });
            }
            _ => {}
        }
    }

    /// Emit a terminal event with the message stamped with `reason` and its duration.
    pub fn finish(mut self, reason: StopReason, error: Option<String>) {
        self.message.stop_reason = reason;
        if error.is_some() {
            self.message.error_message = error;
        }
        self.message.duration_ms = Some(self.started.elapsed().as_millis() as u64);
        self.finished = true;
        let message = self.message.clone();
        match reason {
            StopReason::Error | StopReason::Aborted => {
                self.sender.push(AssistantMessageEvent::Error { reason, error: message })
            }
            _ => self.sender.push(AssistantMessageEvent::Done { reason, message }),
        }
    }
}

impl Drop for Emitter {
    fn drop(&mut self) {
        if !self.finished {
            self.message.stop_reason = StopReason::Error;
            self.message.error_message = Some("Provider stopped before completing the response".into());
            let error = self.message.clone();
            self.sender.push(AssistantMessageEvent::Error { reason: StopReason::Error, error });
        }
    }
}

#[cfg(test)]
mod tests {
    use futures::StreamExt;

    use super::*;
    use crate::stream::event_channel;

    fn model() -> Model {
        Model { id: "m".into(), api: "faux".into(), provider: "faux".into(), ..Default::default() }
    }

    #[tokio::test]
    async fn delayed_reader_sees_the_exact_partial_at_each_delta() {
        let (sender, stream) = event_channel();
        let mut out = Emitter::new(&model(), sender);
        let mut expected = Vec::new();
        out.start();
        let thinking =
            out.open(ContentBlock::Thinking { thinking: String::new(), thinking_signature: None, redacted: false });
        out.append(thinking, "π", Some("sig"));
        expected.push(out.message().clone());
        out.set_usage(Usage { output: 1, ..Usage::default() });
        out.append(thinking, "?", None);
        expected.push(out.message().clone());
        out.close(thinking);
        let text = out.open(ContentBlock::text(""));
        out.append(text, "a", None);
        expected.push(out.message().clone());
        out.message_mut().response_id = Some("changed".into());
        out.append(text, "🦀", None);
        expected.push(out.message().clone());
        out.message_mut().content[text] = ContentBlock::text("replacement");
        out.append(text, "!", None);
        expected.push(out.message().clone());
        out.close(text);
        out.finish(StopReason::Stop, None);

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
}
