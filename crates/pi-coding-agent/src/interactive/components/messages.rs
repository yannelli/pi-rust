//! Chat message components: user messages and assistant messages with collapsible thinking
//! (upstream `components/user-message.ts` and `components/assistant-message.ts`).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use pi_ai::{AssistantMessage, ContentBlock, StopReason};
use pi_tui::components::markdown::{DefaultTextStyle, MarkdownOptions};
use pi_tui::line_chunks::{ChunkMemo, LineChunks, chunks_len, flatten_chunks};
use pi_tui::{
    Component, Container, Markdown, MouseRegion, MouseResponse, Spacer, Text, TuiMouseButton, TuiMouseEvent,
    TuiMouseEventResult, TuiMouseEventType, component,
};

use super::RenderOptions;
use super::fullscreen_chat::RowCache;
use super::user_frame::UserFrame;
use crate::extension_ui::ChatStyle;
use crate::interactive::message_patches::PatchedMessage;
use crate::markdown_transform::{MarkdownMessageType, MessageMeta, create_markdown_transform};
use crate::theme::{ThemeBg, ThemeColor, theme};

const OSC133_ZONE_START: &str = "\x1b]133;A\x07";
const OSC133_ZONE_END: &str = "\x1b]133;B\x07";
const OSC133_ZONE_FINAL: &str = "\x1b]133;C\x07";

/// Mark the lines as one prompt zone for terminals that support OSC 133 jumps.
fn mark_zone(mut lines: Vec<String>) -> Vec<String> {
    if let Some(first) = lines.first_mut() {
        first.insert_str(0, OSC133_ZONE_START);
    }
    if let Some(last) = lines.last_mut() {
        last.insert_str(0, &format!("{OSC133_ZONE_END}{OSC133_ZONE_FINAL}"));
    }
    lines
}

/// The byte offset of visible column `column` in `line`, past escape sequences before it.
fn column_offset(line: &str, column: usize) -> usize {
    let mut seen = 0;
    let mut chars = line.char_indices().peekable();
    while let Some(&(at, ch)) = chars.peek() {
        if ch == '\x1b' {
            chars.next();
            if chars.next_if(|(_, ch)| *ch == '[').is_some() {
                while chars.next_if(|(_, ch)| !('@'..='~').contains(ch)).is_some() {}
            }
            chars.next();
            continue;
        }
        if seen >= column {
            return at;
        }
        seen += pi_tui::visible_width(&ch.to_string());
        chars.next();
    }
    line.len()
}

/// `prefix` at column `pad` of the first line with text, and as many spaces on the others.
fn prefix_lines(lines: Vec<String>, prefix: &str, pad: usize) -> Vec<String> {
    let indent = " ".repeat(pi_tui::visible_width(prefix));
    let first = lines.iter().position(|line| !pi_tui::utils::strip_terminal_sequences(line).trim().is_empty());
    lines
        .into_iter()
        .enumerate()
        .map(|(index, mut line)| {
            let offset = column_offset(&line, pad);
            line.insert_str(offset, if Some(index) == first { prefix } else { &indent });
            line
        })
        .collect()
}

/// Renders `child` narrower by the prefix width and puts the prefix in front.
struct Prefixed {
    child: Rc<RefCell<Markdown>>,
    prefix: String,
    pad: usize,
    memo: ChunkMemo,
}

impl Component for Prefixed {
    fn render(&mut self, width: usize) -> Vec<String> {
        let mut chunks = Vec::new();
        self.render_chunks(width, &mut chunks);
        flatten_chunks(chunks)
    }

    fn render_chunks(&mut self, width: usize, out: &mut LineChunks) {
        let prefix_width = pi_tui::visible_width(&self.prefix);
        if width <= prefix_width + self.pad + 1 {
            return self.child.borrow_mut().render_chunks(width, out);
        }
        let mut child = Vec::new();
        self.child.borrow_mut().render_chunks(width - prefix_width, &mut child);
        let (prefix, pad) = (&self.prefix, self.pad);
        out.push(self.memo.get(child, |chunks| prefix_lines(flatten_chunks(chunks.to_vec()), prefix, pad)));
    }

