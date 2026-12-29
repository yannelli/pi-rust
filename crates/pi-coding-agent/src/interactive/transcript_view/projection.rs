use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use super::headers::HeaderRuns;
use super::plan::{Block, Side};
use super::turns::Model;
use crate::interactive::components::block_lines::{Actions, BlockLines, BlockTarget, Indent};
use pi_tui::{ComponentRef, Container, component, same_component};
use serde_json::Value;

pub(in crate::interactive) struct TranscriptRows {
    pub chat: Rc<RefCell<Container>>,
    pub projected: RefCell<Container>,
    pub headers: RefCell<HeaderRuns>,
    pub active: Cell<bool>,
    pub width: Cell<usize>,
    pub painted: Cell<bool>,
    pub first_visible: Cell<Option<(usize, usize)>>,
    pub near: Cell<Option<(usize, usize)>>,
    pub anchor: Cell<Option<(usize, usize)>>,
    pub actions: Actions,
}

impl TranscriptRows {
    pub fn new(chat: Rc<RefCell<Container>>) -> Rc<Self> {
        Rc::new(Self {
            chat,
            projected: RefCell::default(),
            headers: RefCell::default(),
            active: Cell::new(false),
            width: Cell::default(),
            painted: Cell::new(false),
            first_visible: Cell::default(),
            near: Cell::default(),
            anchor: Cell::default(),
            actions: Actions::default(),
        })
    }

    pub fn current(&self) -> &RefCell<Container> {
        if self.active.get() { &self.projected } else { &self.chat }
    }

    pub fn reset_viewport(&self) {
        self.first_visible.set(None);
        self.near.set(None);
        self.anchor.set(None);
    }

    pub fn clear(&self) {
        self.active.set(false);
        self.painted.set(false);
        self.projected.borrow_mut().clear();
        self.headers.borrow_mut().truncate(0);
        self.actions.borrow_mut().clear();
        self.reset_viewport();
    }
}

#[derive(Default)]
pub(super) struct OpenState {
    pub expanded: bool,
    global: Option<bool>,
    manual: HashMap<String, bool>,
    order: VecDeque<String>,
}

impl OpenState {
    pub fn open(&self, block: &Block) -> bool {
        self.manual.get(&block.id).copied().or(self.global).unwrap_or(self.expanded || block.open)
    }

    pub fn set(&mut self, id: &str, value: &Value, current: bool) {
        let value = match value {
            Value::Bool(v) => Some(*v),
            Value::Null => None,
            Value::String(s) if s == "toggle" => Some(!current),
            _ => return,
        };
        if id == "all" {
            self.manual.clear();
            self.order.clear();
            self.global = value;
        } else if let Some(value) = value {
            if self.manual.insert(id.to_owned(), value).is_none() {
                self.order.push_back(id.to_owned());
                if self.order.len() > 4096
                    && let Some(old) = self.order.pop_front()
                {
                    self.manual.remove(&old);
                }
            }
        } else if self.manual.remove(id).is_some() {
            self.order.retain(|key| key != id);
        }
    }
}

#[derive(Clone, Copy)]
struct Position {
    turn: usize,
    source: usize,
}

#[derive(Default)]
pub(super) struct Projection {
    starts: Vec<usize>,
    positions: Vec<Position>,
    cache: HashMap<usize, Cache>,
}

#[derive(Default)]
struct Cache {
    target: Option<Rc<BlockTarget>>,
    headers: HashMap<(String, Side), Rc<RefCell<BlockLines>>>,
    indents: HashMap<usize, ComponentRef>,
}

struct Build<'a> {
    rows: &'a TranscriptRows,
    out: &'a mut Vec<ComponentRef>,
    headers: &'a mut HeaderRuns,
    positions: &'a mut Vec<Position>,
    old: Cache,
    cache: Cache,
    position: Position,
}

