//! Fullscreen chat rows share their last measured lines with search, selection and paint.

use std::cell::RefCell;
use std::rc::Rc;

use pi_tui::line_chunks::{LineChunks, chunks_len, flatten_chunks};
use pi_tui::{Component, ComponentRef, Container, MouseResponse, ScrollViewHandle, TuiMouseEvent};

use super::{AssistantMessageComponent, ToolExecutionComponent, UserMessageComponent};

/// Lives on the row so insertions, removals and session switches cannot alias cached output.
#[derive(Default)]
pub(super) struct RowCache {
    revision: u64,
    width: usize,
    height: usize,
    chunks: LineChunks,
}

impl RowCache {
    pub(super) fn clear(&mut self) {
        self.revision += 1;
        self.width = 0;
        self.chunks.clear();
    }
}

pub(in crate::interactive) fn row_revision(row: &mut dyn Component) -> Option<u64> {
    row_cache(row).map(|cache| cache.revision)
}

fn row_cache(row: &mut dyn Component) -> Option<&mut RowCache> {
    let any = row.as_any_mut();
    if any.is::<ToolExecutionComponent>() {
        return any.downcast_mut::<ToolExecutionComponent>()?.row_cache();
    }
    if any.is::<AssistantMessageComponent>() {
        return Some(&mut any.downcast_mut::<AssistantMessageComponent>()?.row_cache);
    }
    any.downcast_mut::<UserMessageComponent>().map(|message| &mut message.row_cache)
}

pub(in crate::interactive) struct FullscreenChat {
    chat: Rc<RefCell<Container>>,
    view: ScrollViewHandle,
}

impl FullscreenChat {
    pub(in crate::interactive) fn new(chat: Rc<RefCell<Container>>, view: ScrollViewHandle) -> Self {
        Self { chat, view }
    }
}

impl Component for FullscreenChat {
    fn render(&mut self, width: usize) -> Vec<String> {
        let mut chunks = Vec::new();
        self.render_chunks(width, &mut chunks);
        flatten_chunks(chunks)
    }

    fn render_chunks(&mut self, width: usize, out: &mut LineChunks) {
        // The document has already appended the header and loaded resources.
        let mut top = chunks_len(out);
        let scroll = self.view.scroll_top();
        let height = self.view.viewport_height();
        let start = scroll.saturating_sub(height);
        let end = scroll + 2 * height;
        self.chat.borrow_mut().render_children_with(width, |row| {
            let rows = if let Some(cache) = row_cache(row)
                && cache.width == width
                && (top + cache.height <= start || top >= end)
            {
                out.extend_from_slice(&cache.chunks);
                cache.height
            } else {
                let first = out.len();
                row.render_chunks(width, out);
                let rows = chunks_len(&out[first..]);
                if let Some(cache) = row_cache(row) {
                    cache.width = width;
                    cache.height = rows;
                    cache.chunks.clear();
                    cache.chunks.extend_from_slice(&out[first..]);
                }
                rows
            };
            top += rows;
            rows
        });
    }

    fn handle_mouse(&mut self, event: &TuiMouseEvent) -> Option<MouseResponse> {
        self.chat.borrow_mut().handle_mouse(event)
    }

    fn invalidate(&mut self) {
        self.chat.borrow_mut().invalidate();
    }

    fn container_children(&self) -> Option<Vec<ComponentRef>> {
        Some(self.chat.borrow().children.clone())
    }
}

#[cfg(test)]
#[path = "fullscreen_chat_tests.rs"]
mod tests;