    fn invalidate(&mut self) {
        self.memo.clear();
        self.child.borrow_mut().invalidate();
    }
}

fn fg_style(color: ThemeColor) -> pi_tui::components::StyleFn {
    Rc::new(move |text: &str| theme().fg(color, text))
}

/// A user message: Markdown on the user message background.
pub struct UserMessageComponent {
    markdown: Markdown,
    meta: Option<MessageMeta>,
    patch: Option<PatchedMessage>,
    pad: usize,
    style: ChatStyle,
    /// The prefixed lines marked as one OSC 133 zone, and whether they carry the prefix.
    zone: ChunkMemo,
    zone_prefixed: bool,
    pub(super) row_cache: RowCache,
}

impl UserMessageComponent {
    pub fn new(text: &str, options: &RenderOptions) -> Self {
        Self::with_meta(text, options, None)
    }

    /// A message replayed from the session entry `meta`, which Markdown transformers receive.
    pub fn with_meta(text: &str, options: &RenderOptions, meta: Option<MessageMeta>) -> Self {
        let style = DefaultTextStyle {
            color: Some(fg_style(ThemeColor::UserMessageText)),
            bg_color: Some(Rc::new(|text: &str| theme().bg(ThemeBg::UserMessageBg, text))),
            ..DefaultTextStyle::default()
        };
        let markdown_options = MarkdownOptions {
            preserve_ordered_list_markers: true,
            preserve_backslash_escapes: true,
            transform: Some(create_markdown_transform(
                MarkdownMessageType::User,
                || false,
                options.transformers.clone(),
                meta.clone(),
            )),
            ..MarkdownOptions::default()
        };
        let mut markdown =
            Markdown::new(text, options.output_pad, 1, options.markdown_theme.clone(), Some(style), markdown_options);
        if options.chat_style.user_message_style.is_some() {
            markdown.set_padding(0, 0);
        }
        Self {
            markdown,
            meta,
            patch: None,
            pad: options.output_pad,
            style: options.chat_style.clone(),
            zone: ChunkMemo::default(),
            zone_prefixed: false,
            row_cache: RowCache::default(),
        }
    }

    pub(in crate::interactive) fn extension_row(&self) -> serde_json::Value {
        serde_json::json!({
            "kind": "user", "text": self.markdown.text(), "pad": self.pad,
            "messageId": self.meta.as_ref().map(|m| &m.id), "timestamp": self.meta.as_ref().map(|m| &m.timestamp)
        })
    }

    pub(in crate::interactive) fn set_patch(&mut self, patch: Option<PatchedMessage>) {
        self.patch = patch;
        self.row_cache.clear();
    }

    pub fn set_chat_style(&mut self, style: ChatStyle) {
        if style.user_message_style.is_some() {
            self.markdown.set_padding(0, 0);
        } else {
            self.markdown.set_padding(self.pad, 1);
        }
        self.style = style;
        self.invalidate();
    }
}

impl Component for UserMessageComponent {
    fn render(&mut self, width: usize) -> Vec<String> {
        let mut chunks = Vec::new();
        self.render_chunks(width, &mut chunks);
        flatten_chunks(chunks)
    }

