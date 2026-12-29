//! Rendering and mouse hit testing must use the same indent width.
use super::fullscreen_chat::{RowCache, row_revision};
use crate::interactive::transcript_view::plan::{Block, HeaderText, Side};
use pi_tui::line_chunks::{LineChunks, flatten_chunks};
use pi_tui::utils::truncate_to_width_with;
use pi_tui::{
    Component, ComponentRef, MouseResponse, TuiMouseButton, TuiMouseEvent, TuiMouseEventResult, TuiMouseEventType,
    dispatch_mouse_event, visible_width,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub(in crate::interactive) struct BlockAction {
    pub turn: usize,
    pub block: Rc<Block>,
    pub owner: Rc<str>,
    pub side: Side,
    pub action: String,
    pub event: TuiMouseEvent,
}
pub(in crate::interactive) type Actions = Rc<RefCell<Vec<BlockAction>>>;

pub(in crate::interactive) struct BlockTarget {
    pub turn: usize,
    pub paint_revision: Cell<u64>,
    pub owner: Rc<str>,
    pub actions: Actions,
}

pub(in crate::interactive) struct BlockLines {
    text: Rc<HeaderText>,
    clipped: Option<Rc<Vec<String>>>,
    clipped_width: u16,
    side: Side,
    pub target: Rc<BlockTarget>,
    pub block: Rc<Block>,
    pub(super) revision: u64,
}

impl BlockLines {
    pub fn new(target: Rc<BlockTarget>, block: Rc<Block>, side: Side, text: Rc<HeaderText>) -> Self {
        Self { target, block, side, text, clipped_width: 0, clipped: None, revision: 0 }
    }
}

impl Component for BlockLines {
    fn render(&mut self, width: usize) -> Vec<String> {
        let mut chunks = LineChunks::new();
        self.render_chunks(width, &mut chunks);
        flatten_chunks(chunks)
    }

    fn render_chunks(&mut self, width: usize, out: &mut LineChunks) {
        if width >= self.text.width {
            out.push(self.text.chunk());
            return;
        }
        if usize::from(self.clipped_width) != width || self.clipped.is_none() {
            let lines = self.text.chunk().iter().map(|line| truncate_to_width_with(line, width, "", false)).collect();
            self.clipped = Some(Rc::new(lines));
            // Clipping a line capped at 1 KiB keeps the width within u16.
            self.clipped_width = width as u16;
        }
        out.push(self.clipped.as_ref().unwrap().clone());
    }

    fn handle_mouse(&mut self, event: &TuiMouseEvent) -> Option<MouseResponse> {
        let claim = event.kind == TuiMouseEventType::Press
            && matches!(event.button, TuiMouseButton::Right | TuiMouseButton::Middle);
        if (!claim && event.kind != TuiMouseEventType::Click) || event.x < 0 || event.x >= event.width || event.y < 0 {
            return None;
        }
        let x = event.x as usize;
        let region = self
            .block
            .regions
            .iter()
            .find(|r| r.on == self.side && r.line == event.y as usize && (r.from..r.to).contains(&x));
        // Selection handles left clicks. Claim other buttons only inside regions.
        if claim {
            return region.map(|_| MouseResponse::Handled(TuiMouseEventResult::handled()));
        }
        let action = match region {
            Some(region) => region.action.clone(),
            None if event.y == 0 && event.button == TuiMouseButton::Left => "toggle".into(),
            _ => return None,
        };
        self.target.actions.borrow_mut().push(BlockAction {
            turn: self.target.turn,
            block: self.block.clone(),
            owner: self.target.owner.clone(),
            side: self.side,
            action,
            event: event.clone(),
        });
        Some(MouseResponse::Handled(TuiMouseEventResult::handled()))
    }

    fn invalidate(&mut self) {
        self.clipped = None;
        self.text.invalidate();
        self.target.paint_revision.set(self.target.paint_revision.get() + 1);
        self.revision += 1;
    }
}

pub(in crate::interactive) struct Indent {
    pub child: ComponentRef,
    pub prefix: String,
    cells: usize,
    width: usize,
    scratch: LineChunks,
    input: LineChunks,
    output: Option<Rc<Vec<String>>>,
    revision: Option<u64>,
    row_cache: RowCache,
}

impl Indent {
    pub fn new(child: ComponentRef, prefix: String) -> Self {
        let cells = visible_width(&prefix);
        Self {
            child,
            prefix,
            cells,
            width: 0,
            scratch: Vec::new(),
            input: Vec::new(),
            output: None,
            revision: None,
            row_cache: RowCache::default(),
        }
    }

    pub(super) fn row_cache(&mut self) -> Option<&mut RowCache> {
        let revision = row_revision(&mut *self.child.try_borrow_mut().ok()?)?;
        if self.revision != Some(revision) {
            self.revision = Some(revision);
            self.row_cache.clear();
        }
        Some(&mut self.row_cache)
    }
}

impl Component for Indent {
    fn render(&mut self, width: usize) -> Vec<String> {
        let mut chunks = LineChunks::new();
        self.render_chunks(width, &mut chunks);
        flatten_chunks(chunks)
    }

    fn render_chunks(&mut self, width: usize, out: &mut LineChunks) {
        let cells = self.cells.min(width.saturating_sub(1));
        self.scratch.clear();
        self.child.borrow_mut().render_chunks(width - cells, &mut self.scratch);
        if width == self.width
            && self.scratch.len() == self.input.len()
            && self.input.iter().zip(&self.scratch).all(|(a, b)| Rc::ptr_eq(a, b))
            && let Some(cached) = &self.output
        {
            out.push(cached.clone());
            return;
        }
        let prefix = truncate_to_width_with(&self.prefix, cells, "", false);
        let lines: Rc<Vec<String>> =
            Rc::new(self.scratch.iter().flat_map(|chunk| chunk.iter()).map(|line| format!("{prefix}{line}")).collect());
        std::mem::swap(&mut self.input, &mut self.scratch);
        self.scratch.clear();
        self.width = width;
        self.output = Some(lines.clone());
        out.push(lines);
    }

    fn handle_mouse(&mut self, event: &TuiMouseEvent) -> Option<MouseResponse> {
        let cells = (self.cells as i32).min((event.width - 1).max(0));
        if event.x < cells {
            return None;
        }
        let local = TuiMouseEvent { x: event.x - cells, width: event.width - cells, ..event.clone() };
        dispatch_mouse_event(&self.child, &local).map(MouseResponse::Forwarded)
    }

    fn invalidate(&mut self) {
        self.input.clear();
        self.output = None;
        self.row_cache.clear();
        self.child.borrow_mut().invalidate();
    }

    fn container_children(&self) -> Option<Vec<ComponentRef>> {
        Some(vec![self.child.clone()])
    }
}
