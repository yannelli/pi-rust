//! Main-screen frames as slices of shared chunks. Lines of chunks that did not change since the
//! last frame are neither prepared nor compared again, so a frame of a long transcript costs about
//! as much as its changed lines.

use std::collections::HashMap;
use std::ops::{Index, Range};
use std::rc::Rc;

use super::support::KITTY_SEQUENCE_PREFIX;
use crate::layout::strip_osc133_zones;
use crate::line_chunks::LineChunks;
use crate::tui::{normalize_line_reset, resolve_fake_cursor};

#[derive(Clone)]
struct Part {
    lines: Rc<Vec<String>>,
    range: Range<usize>,
    /// Whether a line of the part may hold a Kitty image.
    has_images: bool,
}

/// The lines of one frame, as written to the terminal.
#[derive(Clone, Default)]
pub(crate) struct FrameLines {
    parts: Vec<Part>,
    /// Exclusive end line of each part.
    ends: Vec<usize>,
}

fn has_kitty_images(lines: &[String]) -> bool {
    lines.iter().any(|line| line.contains(KITTY_SEQUENCE_PREFIX))
}

impl FrameLines {
    pub fn from_lines(lines: Vec<String>) -> Self {
        let mut frame = Self::default();
        frame.push_owned(lines);
        frame
    }

    fn push(&mut self, lines: Rc<Vec<String>>, range: Range<usize>, has_images: bool) {
        if range.is_empty() {
            return;
        }
        let end = self.len() + range.len();
        self.parts.push(Part { lines, range, has_images });
        self.ends.push(end);
    }

    pub fn push_owned(&mut self, lines: Vec<String>) {
        let has_images = has_kitty_images(&lines);
        let len = lines.len();
        self.push(Rc::new(lines), 0..len, has_images);
    }

    pub fn len(&self) -> usize {
        self.ends.last().copied().unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn part_start(&self, part: usize) -> usize {
        if part == 0 { 0 } else { self.ends[part - 1] }
    }

    /// The lines from `index` to the end of its part.
    fn segment(&self, index: usize) -> Option<&[String]> {
        let part = self.ends.partition_point(|&end| end <= index);
        let Part { lines, range, .. } = self.parts.get(part)?;
        Some(&lines[range.start + index - self.part_start(part)..range.end])
    }

    pub fn get(&self, index: usize) -> Option<&String> {
        self.segment(index).and_then(<[String]>::first)
    }

    pub fn iter(&self) -> impl Iterator<Item = &String> {
        self.parts.iter().flat_map(|part| part.lines[part.range.clone()].iter())
    }

    pub fn to_vec(&self) -> Vec<String> {
        self.iter().cloned().collect()
    }

    /// Indexed lines of the parts that may hold Kitty images; the other lines cannot.
    pub fn image_candidates(&self) -> impl Iterator<Item = (usize, &String)> {
        self.parts.iter().enumerate().filter(|(_, part)| part.has_images).flat_map(move |(index, part)| {
            let start = self.part_start(index);
            part.lines[part.range.clone()].iter().enumerate().map(move |(offset, line)| (start + offset, line))
        })
    }
}

impl Index<usize> for FrameLines {
    type Output = String;