    fn render_chunks(&mut self, width: usize, out: &mut LineChunks) {
        if let Some(patch) = &mut self.patch
            && let Some(lines) = patch.render(
                width,
                self.meta.as_ref(),
                || serde_json::json!({"text": self.markdown.text(), "pad": self.pad}),
            )
        {
            out.push(lines);
            return;
        }
        let prefix = self.style.user_prefix.as_deref().unwrap_or_default();
        if let Some(style) = self.style.user_message_style {
            let frame = UserFrame::new(style, width, prefix);
            let lines = frame.decorate(self.markdown.render(frame.content_width()));
            out.push(Rc::new(mark_zone(lines)));
            return;
        }
        let prefix_width = pi_tui::visible_width(prefix);
        let prefixed = !prefix.is_empty() && width > prefix_width + self.pad + 1;
        if prefixed != self.zone_prefixed {
            self.zone.clear();
            self.zone_prefixed = prefixed;
        }
        let mut child = Vec::with_capacity(1);
        self.markdown.render_chunks(if prefixed { width - prefix_width } else { width }, &mut child);
        let pad = self.pad;
        out.push(self.zone.get(child, |chunks| {
            let lines = flatten_chunks(chunks.to_vec());
            mark_zone(if prefixed { prefix_lines(lines, prefix, pad) } else { lines })
        }));
    }

    fn invalidate(&mut self) {
        self.row_cache.clear();
        if let Some(patch) = &mut self.patch {
            patch.invalidate();
        }
        self.zone.clear();
        self.markdown.invalidate();
    }
}

/// A Markdown block of the last update. The next update reuses it at the same position for the
/// same kind of content, so a streamed answer keeps the blocks it already rendered, also once the
/// stream ends.
struct MarkdownSlot {
    kind: MarkdownMessageType,
    markdown: Rc<RefCell<Markdown>>,
}

/// A complete or streaming assistant message. Clicking a thinking block toggles it.
pub struct AssistantMessageComponent {
    content: Container,
    patch: Option<PatchedMessage>,
    options: RenderOptions,
    hide_thinking_block: bool,
    hidden_thinking_label: String,
    last_message: Option<AssistantMessage>,
    has_tool_calls: bool,
    /// Shared with the Markdown transforms, which read it on each render.
    is_streaming: Rc<Cell<bool>>,
    markdown_slots: Vec<MarkdownSlot>,
    meta: Option<MessageMeta>,
    /// What `message_display` handlers show in place of the text blocks.
    display_text: Option<String>,
    overrides: HashMap<usize, bool>,
    thinking_runs: usize,
    /// A thinking run clicked during mouse dispatch, applied once dispatch returns.
    pending_toggle: Rc<Cell<Option<(usize, bool)>>>,
    pub(super) row_cache: RowCache,
    /// The content lines marked as one OSC 133 zone.
    zone: ChunkMemo,
}

impl AssistantMessageComponent {
    pub fn new(
        message: Option<&AssistantMessage>,
        hide_thinking_block: bool,
        hidden_thinking_label: &str,
        options: RenderOptions,
    ) -> Self {
        Self::with_meta(message, hide_thinking_block, hidden_thinking_label, options, None)
    }

    /// A message replayed from the session entry `meta`, which Markdown transformers receive.
    pub fn with_meta(
        message: Option<&AssistantMessage>,
        hide_thinking_block: bool,
        hidden_thinking_label: &str,
        options: RenderOptions,
        meta: Option<MessageMeta>,
    ) -> Self {
        let mut component = Self {
            content: Container::new(),
            patch: None,
            options,
            hide_thinking_block,
            hidden_thinking_label: hidden_thinking_label.to_string(),
            last_message: None,
            has_tool_calls: false,
            is_streaming: Rc::default(),
            markdown_slots: Vec::new(),
            meta,
            display_text: None,
            overrides: HashMap::new(),
            thinking_runs: 0,
            pending_toggle: Rc::default(),
            row_cache: RowCache::default(),
            zone: ChunkMemo::default(),
        };
        if let Some(message) = message {
            component.update_content(message, false);
        }
        component
    }

    pub(in crate::interactive) fn set_patch(&mut self, patch: Option<PatchedMessage>) {
        self.patch = patch;
        self.row_cache.clear();
    }

