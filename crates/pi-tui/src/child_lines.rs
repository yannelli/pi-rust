//! Child output of a [`Container`], kept from its last chunked render (upstream `ChildLines`), and
//! anchors that find a place in it again after the content rewraps at another width.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use crate::component::{Component, ComponentRef, Container};
use crate::line_chunks::chunks_len;
use crate::utils::extract_ansi_code;

type WeakComponent = Weak<RefCell<dyn Component>>;

fn is_component(weak: &WeakComponent, component: &ComponentRef) -> bool {
    std::ptr::addr_eq(weak.as_ptr(), Rc::as_ptr(component))
}

/// One child's output: the chunks a component rendered, or the child lines of a nested container.
#[derive(Clone)]
enum ChildEntry {
    Lines { chunks: Rc<[Rc<Vec<String>>]>, height: usize },
    Nested(Rc<ChildLines>),
}

impl ChildEntry {
    fn height(&self) -> usize {
        match self {
            ChildEntry::Lines { height, .. } => *height,
            ChildEntry::Nested(child_lines) => child_lines.height,
        }
    }
}

/// Child output of a container. Children are held weakly, so a view that keeps old output keeps
/// no component alive.
pub(crate) struct ChildLines {
    width: usize,
    children: Rc<[WeakComponent]>,
    entries: Vec<ChildEntry>,
    height: usize,
}

/// Where a place in the output is found again: the leaf child is found by its index path, so
/// repeated instances of one component stay apart. Inside it the place is the visible text above
/// it, which rewrapping does not change.
#[derive(Clone)]
pub(crate) struct ChildLinesAnchor {
    path: Vec<usize>,
    component: WeakComponent,
    /// Visible characters of the leaf child above the place, see [`count_text`].
    text_before: usize,
    place: AnchorPlace,
}

/// A row with text is found as the row holding the next character. A row without text, such as a
/// blank line between paragraphs, is found as the first row after the text above it, plus the
/// blank rows that were above it.
#[derive(Clone, Copy)]
enum AnchorPlace {
    Text,
    Blank { blank_rows_above: usize },
}

fn entry_lines(chunks: &[Rc<Vec<String>>]) -> Vec<&str> {
    chunks.iter().flat_map(|chunk| chunk.iter()).map(String::as_str).collect()
}

impl ChildLines {
    pub(crate) fn width(&self) -> usize {
        self.width
    }

    pub(crate) fn height(&self) -> usize {
        self.height
    }

    /// The place `row` shows, kept in a form that finds it again in these children's lines at another width.
    pub(crate) fn anchor_at(&self, row: usize) -> Option<ChildLinesAnchor> {
        let mut path = Vec::new();
        let mut current = self;
        let mut offset = row;
        loop {
            let mut index = 0;
            while index < current.entries.len() && offset >= current.entries[index].height() {
                offset -= current.entries[index].height();
                index += 1;
            }
            let entry = current.entries.get(index)?;
            path.push(index);
            let chunks = match entry {
                ChildEntry::Nested(child_lines) => {
                    current = child_lines;
                    continue;
                }
                ChildEntry::Lines { chunks, .. } => chunks,
            };
            let lines = entry_lines(chunks);
            let text_before = lines[..offset].iter().map(|line| count_text(line)).sum();
            let mut place = AnchorPlace::Text;
            if count_text(lines[offset]) == 0 {
                let mut blank_rows_above = 0;
                while blank_rows_above < offset && count_text(lines[offset - blank_rows_above - 1]) == 0 {
                    blank_rows_above += 1;
                }
                place = AnchorPlace::Blank { blank_rows_above };
            }
            return Some(ChildLinesAnchor { path, component: current.children[index].clone(), text_before, place });
        }
    }

    /// The row that shows `anchor` in these lines. `None` when another component is at the anchor's path.
    pub(crate) fn row_of(&self, anchor: &ChildLinesAnchor) -> Option<usize> {
        let (row, chunks) = self.follow_path(&anchor.path, &anchor.component)?;
        let lines = entry_lines(chunks);
        let mut index = 0;
        let mut count = 0;
        match anchor.place {
            AnchorPlace::Text => {
                // The row holding the first character after the text above.
                while index < lines.len() && count + count_text(lines[index]) <= anchor.text_before {
                    count += count_text(lines[index]);
                    index += 1;
                }
            }
            AnchorPlace::Blank { blank_rows_above } => {
                // The first row after the text above, then as many blank rows on as were above the anchor.
                while index < lines.len() && count < anchor.text_before {
                    count += count_text(lines[index]);
                    index += 1;
                }
                for _ in 0..blank_rows_above {
                    if index + 1 >= lines.len() || count_text(lines[index + 1]) > 0 {
                        break;
                    }
                    index += 1;
                }
            }
        }
        // Text cut off at this width (code blocks, tool output) can leave less text than was above the anchor.
        Some(row + index.min(lines.len().saturating_sub(1)))
    }

