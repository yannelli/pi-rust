//! Fullscreen chat rows share their last measured lines with search, selection and paint.

use std::any::{Any, TypeId};
use std::rc::Rc;

use pi_tui::line_chunks::{LineChunks, chunks_len, flatten_chunks};
use pi_tui::{Component, ComponentRef, MouseResponse, ScrollViewHandle, ScrollViewScrollToOptions, TuiMouseEvent};

use super::block_lines::{BlockLines, Indent};
use super::{AssistantMessageComponent, ToolExecutionComponent, UserMessageComponent};
use crate::interactive::transcript_view::projection::TranscriptRows;

// Inline the common cases: one message chunk or a blank line plus tool output.
enum CachedChunks {
    One(Rc<Vec<String>>),
    Pair([Rc<Vec<String>>; 2]),
    Other(LineChunks),
}

impl Default for CachedChunks {
    fn default() -> Self {
        Self::Other(Vec::new())
    }
}

impl CachedChunks {
    fn replace(&mut self, chunks: &[Rc<Vec<String>>]) {
        match chunks {
            [one] => *self = Self::One(one.clone()),
            [first, second] => *self = Self::Pair([first.clone(), second.clone()]),
            _ => match self {
                Self::Other(buffer) => chunks.clone_into(buffer),
                _ => *self = Self::Other(chunks.to_vec()),
            },
        }
    }

    fn append_to(&self, out: &mut LineChunks) {
        match self {
            Self::One(one) => out.push(one.clone()),
            Self::Pair(pair) => out.extend_from_slice(pair),
            Self::Other(buffer) => out.extend_from_slice(buffer),
        }
    }
}

/// Lives on the row so insertions, removals and session switches cannot alias cached output.
#[derive(Default)]
pub(super) struct RowCache {
    revision: u64,
    width: usize,
    height: usize,
    chunks: CachedChunks,
}

impl RowCache {
    pub(super) fn clear(&mut self) {
        self.revision += 1;
        self.width = 0;
        self.chunks.replace(&[]);
    }
}

pub(in crate::interactive) fn row_revision(row: &mut dyn Component) -> Option<u64> {
    // Block lines already cache their chunk by width.
    if let Some(block) = row.as_any_mut().downcast_ref::<BlockLines>() {
        return Some(block.revision);
    }
    match row_cache(row) {
        Cache::Ready(cache) => Some(cache.revision),
        _ => None,
    }
}

enum Cache<'a> {
    Ready(&'a mut RowCache),
    // A dirty tool or indent can become cacheable during render.
    Pending,
    Uncached,
}

fn row_cache(row: &mut dyn Any) -> Cache<'_> {
    let kind = (*row).type_id();
    let cache = if kind == TypeId::of::<ToolExecutionComponent>() {
        row.downcast_mut::<ToolExecutionComponent>().and_then(ToolExecutionComponent::row_cache)
    } else if kind == TypeId::of::<AssistantMessageComponent>() {
        row.downcast_mut::<AssistantMessageComponent>().map(|message| &mut message.row_cache)
    } else if kind == TypeId::of::<UserMessageComponent>() {
        row.downcast_mut::<UserMessageComponent>().map(|message| &mut message.row_cache)
    } else if kind == TypeId::of::<Indent>() {
        row.downcast_mut::<Indent>().and_then(Indent::row_cache)
    } else {
        return Cache::Uncached;
    };
    cache.map_or(Cache::Pending, Cache::Ready)
}

fn render_row(
    row: &mut dyn Component,
    width: usize,
    out: &mut LineChunks,
    top: usize,
    start: usize,
    end: usize,
) -> usize {
    let cacheable = match row_cache(row) {
        Cache::Ready(cache) if cache.width == width && (top + cache.height <= start || top >= end) => {
            cache.chunks.append_to(out);
            return cache.height;
        }
        Cache::Uncached => false,
        _ => true,
    };
    let first = out.len();
    row.render_chunks(width, out);
    let rows = chunks_len(&out[first..]);
    if cacheable && let Cache::Ready(cache) = row_cache(row) {
        cache.width = width;
        cache.height = rows;
        cache.chunks.replace(&out[first..]);
    }
    rows
}

pub(in crate::interactive) struct FullscreenChat {
    chat: Rc<TranscriptRows>,
    view: ScrollViewHandle,
}

impl FullscreenChat {
    pub(in crate::interactive) fn new(chat: Rc<TranscriptRows>, view: ScrollViewHandle) -> Self {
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
        let mut chat = self.chat.current().borrow_mut();
        out.reserve(chat.children.len());
        if !self.chat.active.get() {
            chat.render_children_with(width, |row| {
                let rows = render_row(row, width, out, top, start, end);
                top += rows;
                rows
            });
            return;
        }

        let mut index = 0;
        let mut first = None;
        let mut near = None;
        let anchor = self.chat.anchor.take();
        let mut target = None;
        self.chat.headers.borrow_mut().render(&mut chat, width, out, |row, out, header| {
            let rows = header.unwrap_or_else(|| render_row(&mut *row.borrow_mut(), width, out, top, start, end));
            if let Some((i, offset)) = anchor
                && i == index
            {
                target = Some(top + offset.min(rows.saturating_sub(1)));
            }
            let bottom = top + rows;
            if bottom > start && rows != 0 {
                if first.is_none() && bottom > scroll {
                    first = Some((index, scroll.saturating_sub(top)));
                }
                if top < end {
                    let range = near.get_or_insert((index, index));
                    range.1 = index;
                }
            }
            index += 1;
            top = bottom;
            rows
        });
        drop(chat);
        self.chat.first_visible.set(first);
        self.chat.near.set(near);
        if let Some(top) = target
            && top != scroll
            && !self.view.is_following_end()
        {
            self.view.scroll_to(top as i64, ScrollViewScrollToOptions { disable_follow: true });
            pi_tui::ui_loop::waker().request_render();
        }
    }

    fn handle_mouse(&mut self, event: &TuiMouseEvent) -> Option<MouseResponse> {
        self.chat.current().borrow_mut().handle_mouse(event)
    }

    fn invalidate(&mut self) {
        self.chat.current().borrow_mut().invalidate();
    }

    fn container_children(&self) -> Option<Vec<ComponentRef>> {
        Some(self.chat.current().borrow().children.clone())
    }
}

#[cfg(test)]
#[path = "fullscreen_chat_tests.rs"]
mod tests;