    /// The thinking toggle; showing also opens the runs that collapsed thinking closed.
    pub fn set_hide_thinking_block(&mut self, hide: bool) {
        self.hide_thinking_block = hide;
        self.overrides.clear();
        if !hide && self.options.chat_style.collapse_thinking {
            self.overrides.extend((0..self.thinking_runs).map(|index| (index, false)));
        }
        self.rebuild();
    }

    pub fn set_hidden_thinking_label(&mut self, label: &str) {
        self.hidden_thinking_label = label.to_string();
        self.rebuild();
    }

    /// Builds the message again with `style`.
    pub fn set_chat_style(&mut self, style: ChatStyle) {
        self.options.chat_style = style;
        self.rebuild();
    }

    pub fn set_output_pad(&mut self, padding: usize) {
        self.options.output_pad = padding;
        // Markdown takes its padding at construction.
        self.markdown_slots.clear();
        self.rebuild();
    }

    pub(in crate::interactive) fn extension_row(&self) -> serde_json::Value {
        serde_json::json!({
            "kind": "assistant", "displayText": self.display_text, "message": self.last_message, "streaming": self.is_streaming.get(),
            "hide": self.hide_thinking_block, "label": self.hidden_thinking_label, "pad": self.options.output_pad,
            "messageId": self.meta.as_ref().map(|m| &m.id), "timestamp": self.meta.as_ref().map(|m| &m.timestamp)
        })
    }

    /// The message last drawn.
    pub fn message(&self) -> Option<&AssistantMessage> {
        self.last_message.as_ref()
    }

    /// Show `text` in place of the message text; the message itself stays unchanged.
    pub fn set_display_text(&mut self, text: Option<String>) {
        if self.display_text != text {
            self.display_text = text;
            self.rebuild();
        }
    }

    fn rebuild(&mut self) {
        if let Some(message) = self.last_message.take() {
            let streaming = self.is_streaming.get();
            self.update_content(&message, streaming);
        }
    }

    /// The Markdown of the next block: the one at this position in the last update when it shows
    /// the same kind of content, otherwise a new one.
    fn markdown(
        &mut self,
        previous: &mut [Option<MarkdownSlot>],
        text: &str,
        kind: MarkdownMessageType,
        style: Option<DefaultTextStyle>,
    ) -> Rc<RefCell<Markdown>> {
        let reused =
            previous.get_mut(self.markdown_slots.len()).and_then(|slot| slot.take_if(|slot| slot.kind == kind));
        let markdown = match reused {
            Some(slot) => {
                slot.markdown.borrow_mut().set_text(text);
                slot.markdown
            }
            None => {
                let streaming = self.is_streaming.clone();
                let transformers = self.options.transformers.clone();
                let transform =
                    create_markdown_transform(kind, move || streaming.get(), transformers, self.meta.clone());
                let options = MarkdownOptions { transform: Some(transform), ..MarkdownOptions::default() };
                let theme = self.options.markdown_theme.clone();
                component(Markdown::new(text, self.options.output_pad, 0, theme, style, options))
            }
        };
        self.markdown_slots.push(MarkdownSlot { kind, markdown: markdown.clone() });
        markdown
    }