    fn index(&self, index: usize) -> &String {
        self.get(index).expect("line index out of range")
    }
}

/// First and last line that differ between two frames; a missing line counts as empty. Runs of
/// the same shared lines at the same position are skipped without comparing them.
pub(crate) fn changed_range(previous: &FrameLines, next: &FrameLines) -> Option<(usize, usize)> {
    let mut first = None;
    let mut last = 0;
    let mut mark = |index: usize| {
        first.get_or_insert(index);
        last = index;
    };
    let mut index = 0;
    loop {
        match (previous.segment(index), next.segment(index)) {
            (Some(old), Some(new)) => {
                let run = old.len().min(new.len());
                if !std::ptr::eq(old.as_ptr(), new.as_ptr()) {
                    for (offset, (old, new)) in old[..run].iter().zip(&new[..run]).enumerate() {
                        if old != new {
                            mark(index + offset);
                        }
                    }
                }
                index += run;
            }
            (Some(lines), None) | (None, Some(lines)) => {
                for (offset, line) in lines.iter().enumerate() {
                    if !line.is_empty() {
                        mark(index + offset);
                    }
                }
                index += lines.len();
            }
            (None, None) => break,
        }
    }
    first.map(|first| (first, last))
}

struct PreparedChunk {
    /// Kept so the chunk's address is not reused while it keys the cache.
    source: Rc<Vec<String>>,
    lines: Rc<Vec<String>>,
    has_images: bool,
}

/// Rendered chunks of the last frame with prompt markers dropped, fake cursors resolved, and line resets applied, in frame
/// order. Chunk lists rarely change order between frames, so chunks are matched by position first.
#[derive(Default)]
pub(crate) struct PreparedChunks {
    show_hardware_cursor: bool,
    chunks: Vec<Option<PreparedChunk>>,
}

impl PreparedChunks {
    /// Splits rendered chunks at `tail_start`: the lines above as prepared frame lines, the lines
    /// from there on as they were rendered, for the overlay and cursor passes.
    pub fn split(
        &mut self,
        chunks: &LineChunks,
        tail_start: usize,
        show_hardware_cursor: bool,
    ) -> (FrameLines, Vec<String>) {
        if self.show_hardware_cursor != show_hardware_cursor {
            self.chunks.clear();
            self.show_hardware_cursor = show_hardware_cursor;
        }
        let mut previous = std::mem::take(&mut self.chunks);
        let in_line = |previous: &[Option<PreparedChunk>], index: usize| {
            previous
                .get(index)
                .and_then(Option::as_ref)
                .is_some_and(|prepared| Rc::ptr_eq(&prepared.source, &chunks[index]))
        };
        let mut by_address: Option<HashMap<*const Vec<String>, usize>> = None;
        let mut frame = FrameLines::default();
        let mut tail = Vec::new();
        let mut offset = 0;
        for (index, chunk) in chunks.iter().enumerate() {
            if offset >= tail_start {
                extend_tail(&mut tail, chunk);
                continue;
            }
            let reused = if in_line(&previous, index) {
                previous[index].take()
            } else if index + 1 >= chunks.len() || in_line(&previous, index + 1) {
                // Replaced in place: the next chunk is still in line, so this one is new.
                None
            } else {
                let by_address = by_address.get_or_insert_with(|| {
                    let addresses = previous.iter().enumerate();
                    addresses
                        .filter_map(|(index, prepared)| Some((Rc::as_ptr(&prepared.as_ref()?.source), index)))
                        .collect()
                });
                by_address.get(&Rc::as_ptr(chunk)).and_then(|&index| previous[index].take())
            };
            let prepared = reused.unwrap_or_else(|| prepare_chunk(chunk, show_hardware_cursor));
            let len = prepared.lines.len();
            let body_end = (tail_start - offset).min(len);
            frame.push(prepared.lines.clone(), 0..body_end, prepared.has_images);
            if body_end < len {
                extend_tail(&mut tail, &chunk[body_end..]);
            }
            offset += len;
            self.chunks.push(Some(prepared));
        }
        (frame, tail)
    }
}

fn extend_tail(tail: &mut Vec<String>, lines: &[String]) {
    tail.extend(lines.iter().map(|line| strip_osc133_zones(line).to_string()));
}

fn prepare_chunk(chunk: &Rc<Vec<String>>, show_hardware_cursor: bool) -> PreparedChunk {
    let lines: Vec<String> = chunk
        .iter()
        .map(|line| {
            let mut line = resolve_fake_cursor(strip_osc133_zones(line).to_string(), show_hardware_cursor);
            normalize_line_reset(&mut line);
            line
        })
        .collect();
    PreparedChunk { source: chunk.clone(), has_images: has_kitty_images(&lines), lines: Rc::new(lines) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::SEGMENT_RESET;

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|line| line.to_string()).collect()
    }

    #[test]
    fn indexes_and_compares_across_parts() {
        let mut frame = FrameLines::from_lines(lines(&["a", "b"]));
        frame.push_owned(lines(&["c"]));
        assert_eq!(frame.len(), 3);
        assert_eq!(frame.to_vec(), ["a", "b", "c"]);
        assert_eq!(frame.get(2).map(String::as_str), Some("c"));
        assert_eq!(frame.get(3), None);

        let same = FrameLines::from_lines(lines(&["a", "b", "c"]));
        assert_eq!(changed_range(&frame, &same), None);
        let changed = FrameLines::from_lines(lines(&["a", "x", "c", "d"]));
        assert_eq!(changed_range(&frame, &changed), Some((1, 3)));
        let shorter = FrameLines::from_lines(lines(&["a", "b", "", ""]));
        assert_eq!(changed_range(&frame, &shorter), Some((2, 2)));
    }

    #[test]
    fn reuses_prepared_chunks_and_skips_shared_lines() {
        let mut prepared = PreparedChunks::default();
        let stable = Rc::new(lines(&["one", "two\tthree"]));
        let chunks: LineChunks = vec![stable.clone(), Rc::new(lines(&["four", "five"]))];
        let (body, tail) = prepared.split(&chunks, 3, false);
        assert_eq!(
            body.to_vec(),
            [format!("one{SEGMENT_RESET}"), format!("two   three{SEGMENT_RESET}"), format!("four{SEGMENT_RESET}")]
        );
        assert_eq!(tail, ["five"]);

        let (again, _) = prepared.split(&chunks, 3, false);
        assert!(std::ptr::eq(body.segment(0).unwrap().as_ptr(), again.segment(0).unwrap().as_ptr()));
        assert_eq!(changed_range(&body, &again), None);

        let edited: LineChunks = vec![stable, Rc::new(lines(&["FOUR", "five"]))];
        let (next, _) = prepared.split(&edited, 3, false);
        assert_eq!(changed_range(&body, &next), Some((2, 2)));
        assert_eq!(prepared.chunks.len(), 2);

        // A chunk that moves keeps its prepared lines.
        let moved: LineChunks = vec![Rc::new(lines(&["zero"])), edited[0].clone(), edited[1].clone()];
        let (shifted, _) = prepared.split(&moved, 4, false);
        assert!(std::ptr::eq(body.segment(0).unwrap().as_ptr(), shifted.segment(1).unwrap().as_ptr()));
    }
}