    /// The first row and chunks of the leaf child at `path`, when it is `component`.
    fn follow_path(&self, path: &[usize], component: &WeakComponent) -> Option<(usize, &[Rc<Vec<String>>])> {
        let mut current = self;
        let mut row = 0;
        for (depth, &index) in path.iter().enumerate() {
            let entry = current.entries.get(index)?;
            row += current.entries[..index].iter().map(ChildEntry::height).sum::<usize>();
            match entry {
                ChildEntry::Lines { chunks, .. } if depth == path.len() - 1 => {
                    return Weak::ptr_eq(&current.children[index], component).then_some((row, &chunks[..]));
                }
                ChildEntry::Nested(child_lines) if depth < path.len() - 1 => current = child_lines,
                _ => return None,
            }
        }
        None
    }
}

/// Number of visible characters in a rendered line that keep their count at any width: escape
/// sequences, spaces, and box-drawing and block characters (rules, borders, quote bars, whose
/// length or number follows the width) are skipped. Counted in UTF-16 units like upstream.
fn count_text(line: &str) -> usize {
    let mut count = 0;
    let mut index = 0;
    while let Some(c) = line[index..].chars().next() {
        if c == '\x1b' {
            index += extract_ansi_code(line, index).map_or(1, str::len);
            continue;
        }
        let code = u32::from(c);
        if code > 0x20 && code != 0xa0 && !(0x2500..=0x259f).contains(&code) {
            count += c.len_utf16();
        }
        index += c.len_utf8();
    }
    count
}

/// The child lines a container kept from its last chunked render, `None` for any other component.
/// They describe what it rendered only when nothing changed its output; callers check that the
/// height matches what they laid out.
pub(crate) fn get_rendered_child_lines(component: &ComponentRef) -> Option<Rc<ChildLines>> {
    let component = component.try_borrow().ok()?;
    component.as_any().downcast_ref::<Container>()?.child_lines()
}

/// Collects a container's child lines while its children render, in order. Returns the previous
/// child lines unchanged when the children and their output are unchanged.
pub(crate) struct ChildLinesBuilder<'a> {
    width: usize,
    children: &'a [ComponentRef],
    previous: Option<Rc<ChildLines>>,
    /// Collected from the first changed child on; before it, `previous` holds this render's output.
    entries: Option<Vec<ChildEntry>>,
    same_children: bool,
    index: usize,
}

impl<'a> ChildLinesBuilder<'a> {
    pub(crate) fn new(width: usize, children: &'a [ComponentRef], previous: Option<Rc<ChildLines>>) -> Self {
        let previous = previous.filter(|previous| previous.width == width && previous.children.len() == children.len());
        let entries = previous.is_none().then(|| Vec::with_capacity(children.len()));
        Self { width, children, same_children: previous.is_some(), previous, entries, index: 0 }
    }

    /// Records the next child's output and returns its height for mouse hit testing.
    pub(crate) fn push(&mut self, child: &dyn Component, chunks: &[Rc<Vec<String>>]) -> usize {
        let index = self.index;
        self.index += 1;
        let previous_entry = self.previous.as_ref().and_then(|previous| {
            is_component(&previous.children[index], &self.children[index]).then(|| &previous.entries[index])
        });
        self.same_children &= previous_entry.is_some();
        let nested = child.as_any().downcast_ref::<Container>().and_then(Container::child_lines);
        let unchanged = match (&nested, previous_entry) {
            (Some(nested), Some(ChildEntry::Nested(previous))) => Rc::ptr_eq(nested, previous),
            (None, Some(ChildEntry::Lines { chunks: previous, .. })) => {
                previous.len() == chunks.len() && previous.iter().zip(chunks).all(|(a, b)| Rc::ptr_eq(a, b))
            }
            _ => false,
        };
        let entry = match (unchanged, previous_entry, nested) {
            (true, Some(previous), _) if self.entries.is_none() => return previous.height(),
            (true, Some(previous), _) => previous.clone(),
            (_, _, Some(nested)) => ChildEntry::Nested(nested),
            _ => ChildEntry::Lines { chunks: Rc::from(chunks), height: chunks_len(chunks) },
        };
        let height = entry.height();
        let previous = self.previous.as_ref();
        let entries =
            self.entries.get_or_insert_with(|| previous.map_or_else(Vec::new, |p| p.entries[..index].to_vec()));
        entries.push(entry);
        height
    }

    pub(crate) fn finish(self) -> Rc<ChildLines> {
        let Some(entries) = self.entries else {
            return self.previous.expect("unchanged child lines have a previous render");
        };
        let children = match self.previous {
            Some(previous) if self.same_children => previous.children.clone(),
            _ => self.children.iter().map(Rc::downgrade).collect(),
        };
        let height = entries.iter().map(ChildEntry::height).sum();
        Rc::new(ChildLines { width: self.width, children, entries, height })
    }
}