    pub fn update_content(&mut self, message: &AssistantMessage, is_streaming: bool) {
        self.row_cache.clear();
        if let Some(patch) = &mut self.patch {
            patch.invalidate();
        }
        self.is_streaming.set(is_streaming);
        self.content.clear();
        let mut previous: Vec<Option<MarkdownSlot>> =
            std::mem::take(&mut self.markdown_slots).into_iter().map(Some).collect();
        // Spacers go in right before the next visible block: one before the first, and one after
        // each visible thinking run that more visible content follows (upstream #11402).
        let mut needs_spacer = true;
        let add_visible = |content: &mut Container, needs_spacer: &mut bool, child: pi_tui::ComponentRef| {
            if std::mem::take(needs_spacer) {
                content.add_child(component(Spacer::new(1)));
            }
            content.add_child(child);
        };
        let pad = self.options.output_pad;
        let style = self.options.chat_style.clone();
        let mut prefix = style.assistant_prefix.clone();
        let mut run_index = 0;
        let mut i = 0;
        // The display text takes the place of the first text block and hides the others.
        let mut display = self.display_text.clone();
        while i < message.content.len() {
            match &message.content[i] {
                ContentBlock::Text { text, .. } if !text.trim().is_empty() => {
                    let shown = match (&self.display_text, display.take()) {
                        (None, _) => Some(text.trim().to_string()),
                        (Some(_), replacement) => replacement.filter(|text| !text.trim().is_empty()),
                    };
                    if let Some(shown) = shown {
                        let markdown = self.markdown(&mut previous, shown.trim(), MarkdownMessageType::Assistant, None);
                        let child: pi_tui::ComponentRef = match prefix.take() {
                            Some(prefix) => {
                                component(Prefixed { child: markdown, prefix, pad, memo: ChunkMemo::default() })
                            }
                            None => markdown,
                        };
                        add_visible(&mut self.content, &mut needs_spacer, child);
                    }
                    i += 1;
                }
                ContentBlock::Thinking { .. } => {
                    let mut blocks = Vec::new();
                    while let Some(ContentBlock::Thinking { thinking, .. }) = message.content.get(i) {
                        if !thinking.trim().is_empty() {
                            blocks.push(thinking.trim().to_string());
                        }
                        i += 1;
                    }
                    if blocks.is_empty() {
                        continue;
                    }
                    let index = run_index;
                    run_index += 1;
                    // With collapsed thinking only the run being written stays open.
                    let writing = is_streaming && i >= message.content.len();
                    let collapsed = self.hide_thinking_block || (style.collapse_thinking && !writing);
                    let hidden = self.overrides.get(&index).copied().unwrap_or(collapsed);
                    // A hidden run with an empty label renders nothing, not even spacing.
                    if hidden && self.hidden_thinking_label.trim().is_empty() {
                        continue;
                    }
                    let body: pi_tui::ComponentRef = if hidden {
                        let label = theme().italic(&theme().fg(ThemeColor::ThinkingText, &self.hidden_thinking_label));
                        component(Text::new(&label, pad, 0))
                    } else {
                        let style = DefaultTextStyle {
                            color: Some(fg_style(ThemeColor::ThinkingText)),
                            italic: true,
                            ..DefaultTextStyle::default()
                        };
                        self.markdown(
                            &mut previous,
                            &blocks.join("\n\n"),
                            MarkdownMessageType::AssistantThinking,
                            Some(style),
                        )
                    };
                    let pending = self.pending_toggle.clone();
                    let region = MouseRegion::new(body, move |event| {
                        if event.kind != TuiMouseEventType::Click || event.button != TuiMouseButton::Left {
                            return None;
                        }
                        pending.set(Some((index, !hidden)));
                        Some(TuiMouseEventResult::handled())
                    });
                    add_visible(&mut self.content, &mut needs_spacer, component(region));
                    needs_spacer = true;
                }
                _ => i += 1,
            }
        }

        self.thinking_runs = run_index;
        self.has_tool_calls = message.content.iter().any(|block| matches!(block, ContentBlock::ToolCall(_)));
        let error_line = |text: &str| component(Text::new(&theme().fg(ThemeColor::Error, text), pad, 0));
        if message.stop_reason == StopReason::Length {
            self.content.add_child(component(Spacer::new(1)));
            self.content.add_child(error_line("Response was truncated before completion."));
        } else if !self.has_tool_calls {
            let error = message.error_message.as_deref();
            let text = match message.stop_reason {
                StopReason::Aborted => Some(match error.filter(|e| *e != "Request was aborted") {
                    Some(error) => error.to_string(),
                    None => "Operation aborted".to_string(),
                }),
                StopReason::Error => Some(format!("Error: {}", error.unwrap_or("Unknown error"))),
                _ => None,
            };
            if let Some(text) = text {
                self.content.add_child(component(Spacer::new(1)));
                self.content.add_child(error_line(&text));
            }
        }
        self.last_message = Some(message.clone());
    }
}