impl Build<'_> {
    fn push(&mut self, child: ComponentRef, prefix: &str) {
        self.positions.push(self.position);
        if prefix.is_empty() {
            self.out.push(child);
            return;
        }
        let key = pi_tui::component::component_key(&child);
        let wrapper = self
            .old
            .indents
            .remove(&key)
            .filter(|cached| {
                cached
                    .borrow()
                    .as_any()
                    .downcast_ref::<Indent>()
                    .is_some_and(|row| row.prefix == prefix && same_component(&child, &row.child))
            })
            .unwrap_or_else(|| component(Indent::new(child, prefix.into())));
        self.cache.indents.insert(key, wrapper.clone());
        self.out.push(wrapper);
    }

    fn header(&mut self, owner: &Rc<str>, block: &Rc<Block>, side: Side, prefix: &str) {
        let Some(text) = block.lines(side) else { return };
        let target = self.cache.target.get_or_insert_with(|| {
            self.old
                .target
                .take()
                .filter(|old| old.owner == *owner && Rc::ptr_eq(&old.actions, &self.rows.actions))
                .unwrap_or_else(|| {
                    Rc::new(BlockTarget {
                        turn: self.position.turn,
                        paint_revision: Cell::default(),
                        owner: owner.clone(),
                        actions: self.rows.actions.clone(),
                    })
                })
        });
        if prefix.is_empty() {
            self.headers.push(self.out.len(), target, text.width);
        }
        let key = (block.id.clone(), side);
        let header = self
            .old
            .headers
            .remove(&key)
            .filter(|cached| {
                let row = cached.borrow();
                Rc::ptr_eq(&row.target, target) && row.block == *block
            })
            .unwrap_or_else(|| component(BlockLines::new(target.clone(), block.clone(), side, text.clone())));
        self.cache.headers.insert(key, header.clone());
        self.push(header, prefix);
    }

    fn turn(&mut self, model: &Model, chat: &[ComponentRef], state: &OpenState) {
        let turn = &model.turns[self.position.turn];
        let mut prefix = String::new();
        let mut stack = Vec::new();
        let mut next = 0;
        let mut hidden = 0;
        for index in turn.rows.clone() {
            let row = &model.rows[index];
            if row.id <= hidden {
                continue;
            }
            while let Some(&(end, len)) = stack.last() {
                if end >= row.id {
                    break;
                }
                prefix.truncate(len);
                stack.pop();
            }
            for (source, lead) in chat.iter().enumerate().take(row.source).skip(model.start(index)) {
                self.position.source = source;
                self.push(lead.clone(), &prefix);
            }
            self.position.source = row.source;
            if let Some(plan) = &turn.plan {
                while let Some(block) = plan.blocks.get(next) {
                    if block.from > row.id {
                        break;
                    }
                    next += 1;
                    if block.from < row.id {
                        continue;
                    }
                    let mut end = block.to;
                    if end == plan.seen && turn.running {
                        for tail in &model.rows[index..turn.rows.end] {
                            if tail.id <= plan.seen {
                                continue;
                            }
                            if !block.grows(&tail.facts) {
                                break;
                            }
                            end = tail.id;
                        }
                    }
                    if !state.open(block) {
                        self.header(&plan.owner, block, Side::Lines, &prefix);
                        hidden = end;
                        break;
                    }
                    self.header(&plan.owner, block, Side::OpenLines, &prefix);
                    stack.push((end, prefix.len()));
                    if let Some(indent) = &block.indent {
                        prefix.push_str(indent);
                    }
                }
            }
            if row.id > hidden {
                self.push(chat[row.source].clone(), &prefix);
            }
        }
    }
}

impl Projection {
    pub fn visible(&self, rows: &TranscriptRows) -> Option<(usize, usize)> {
        let (first, last) = rows.near.get()?;
        Some((self.positions.get(first)?.turn, self.positions.get(last)?.turn))
    }

    pub fn splice(&mut self, rows: &TranscriptRows, model: &Model, state: &OpenState, from: usize, anchor: bool) {
        let chat = rows.chat.borrow();
        let mut projected = rows.projected.borrow_mut();
        let saved = rows
            .anchor
            .take()
            .or(rows.first_visible.get())
            .and_then(|(i, offset)| Some((*self.positions.get(i)?, offset)));
        let from = from.min(self.starts.len()).min(model.turns.len());
        let cut = self.starts.get(from).copied().unwrap_or(self.positions.len());
        if self.starts.len() > model.turns.len() {
            self.cache.retain(|turn, _| *turn < model.turns.len());
        }
        self.positions.truncate(cut);
        self.starts.truncate(from);
        projected.children.truncate(cut);
        let mut headers = rows.headers.borrow_mut();
        headers.truncate(cut);
        for turn in from..model.turns.len() {
            self.starts.push(projected.children.len());
            let mut build = Build {
                rows,
                out: &mut projected.children,
                headers: &mut headers,
                positions: &mut self.positions,
                old: self.cache.remove(&turn).unwrap_or_default(),
                cache: Cache::default(),
                position: Position { turn, source: 0 },
            };
            build.turn(model, &chat.children, state);
            if !build.cache.headers.is_empty() || !build.cache.indents.is_empty() {
                self.cache.insert(turn, build.cache);
            }
        }
        for (source, child) in chat.children.iter().enumerate().skip(model.start(model.rows.len())) {
            projected.children.push(child.clone());
            self.positions.push(Position { turn: model.turns.len().saturating_sub(1), source });
        }
        if anchor
            && let Some((old, offset)) = saved
            && old.turn >= from
            && !self.positions.is_empty()
        {
            let i = self.positions.partition_point(|pos| pos.source < old.source);
            let i = if self.positions.get(i).is_some_and(|p| p.source == old.source) { i } else { i.saturating_sub(1) };
            let offset = if self.positions[i].source == old.source { offset } else { 0 };
            rows.anchor.set(Some((i, offset)));
        }
        rows.active.set(true);
    }
}
