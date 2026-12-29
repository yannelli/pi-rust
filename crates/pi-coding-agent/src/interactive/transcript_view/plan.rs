use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use pi_tui::utils::slice_with_width;
use pi_tui::visible_width;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::facts::Facts;
use super::lines::clean;
use super::turns::Row;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub(in crate::interactive) enum Side {
    #[default]
    Lines,
    OpenLines,
}

#[derive(Debug, Deserialize, PartialEq)]
pub(in crate::interactive) struct Region {
    #[serde(default)]
    pub on: Side,
    pub line: usize,
    pub from: usize,
    pub to: usize,
    pub action: String,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Grow {
    Tool,
    Assistant,
}

/// Identical headers share one full-width chunk within a turn plan.
#[derive(Debug, PartialEq)]
pub(in crate::interactive) struct HeaderText {
    pub width: usize,
    chunk: RefCell<Rc<Vec<String>>>,
}

impl HeaderText {
    pub fn chunk(&self) -> Rc<Vec<String>> {
        self.chunk.borrow().clone()
    }

    pub fn invalidate(&self) {
        // Give the next frame a new chunk identity only if a previous frame still holds it.
        Rc::<Vec<String>>::make_mut(&mut self.chunk.borrow_mut());
    }
}

#[derive(Default)]
struct Headers(HashMap<Rc<Vec<String>>, Rc<HeaderText>>);

impl Headers {
    fn share(&mut self, lines: Vec<String>) -> Option<Rc<HeaderText>> {
        if lines.is_empty() {
            return None;
        }
        if let Some(text) = self.0.get(&lines) {
            return Some(text.clone());
        }
        // Truncation segments graphemes at escape codes. Stripping ANSI first can join them.
        let width = lines
            .iter()
            .map(|line| {
                if line.contains('\x1b') {
                    slice_with_width(line, 0, usize::MAX, false).width
                } else {
                    visible_width(line)
                }
            })
            .fold(1, usize::max);
        let chunk = Rc::new(lines);
        let text = Rc::new(HeaderText { width, chunk: RefCell::new(chunk.clone()) });
        self.0.insert(chunk, text.clone());
        Some(text)
    }
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(in crate::interactive) struct Block<L = Option<Rc<HeaderText>>> {
    pub id: String,
    pub from: u32,
    pub to: u32,
    lines: L,
    #[serde(default)]
    open_lines: L,
    #[serde(default)]
    pub open: bool,
    pub indent: Option<String>,
    #[serde(default)]
    pub regions: Vec<Region>,
    #[serde(default)]
    grow: Vec<Grow>,
}

impl<L> Block<L> {
    pub(super) fn grows(&self, facts: &Facts) -> bool {
        match facts {
            Facts::Tool(_) => self.grow.contains(&Grow::Tool),
            Facts::Assistant { text: false, .. } => self.grow.contains(&Grow::Assistant),
            _ => false,
        }
    }

    pub fn lines(&self, side: Side) -> &L {
        match side {
            Side::Lines => &self.lines,
            Side::OpenLines => &self.open_lines,
        }
    }
}

impl Block<Vec<String>> {
    fn share_lines(self, headers: &mut Headers) -> Block {
        Block {
            id: self.id,
            from: self.from,
            to: self.to,
            open: self.open,
            indent: self.indent,
            regions: self.regions,
            grow: self.grow,
            lines: headers.share(self.lines),
            open_lines: headers.share(self.open_lines),
        }
    }

    fn validate(&mut self) -> Result<usize, String> {
        if !(1..=64).contains(&self.id.len()) || matches!(self.id.as_str(), "all" | "last") {
            return Err("Expected a non-reserved block id of 1–64 bytes".into());
        }
        if self.lines.len() > 16 || self.open_lines.len() > 16 || self.regions.len() > 32 {
            return Err("Too many lines or regions".into());
        }
        let mut bytes = self.id.len();
        for line in self.lines.iter_mut().chain(&mut self.open_lines) {
            *line = clean(line)?;
            bytes += line.len();
        }
        if !self.lines.iter().any(|line| visible_width(line) > 0) {
            return Err("A closed block needs a visible line".into());
        }
        if let Some(indent) = &mut self.indent {
            *indent = clean(indent)?;
            if !(1..=8).contains(&visible_width(indent)) {
                return Err("Expected an indent of 1–8 cells".into());
            }
            bytes += indent.len();
        }
        for region in &self.regions {
            if region.line >= self.lines(region.on).len()
                || region.from >= region.to
                || region.to > 1024
                || !(1..=64).contains(&region.action.len())
            {
                return Err("Invalid click region".into());
            }
            bytes += region.action.len();
        }
        Ok(bytes)
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Plan {
    pub owner: Rc<str>,
    pub blocks: Vec<Rc<Block>>,
    pub bytes: usize,
    pub seen: u32,
}

impl Plan {
    pub fn parse(owner: Rc<str>, input: &Value, rows: &[Row], seen: u32, running: bool) -> Result<Self, String> {
        let items = input.as_array().ok_or("Expected a list of blocks")?;
        if items.len() > 256 {
            return Err("More than 256 blocks".into());
        }
        let mut ids = HashSet::with_capacity(items.len());
        let mut headers = Headers::default();
        let mut blocks = Vec::with_capacity(items.len());
        let mut bytes = 0;
        let mut line_bytes = 0;
        for item in items {
            let mut block = Block::<Vec<String>>::deserialize(item).map_err(|e| e.to_string())?;
            if !ids.insert(block.id.clone()) {
                return Err("Duplicate block id".into());
            }
            line_bytes += block.lines.iter().chain(&block.open_lines).map(String::len).sum::<usize>();
            if line_bytes > 65536 {
                return Err("More than 64 KiB of block lines".into());
            }
            bytes += block.validate()?;
            if block.from > block.to || block.to > seen {
                return Err("Invalid row range".into());
            }
            let start = rows.binary_search_by_key(&block.from, |r| r.id).map_err(|_| "Unknown start row")?;
            let end = rows.binary_search_by_key(&block.to, |r| r.id).map_err(|_| "Unknown end row")?;
            if rows[start..=end].iter().any(|row| matches!(row.facts, Facts::User { .. })) {
                return Err("A block cannot contain a user row".into());
            }
            blocks.push(Rc::new(block.share_lines(&mut headers)));
        }
        blocks.sort_by_key(|block| (block.from, Reverse(block.to)));
        let mut stack = Vec::new();
        let mut growing = false;
        for block in &blocks {
            while stack.last().is_some_and(|last| *last < block.from) {
                stack.pop();
            }
            if stack.last().is_some_and(|last| *last < block.to) {
                return Err("Crossing block ranges".into());
            }
            if (stack.is_empty() && growing) || (!block.grow.is_empty() && (!running || !stack.is_empty())) {
                return Err("Only the final top-level block of a running turn may grow".into());
            }
            growing |= !block.grow.is_empty();
            stack.push(block.to);
        }
        Ok(Self { owner, blocks, bytes, seen })
    }

    pub fn last(&self) -> Option<&Block> {
        let mut last: Option<&Block> = None;
        for block in &self.blocks {
            if last.is_none_or(|b| block.from > b.to) {
                last = Some(block);
            }
        }
        last
    }
}