impl Component for AssistantMessageComponent {
    fn render(&mut self, width: usize) -> Vec<String> {
        let mut chunks = Vec::new();
        self.render_chunks(width, &mut chunks);
        flatten_chunks(chunks)
    }

    fn render_chunks(&mut self, width: usize, out: &mut LineChunks) {
        if let Some(patch) = &mut self.patch
            && self.thinking_runs > 0
            && self.overrides.is_empty()
            && self.display_text.is_none()
            && !self.hide_thinking_block
            && !self.options.chat_style.collapse_thinking
            && let Some(message) = &self.last_message
            && let Some(lines) = patch.render(width, self.meta.as_ref(), || {
                serde_json::json!({
                    "message": message, "streaming": self.is_streaming.get(),
                    "label": self.hidden_thinking_label, "pad": self.options.output_pad,
                })
            })
        {
            out.push(lines);
            return;
        }
        if self.has_tool_calls {
            return self.content.render_chunks(width, out);
        }
        let mut chunks = Vec::with_capacity(self.content.children.len());
        self.content.render_chunks(width, &mut chunks);
        if chunks_len(&chunks) > 0 {
            out.push(self.zone.get(chunks, |chunks| mark_zone(flatten_chunks(chunks.to_vec()))));
        }
    }

    fn handle_mouse(&mut self, event: &TuiMouseEvent) -> Option<MouseResponse> {
        let response = self.content.handle_mouse(event);
        if let Some((index, hidden)) = self.pending_toggle.take() {
            self.overrides.insert(index, hidden);
            self.rebuild();
        }
        response
    }

    fn invalidate(&mut self) {
        self.content.invalidate();
        self.rebuild();
    }

