//! Cache adjacent headers in row order without replacing the editor's rows or mouse targets.
use std::ops::Range;
use std::rc::Rc;

use pi_tui::line_chunks::{LineChunks, chunks_len};
use pi_tui::{ComponentRef, Container};

use super::projection::TranscriptRows;
use crate::interactive::components::block_lines::BlockTarget;

#[derive(Default)]
pub(in crate::interactive) struct HeaderRuns {
    runs: Vec<Run>,
    previous: Option<(usize, usize, usize)>,
}

struct Run {
    rows: Range<usize>,
    target: Rc<BlockTarget>,
    full_width: usize,
    key: (usize, u64),
    chunks: LineChunks,
    heights: Vec<u8>,
}

impl HeaderRuns {
    pub(super) fn truncate(&mut self, cut: usize) {
        self.previous = None;
        self.runs.truncate(self.runs.partition_point(|run| run.rows.end <= cut));
    }

    pub(super) fn push(&mut self, index: usize, target: &Rc<BlockTarget>, width: usize) {
        let Some((turn, last, last_width)) = self.previous.replace((target.turn, index, width)) else { return };
        if turn != target.turn || last + 1 != index {
            return;
        }
        if let Some(run) = self.runs.last_mut()
            && run.rows.end == index
        {
            run.rows.end += 1;
            run.full_width = run.full_width.max(width);
        } else {
            self.runs.push(Run {
                rows: last..index + 1,
                target: target.clone(),
                full_width: last_width.max(width),
                key: (0, 0),
                chunks: Vec::new(),
                heights: Vec::new(),
            });
        }
    }

    pub fn render(
        &mut self,
        chat: &mut Container,
        width: usize,
        out: &mut LineChunks,
        mut draw: impl FnMut(&ComponentRef, &mut LineChunks, Option<usize>) -> usize,
    ) {
        if self.runs.is_empty() {
            chat.render_child_refs(width, |row| draw(row, out, None));
            return;
        }
        let mut runs = self.runs.iter_mut();
        let mut next = runs.next();
        let mut index = 0;
        chat.render_child_refs(width, |row| {
            let header = if let Some(run) = &mut next
                && index >= run.rows.start
            {
                let height = run.paint(index, width, row, out);
                if index + 1 == run.rows.end {
                    next = runs.next();
                }
                Some(height)
            } else {
                None
            };
            index += 1;
            draw(row, out, header)
        });
    }
}

impl Run {
    fn paint(&mut self, index: usize, width: usize, row: &ComponentRef, out: &mut LineChunks) -> usize {
        if index == self.rows.start {
            let key = (width.min(self.full_width), self.target.paint_revision.get());
            if key == self.key && self.chunks.len() == self.rows.len() {
                out.extend_from_slice(&self.chunks);
            } else {
                self.key = key;
                self.chunks.clear();
                self.chunks.reserve(self.rows.len());
                self.heights.clear();
                self.heights.reserve(self.rows.len());
            }
        }
        if let Some(&height) = self.heights.get(index - self.rows.start) {
            return usize::from(height);
        }
        row.borrow_mut().render_chunks(width, out);
        let chunk = out.last().expect("block header emits a chunk");
        self.chunks.push(chunk.clone());
        self.heights.push(u8::try_from(chunk.len()).expect("validated headers have at most 16 lines"));
        chunk.len()
    }
}

impl TranscriptRows {
    pub fn render_regular(&self, width: usize, out: &mut LineChunks) {
        if !self.active.get() {
            return self.chat.borrow_mut().render_children_flat(width, out);
        }
        let mut chat = self.projected.borrow_mut();
        let mut headers = self.headers.borrow_mut();
        if headers.runs.is_empty() {
            return chat.render_children_flat(width, out);
        }
        out.reserve(chat.children.len());
        headers.render(&mut chat, width, out, |row, out, header| {
            header.unwrap_or_else(|| {
                let start = out.len();
                row.borrow_mut().render_chunks(width, out);
                chunks_len(&out[start..])
            })
        });
    }
}
