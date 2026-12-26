//! Layout, rendering, scroll borders, and mouse handling.

use super::state::EditorCore;
use super::wrap::word_wrap_line_with_segments;
use crate::component::{
    CURSOR_MARKER, TuiMouseButton, TuiMouseEvent, TuiMouseEventResult, TuiMouseEventType, render_fake_cursor,
};
use crate::components::scroll_view::StyleFn;
use crate::utils::{graphemes, slice_by_column, truncate_to_width_with, visible_width};

/// Inputs for a custom border.
pub struct BorderContext<'a> {
    pub width: usize,
    /// Lines hidden above (top border) or below (bottom border).
    pub hidden_line_count: usize,
    pub border_color: &'a StyleFn,
    pub is_top: bool,
}

impl BorderContext<'_> {
    /// The border the editor draws by default.
    pub fn default_border(&self) -> String {
        let direction = if self.is_top { "\u{2191}" } else { "\u{2193}" };
        let border = if self.hidden_line_count > 0 {
            scroll_border(direction, self.hidden_line_count, self.width)
        } else {
            "\u{2500}".repeat(self.width)
        };
        (self.border_color)(&border)
    }
}

/// Draws a border line in place of the default one. It runs during render, so it must not call
/// back into the editor.
pub type BorderRenderer = Box<dyn FnMut(&BorderContext<'_>) -> String>;

/// A border with a centered `↑ N more` label, shortened to fit narrow widths.
pub fn scroll_border(direction: &str, hidden_line_count: usize, width: usize) -> String {
    let label = format!(" {direction} {hidden_line_count} more ");
    let label_width = visible_width(&label);
    if label_width + 2 <= width {
        let left = (width - label_width) / 2;
        return format!("{}{label}{}", "\u{2500}".repeat(left), "\u{2500}".repeat(width - left - label_width));
    }
    let indicator = format!("\u{2500}\u{2500}\u{2500} {direction} {hidden_line_count} more ");
    let indicator_width = visible_width(&indicator);
    if indicator_width <= width {
        return format!("{indicator}{}", "\u{2500}".repeat(width - indicator_width));
    }
    let ellipsis = &"..."[..width.min(3)];
    format!("{}{ellipsis}", slice_by_column(&indicator, 0, width - ellipsis.len(), true))
}

/// A visual line ready to draw, with the cursor byte offset when it holds the cursor.
struct LayoutLine {
    text: String,
    cursor: Option<usize>,
}

/// `border` with `left` and `right` in place of a `─` at its first and last visible column.
pub fn round_border(border: &str, left: char, right: char) -> String {
    let mut visible: Vec<(usize, char)> = Vec::new();
    let mut chars = border.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        if ch != '\x1b' {
            visible.push((at, ch));
            continue;
        }
        // CSI ends at a final byte; OSC and APC end at BEL or ST.
        match chars.next().map(|(_, kind)| kind) {
            Some('[') => {
                while chars.next_if(|(_, ch)| !('@'..='~').contains(ch)).is_some() {}
                chars.next();
            }
            Some(']' | '_' | 'P') => {
                while let Some((_, ch)) = chars.next() {
                    if ch == '\x07' || (ch == '\x1b' && chars.next_if(|(_, ch)| *ch == '\\').is_some()) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = border.to_string();
    if let Some(&(at, '\u{2500}')) = visible.last() {
        out.replace_range(at..at + '\u{2500}'.len_utf8(), &right.to_string());
    }
    if let Some(&(at, '\u{2500}')) = visible.first() {
        out.replace_range(at..at + '\u{2500}'.len_utf8(), &left.to_string());
    }
    out
}

/// Horizontal padding that fits `width`, and the content width inside it.
fn padding_and_content(padding_x: usize, width: usize) -> (usize, usize) {
    let padding = padding_x.min(width.saturating_sub(1) / 2);
    (padding, width.saturating_sub(padding * 2).max(1))
}

/// The frame around the editor text.
#[derive(Clone, Default)]
pub enum EditorLayout {
    /// Rules above and below the text; [`super::Editor::set_rounded`] rounds them.
    #[default]
    Lines,
    /// A rounded box with a `›` gutter in front of the text.
    Caret(PromptBox),
    /// [`EditorLayout::Caret`] after a blank line, with plain border rules and the scroll position
    /// in the gutter.
    Harbor(PromptBox),
    /// A single left rail without horizontal rules.
    Rail,
    /// A blank row on each side of the input, with optional metadata inside the bottom rule.
    Spaced { rail: bool, metadata: Option<String> },
}

/// Styles and placeholder of a caret or harbor box.
#[derive(Clone)]
pub struct PromptBox {
    /// Styles the `›` in the gutter.
    pub marker: StyleFn,
    /// Styles the placeholder and the scroll arrows in the gutter.
    pub muted: StyleFn,
    /// Shown while the editor is empty.
    pub placeholder: String,
}

const GUTTER_MARKER: &str = "\u{203a}";
const GUTTER_WIDTH: usize = 2;
/// Two borders, a gutter, a text column, and a column for the cursor.
const MIN_BOX_WIDTH: usize = 6;

/// Where the text sits in the rendered editor.
struct Geometry {
    /// Columns before the text.
    left: usize,
    content_width: usize,
    /// Columns after the text.
    right: usize,
    /// Rows before the first text row.
    top: usize,
}

impl EditorCore {
    /// Visible text rows: 30% of the terminal height, at least 5.
    pub fn max_visible_lines(&self) -> usize {
        ((self.terminal_rows() as f64 * 0.3).floor() as usize).max(5)
    }

    /// The caret or harbor box when `width` fits one, and whether it is a harbor.
    fn prompt_box(&self, width: usize) -> Option<(&PromptBox, bool)> {
        match &self.layout {
            EditorLayout::Caret(prompt) if width >= MIN_BOX_WIDTH => Some((prompt, false)),
            EditorLayout::Harbor(prompt) if width >= MIN_BOX_WIDTH => Some((prompt, true)),
            _ => None,
        }
    }

    fn geometry(&self, width: usize) -> Geometry {
        if width >= 4 {
            match &self.layout {
                EditorLayout::Rail => return Geometry { left: 2, content_width: width - 2, right: 0, top: 0 },
                EditorLayout::Spaced { rail, .. } => {
                    let left = 1 + usize::from(*rail);
                    return Geometry { left, content_width: width - left, right: 0, top: 2 };
                }
                _ => {}
            }
        }
        match self.prompt_box(width) {
            Some((_, harbor)) => {
                let padding = self.padding_x.max(1).min((width - MIN_BOX_WIDTH) / 2);
                let content_width = width - 2 - GUTTER_WIDTH - padding * 2;
                Geometry {
                    left: 1 + padding + GUTTER_WIDTH,
                    content_width,
                    right: padding + 1,
                    top: 1 + usize::from(harbor),
                }
            }
            None => {
                let (padding, content_width) = padding_and_content(self.padding_x, width);
                Geometry { left: padding, content_width, right: padding, top: 1 }
            }
        }
    }

    fn layout_text(&self, width: usize) -> Vec<LayoutLine> {
        if self.is_editor_empty() {
            return vec![LayoutLine { text: String::new(), cursor: Some(0) }];
        }
        let mut layout = Vec::new();
        for (index, line) in self.state.lines.iter().enumerate() {
            let is_current = index == self.state.cursor_line;
            if visible_width(line) <= width {
                layout.push(LayoutLine { text: line.clone(), cursor: is_current.then_some(self.state.cursor_col) });
                continue;
            }
            let segments = self.graphemes(line);
            let chunks = word_wrap_line_with_segments(line, width, Some(&segments));
            let last = chunks.len() - 1;
            for (chunk_index, chunk) in chunks.into_iter().enumerate() {
                let col = self.state.cursor_col;
                // A non-last chunk holds the cursor only before its end; the last takes the rest.
                let has_cursor =
                    is_current && col >= chunk.start_index && (chunk_index == last || col < chunk.end_index);
                let cursor = has_cursor.then(|| (col - chunk.start_index).min(chunk.text.len()));
                layout.push(LayoutLine { text: chunk.text, cursor });
            }
        }
        layout
    }

    fn render_border(&mut self, width: usize, hidden_line_count: usize, is_top: bool) -> String {
        let border_color = self.border_color();
        let boxed = self.prompt_box(width).map(|(_, harbor)| harbor);
        let harbor = boxed == Some(true);
        let hidden_line_count = if harbor { 0 } else { hidden_line_count };
        let context = BorderContext { width, hidden_line_count, border_color: &border_color, is_top };
        let renderer = if is_top { &mut self.top_border } else { &mut self.bottom_border };
        let border = match renderer {
            Some(renderer) if !harbor => renderer(&context),
            _ => context.default_border(),
        };
        match (self.rounded || boxed.is_some(), is_top) {
            (false, _) => border,
            (true, true) => round_border(&border, '\u{256d}', '\u{256e}'),
            (true, false) => round_border(&border, '\u{2570}', '\u{256f}'),
        }
    }

    /// The left and right padding of a text row; the right one is a column shorter when the
    /// cursor stands in it. A rounded editor draws a side bar in the outer padding columns.
    fn row_sides(&self, padding_x: usize, cursor_in_padding: bool) -> (String, String) {
        let spaces = |count: usize| " ".repeat(count);
        let right_width = padding_x - usize::from(cursor_in_padding);
        if !self.rounded || padding_x == 0 {
            return (spaces(padding_x), spaces(right_width));
        }
        let bar = (self.border_color())("\u{2502}");
        let right = match right_width {
            0 => String::new(),
            width => format!("{}{bar}", spaces(width - 1)),
        };
        (format!("{bar}{}", spaces(padding_x - 1)), right)
    }

    /// The sides of a text row in a caret or harbor box: border, padding, and the gutter, which
    /// holds `›` on the first text row and, in a harbor, arrows where rows are hidden.
    fn box_row_sides(&self, geometry: &Geometry, gutter: Option<String>, cursor_in_padding: bool) -> (String, String) {
        let bar = (self.border_color())("\u{2502}");
        let padding = geometry.right - 1;
        let gutter = gutter.unwrap_or_else(|| " ".repeat(GUTTER_WIDTH));
        let left = format!("{bar}{}{gutter}", " ".repeat(padding));
        let right = format!("{}{bar}", " ".repeat(padding - usize::from(cursor_in_padding)));
        (left, right)
    }

    fn gutter(
        &self,
        prompt: &PromptBox,
        harbor: bool,
        row: usize,
        visible_index: usize,
        visible_count: usize,
        below: usize,
    ) -> Option<String> {
        if row == 0 {
            return Some(format!("{} ", (prompt.marker)(GUTTER_MARKER)));
        }
        if !harbor {
            return None;
        }
        if visible_index == 0 {
            return Some(format!("{} ", (prompt.muted)("\u{2191}")));
        }
        (visible_index + 1 == visible_count && below > 0).then(|| format!("{} ", (prompt.muted)("\u{2193}")))
    }

    /// The placeholder of an empty box with the cursor on its first cell, cut to `width`.
    fn render_placeholder(&self, prompt: &PromptBox, width: usize, marker: &str) -> Option<(String, usize)> {
        let placeholder = truncate_to_width_with(&prompt.placeholder, width, "", false);
        let first = graphemes(&placeholder).next()?;
        let rest = &placeholder[first.len()..];
        let display = format!("{marker}{}{}", render_fake_cursor(first), (prompt.muted)(rest));
        Some((display, visible_width(&placeholder)))
    }

    pub fn render(&mut self, width: usize) -> Vec<String> {
        let geometry = self.geometry(width);
        let content_width = geometry.content_width;
        let boxed = self.prompt_box(width).map(|(prompt, harbor)| (prompt.clone(), harbor));
        let has_padding = geometry.right > usize::from(boxed.is_some());
        // Without padding one column is kept free for the cursor; with padding it may overflow.
        let layout_width = content_width.saturating_sub(if has_padding { 0 } else { 1 }).max(1);
        self.last_width = layout_width;

        let layout = self.layout_text(layout_width);
        let max_visible = self.max_visible_lines();
        let cursor_index = layout.iter().position(|line| line.cursor.is_some()).unwrap_or(0);
        if cursor_index < self.scroll_offset {
            self.scroll_offset = cursor_index;
        } else if cursor_index >= self.scroll_offset + max_visible {
            self.scroll_offset = cursor_index + 1 - max_visible;
        }
        self.scroll_offset = self.scroll_offset.min(layout.len().saturating_sub(max_visible));

        let end = (self.scroll_offset + max_visible).min(layout.len());
        let visible = &layout[self.scroll_offset..end];
        self.rendered_visible_line_count = visible.len();
        let below = layout.len() - end;

        let mut result = Vec::new();
        if matches!(boxed, Some((_, true))) {
            result.push(String::new());
        }
        let rail = width >= 4 && matches!(self.layout, EditorLayout::Rail);
        let spaced = width >= 4 && matches!(self.layout, EditorLayout::Spaced { .. });
        let prefix = if rail || spaced {
            Some(if geometry.left == 2 { format!("{} ", (self.border_color())("│")) } else { " ".into() })
        } else {
            None
        };
        if !rail {
            result.push(self.render_border(width, self.scroll_offset, true));
        }
        if spaced {
            result.push(prefix.clone().unwrap_or_default());
        }
        // The hardware cursor marker helps IME placement even while the popup is open.
        let marker = if self.focused { CURSOR_MARKER } else { "" };
        let mut placeholder = match &boxed {
            Some((prompt, _)) if self.is_editor_empty() => self.render_placeholder(prompt, content_width, marker),
            _ => None,
        };
        for (visible_index, line) in visible.iter().enumerate() {
            let mut display = line.text.clone();
            let mut line_width = visible_width(&line.text);
            let mut cursor_in_padding = false;
            if let Some((text, width)) = placeholder.take() {
                (display, line_width) = (text, width);
            } else if let Some(cursor) = line.cursor {
                let mut cursor = cursor.min(line.text.len());
                while !line.text.is_char_boundary(cursor) {
                    cursor -= 1;
                }
                let (before, after) = line.text.split_at(cursor);
                if let Some(first) = self.graphemes(after).first() {
                    let rest = &after[first.segment.len()..];
                    display = format!("{before}{marker}{}{rest}", render_fake_cursor(first.segment));
                } else {
                    display = format!("{before}{marker}{}", render_fake_cursor(" "));
                    line_width += 1;
                    cursor_in_padding = line_width > content_width && has_padding;
                }
            }
            let fill = " ".repeat(content_width.saturating_sub(line_width));
            let (left, right) = match (&boxed, &prefix) {
                (Some((prompt, harbor)), _) => {
                    let row = self.scroll_offset + visible_index;
                    let gutter = self.gutter(prompt, *harbor, row, visible_index, visible.len(), below);
                    self.box_row_sides(&geometry, gutter, cursor_in_padding)
                }
                (None, Some(prefix)) => (prefix.clone(), String::new()),
                (None, None) => self.row_sides(geometry.left, cursor_in_padding),
            };
            result.push(format!("{left}{display}{fill}{right}"));
        }
        if spaced && let EditorLayout::Spaced { metadata, .. } = &self.layout {
            let prefix = prefix.unwrap_or_default();
            result.push(prefix.clone());
            if let Some(text) = metadata {
                result.push(format!("{prefix}{}", truncate_to_width_with(text, content_width, "", false)));
            }
        }
        if !rail {
            result.push(self.render_border(width, below, false));
        }
        let (left, right) = (" ".repeat(geometry.left), " ".repeat(geometry.right));
        if let Some(line) = self.render_history_search(content_width) {
            result.push(format!("{left}{line}{right}"));
        }

        self.rendered_autocomplete_height = 0;
        if self.autocomplete_mode.is_some()
            && let Some(list) = &self.autocomplete_list
        {
            let lines = list.render(content_width);
            self.rendered_autocomplete_height = lines.len();
            for line in lines {
                let fill = " ".repeat(content_width.saturating_sub(visible_width(&line)));
                result.push(format!("{left}{line}{fill}{right}"));
            }
        }
        result
    }

    pub fn handle_mouse(&mut self, event: &TuiMouseEvent) -> Option<TuiMouseEventResult> {
        let geometry = self.geometry(event.width.max(0) as usize);
        let top = geometry.top as i32;
        let bottom = match &self.layout {
            EditorLayout::Rail if event.width >= 4 => 0,
            EditorLayout::Spaced { metadata, .. } if event.width >= 4 => 2 + i32::from(metadata.is_some()),
            _ => 1,
        };
        let popup_start = top + self.rendered_visible_line_count as i32 + bottom;
        if self.autocomplete_mode.is_some()
            && self.autocomplete_list.is_some()
            && event.y >= popup_start
            && event.y < popup_start + self.rendered_autocomplete_height as i32
        {
            let local = TuiMouseEvent {
                x: event.x - geometry.left as i32,
                y: event.y - popup_start,
                width: geometry.content_width as i32,
                height: self.rendered_autocomplete_height as i32,
                ..event.clone()
            };
            let list = self.autocomplete_list.as_mut()?;
            let (result, selected) = list.handle_mouse(&local);
            if let Some(item) = selected {
                self.accept_completion(&item);
            }
            return result.map(|result| TuiMouseEventResult { focus: true, ..result });
        }

        // Press, drag, and release stay unhandled so the renderer can select text; the click
        // it synthesizes for a press and release in place positions the cursor.
        if event.kind != TuiMouseEventType::Click || event.button != TuiMouseButton::Left {
            return None;
        }
        let focus = TuiMouseEventResult { handled: true, focus: true, ..TuiMouseEventResult::default() };
        if event.y < top || event.y >= top + self.rendered_visible_line_count as i32 {
            return Some(focus);
        }
        let visual_lines = self.build_visual_line_map(self.last_width);
        let index = self.scroll_offset + (event.y - top) as usize;
        let Some(&visual) = visual_lines.get(index) else { return Some(focus) };
        let logical = self.state.lines.get(visual.logical_line).cloned().unwrap_or_default();
        let chunk = &logical[visual.start_col..visual.start_col + visual.length];
        let target_column = (event.x - geometry.left as i32).max(0) as usize;

        let mut column = 0;
        let mut target_index = chunk.len();
        let mut last_index = 0;
        for segment in self.graphemes(chunk) {
            let next_column = column + visible_width(segment.segment);
            last_index = segment.index;
            if target_column < next_column {
                target_index = segment.index;
                break;
            }
            column = next_column;
        }
        let is_last = visual_lines.get(index + 1).is_none_or(|next| next.logical_line != visual.logical_line);
        // A click past the end of a wrapped (non-last) row stays on that row.
        if !is_last && target_index == chunk.len() && !chunk.is_empty() {
            target_index = last_index;
        }

        self.state.cursor_line = visual.logical_line;
        self.set_cursor_col(visual.start_col + target_index);
        self.last_action = None;
        self.exit_history_browsing();
        if self.autocomplete_mode.is_some() {
            self.update_autocomplete();
        }
        Some(focus)
    }
}