    fn container_children(&self) -> Option<Vec<pi_tui::ComponentRef>> {
        Some(self.content.children.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use pi_tui::utils::strip_terminal_sequences;

    use super::*;
    use crate::markdown_transform::MarkdownTransformer;

    type Captured = Arc<Mutex<Vec<(MarkdownMessageType, Option<String>, Option<String>)>>>;

    fn capturing_options() -> (RenderOptions, Captured) {
        let captured = Captured::default();
        let sink = captured.clone();
        let capture: MarkdownTransformer = Arc::new(move |_, context| {
            let seen = (context.message_type, context.message_id.clone(), context.timestamp.clone());
            sink.lock().unwrap().push(seen);
            None
        });
        (RenderOptions { transformers: vec![capture], ..RenderOptions::default() }, captured)
    }

    fn meta() -> Option<MessageMeta> {
        Some(MessageMeta { id: "entry-abc".into(), timestamp: "2025-01-15T10:30:00.000Z".into() })
    }

    #[test]
    fn passes_persisted_entry_identity_to_transformers_and_leaves_live_messages_without() {
        let (options, captured) = capturing_options();
        UserMessageComponent::with_meta("restored", &options, meta()).render(80);
        UserMessageComponent::new("live", &options).render(80);
        let restored = (Some("entry-abc".to_string()), Some("2025-01-15T10:30:00.000Z".to_string()));
        assert_eq!(
            *captured.lock().unwrap(),
            [
                (MarkdownMessageType::User, restored.0.clone(), restored.1.clone()),
                (MarkdownMessageType::User, None, None)
            ]
        );

        let (options, captured) = capturing_options();
        let message = AssistantMessage {
            content: vec![
                ContentBlock::Thinking { thinking: "hmm".into(), thinking_signature: None, redacted: false },
                ContentBlock::Text { text: "answer".into(), text_signature: None },
            ],
            ..AssistantMessage::default()
        };
        AssistantMessageComponent::with_meta(Some(&message), false, "Thinking...", options, meta()).render(80);
        let kinds = [MarkdownMessageType::AssistantThinking, MarkdownMessageType::Assistant];
        let expected: Vec<_> = kinds.into_iter().map(|kind| (kind, restored.0.clone(), restored.1.clone())).collect();
        assert_eq!(*captured.lock().unwrap(), expected);
    }

    fn thinking_then(next: ContentBlock, stop_reason: StopReason) -> AssistantMessage {
        let thinking =
            ContentBlock::Thinking { thinking: "reasoning".into(), thinking_signature: None, redacted: false };
        AssistantMessage { content: vec![thinking, next], stop_reason, ..AssistantMessage::default() }
    }

    fn rows(message: &AssistantMessage, label: &str) -> Vec<String> {
        let mut component = AssistantMessageComponent::new(Some(message), true, label, RenderOptions::default());
        component.render(80).iter().map(|line| strip_terminal_sequences(line).trim().to_string()).collect()
    }

    // Upstream #11402: hidden thinking with an empty label drew blank rows.
    #[test]
    fn hidden_thinking_with_an_empty_label_renders_no_rows() {
        let call = pi_ai::ToolCall {
            id: "tool-1".into(),
            name: "read".into(),
            arguments: serde_json::from_value(serde_json::json!({"path": "file.txt"})).unwrap(),
            ..pi_ai::ToolCall::default()
        };
        let tool = thinking_then(ContentBlock::ToolCall(call), StopReason::ToolUse);
        assert!(rows(&tool, "").is_empty());
        let text = thinking_then(ContentBlock::text("answer"), StopReason::Stop);
        assert_eq!(rows(&text, ""), ["", "answer"]);
        assert_eq!(rows(&text, "Thinking..."), ["", "Thinking...", "", "answer"]);
    }

    #[test]
    fn display_text_replaces_the_text_blocks_and_keeps_the_message() {
        let mut message = thinking_then(ContentBlock::text("first"), StopReason::Stop);
        message.content.push(ContentBlock::text("second"));
        let mut component =
            AssistantMessageComponent::new(Some(&message), true, "Thinking...", RenderOptions::default());
        component.set_display_text(Some("shown".into()));
        let drawn: Vec<String> =
            component.render(80).iter().map(|line| strip_terminal_sequences(line).trim().to_string()).collect();
        assert_eq!(drawn, ["", "Thinking...", "", "shown"]);
        assert_eq!(component.message(), Some(&message));
    }

    fn styled() -> RenderOptions {
        let chat_style = ChatStyle {
            user_prefix: Some("› ".into()),
            assistant_prefix: Some("● ".into()),
            collapse_thinking: true,
            ..ChatStyle::default()
        };
        RenderOptions { chat_style, ..RenderOptions::default() }
    }

    fn plain(lines: Vec<String>) -> Vec<String> {
        lines.iter().map(|line| strip_terminal_sequences(line).trim_end().to_string()).collect()
    }

    #[test]
    fn chat_style_prefixes_the_first_line_and_indents_the_rest() {
        let mut user = UserMessageComponent::new("hello\n\nthere", &styled());
        let lines = user.render(30);
        assert!(lines.iter().all(|line| pi_tui::visible_width(line) == 30), "{lines:?}");
        assert_eq!(plain(lines), ["", " › hello", "", "   there", ""]);
        user.set_chat_style(ChatStyle::default());
        assert_eq!(plain(user.render(30))[1], " hello");

        let text = thinking_then(ContentBlock::text("answer"), StopReason::Stop);
        let mut done = AssistantMessageComponent::new(Some(&text), false, "∴ Thought", styled());
        assert_eq!(plain(done.render(30)), ["", " ∴ Thought", "", " ● answer"]);
        done.set_chat_style(ChatStyle::default());
        assert_eq!(plain(done.render(30)), ["", " reasoning", "", " answer"]);
    }

    #[test]
    fn collapsed_thinking_keeps_the_run_being_written_open() {
        let thinking =
            ContentBlock::Thinking { thinking: "planning".into(), thinking_signature: None, redacted: false };
        let partial = AssistantMessage { content: vec![thinking], ..AssistantMessage::default() };
        let mut streaming = AssistantMessageComponent::new(None, false, "∴ Thought", styled());
        streaming.update_content(&partial, true);
        assert_eq!(plain(streaming.render(30)), ["", " planning"]);
        streaming.update_content(&partial, false);
        assert_eq!(plain(streaming.render(30)), ["", " ∴ Thought"]);
        streaming.set_hide_thinking_block(true);
        streaming.set_hide_thinking_block(false);
        assert_eq!(plain(streaming.render(30)), ["", " planning"], "the toggle opens collapsed runs");
    }

    #[test]
    fn shared_chunks_match_render_and_stay_shared_while_unchanged() {
        let message = thinking_then(ContentBlock::text("an **answer** with\n\n- a list"), StopReason::Stop);
        let mut component = AssistantMessageComponent::new(Some(&message), false, "∴ Thought", styled());
        let chunks = |component: &mut AssistantMessageComponent, width: usize| {
            let mut out = Vec::new();
            component.render_chunks(width, &mut out);
            out
        };
        let check = |component: &mut AssistantMessageComponent, width: usize| {
            let first = chunks(component, width);
            assert_eq!(flatten_chunks(first.clone()), component.render(width), "width {width}");
            let again = chunks(component, width);
            assert!(first.len() == again.len() && first.iter().zip(&again).all(|(a, b)| Rc::ptr_eq(a, b)));
        };
        check(&mut component, 80);
        check(&mut component, 30);
        component.set_hide_thinking_block(true);
        check(&mut component, 80);
        component.set_chat_style(ChatStyle::default());
        check(&mut component, 80);
        component.invalidate();
        check(&mut component, 80);
    }

    // Upstream #10971.
    #[test]
    fn reuses_its_markdown_across_streaming_and_its_end_and_renders_like_a_new_component_after_a_theme_change() {
        let _state = crate::theme::tests::global_state();
        let streaming = Arc::new(Mutex::new(Vec::new()));
        let seen = streaming.clone();
        let record: MarkdownTransformer = Arc::new(move |_, context| {
            seen.lock().unwrap().push(context.is_streaming);
            None
        });
        let options = RenderOptions { transformers: vec![record], ..RenderOptions::default() };
        let code = "```ts\nconst a = 1;\n```";
        let message = |text: &str| AssistantMessage {
            content: vec![
                ContentBlock::Thinking {
                    thinking: "Thinking with **bold** text".into(),
                    thinking_signature: None,
                    redacted: false,
                },
                ContentBlock::Text { text: text.into(), text_signature: None },
            ],
            ..AssistantMessage::default()
        };
        let mut component = AssistantMessageComponent::new(None, false, "Thinking...", options);
        let calls = crate::highlight::highlight_calls();
        component.update_content(&message(code), true);
        component.render(80);
        let done = message(&format!("{code}\n\nThe end."));
        component.update_content(&done, false);
        component.render(80);
        assert_eq!(crate::highlight::highlight_calls() - calls, 1);
        assert_eq!(streaming.lock().unwrap().last(), Some(&false));

        crate::theme::init_theme(Some("light"), false);
        let (reused, fresh) = crate::theme::tests::with_stable_theme(|| {
            component.invalidate();
            let mut fresh = AssistantMessageComponent::new(Some(&done), false, "Thinking...", RenderOptions::default());
            (component.render(80), fresh.render(80))
        });
        assert_eq!(reused, fresh);
    }
}
