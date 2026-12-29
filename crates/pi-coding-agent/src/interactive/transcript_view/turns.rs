use std::cell::RefCell;
use std::ops::Range;
use std::rc::{Rc, Weak};

use pi_tui::{Component, ComponentRef, Spacer};
use serde_json::{Value, json};

use super::facts::{Facts, says_something};
use super::plan::Plan;
use crate::interactive::components::AssistantMessageComponent;

type WeakRow = Weak<RefCell<dyn Component>>;

pub(super) struct Row {
    pub id: u32,
    pub source: usize,
    pub component: WeakRow,
    pub facts: Facts,
}

#[derive(Default)]
pub(super) struct Turn {
    pub rows: Range<usize>,
    pub running: bool,
    pub rev: u64,
    pub asked: bool,
    pub stale: bool,
    pub plan: Option<Plan>,
}

impl Turn {
    pub fn set_plan(&mut self, plan: Option<Plan>, total: &mut usize) -> bool {
        if self.plan == plan {
            return false;
        }
        if let Some(old) = &self.plan {
            *total -= old.bytes;
        }
        if let Some(next) = &plan {
            *total += next.bytes;
        }
        self.plan = plan;
        true
    }

    pub fn changed(&mut self) {
        self.rev += 1;
        self.stale = true;
    }

    pub fn request(&self, id: &str, rows: &[Row]) -> Value {
        let mut turn = json!({
            "id": id,
            "state": if self.running {"running"} else {"settled"},
        });
        if !self.running
            && let Some(outcome) = rows.iter().rev().find_map(|r| r.facts.outcome())
        {
            turn["outcome"] = json!(outcome);
        }
        turn["rows"] = Value::Array(
            rows.iter()
                .map(|row| {
                    let mut value = json!(row.facts);
                    value["id"] = json!(row.id);
                    value
                })
                .collect(),
        );
        turn
    }
}

#[derive(Default)]
pub(super) struct Model {
    pub epoch: u64,
    pub rows: Vec<Row>,
    pub turns: Vec<Turn>,
    pub plan_bytes: usize,
    next_id: u32,
    length: usize,
    first: Option<WeakRow>,
    last: Option<WeakRow>,
    stream: Option<usize>,
}

fn same(identity: &Option<WeakRow>, row: Option<&ComponentRef>) -> bool {
    match (identity, row) {
        (None, None) => true,
        (Some(old), Some(new)) => old.ptr_eq(&Rc::downgrade(new)),
        _ => false,
    }
}

impl Model {
    pub fn id(&self, index: usize) -> String {
        format!("{}.{index}", self.epoch)
    }

    pub fn trim_plans(&mut self, limit: usize) -> Option<usize> {
        if self.plan_bytes <= limit {
            return None;
        }
        let mut first = None;
        for (index, turn) in self.turns.iter_mut().enumerate() {
            if turn.set_plan(None, &mut self.plan_bytes) {
                turn.stale = true;
                first.get_or_insert(index);
                if self.plan_bytes <= limit {
                    break;
                }
            }
        }
        first
    }

    pub fn start(&self, index: usize) -> usize {
        index.checked_sub(1).map_or(0, |i| self.rows[i].source + 1)
    }

    // Only the tail changes unless the chat is cleared. Inserting before a streaming
    // assistant replaces the tail. Weak references prevent address reuse.
    pub fn sync(&mut self, children: &[ComponentRef], dirty: bool, running: bool) -> Option<usize> {
        let mut changed = None;
        if !same(&self.first, children.first()) {
            *self = Self { epoch: self.epoch + 1, first: children.first().map(Rc::downgrade), ..Self::default() };
            changed = Some(0);
        }
        if self.length != children.len() || !same(&self.last, children.last()) {
            let mut keep = self.rows.len();
            while keep > 0 {
                let row = &self.rows[keep - 1];
                if children.get(row.source).is_some_and(|child| row.component.ptr_eq(&Rc::downgrade(child))) {
                    break;
                }
                keep -= 1;
            }
            if keep < self.rows.len() {
                self.rows.truncate(keep);
                if self.stream.is_some_and(|i| i >= keep) {
                    self.stream = None;
                }
                let cut = self.turns.partition_point(|turn| turn.rows.start < keep);
                for turn in self.turns.drain(cut..) {
                    if let Some(plan) = turn.plan {
                        self.plan_bytes -= plan.bytes;
                    }
                }
                if let Some(turn) = self.turns.last_mut() {
                    turn.rows.end = keep;
                    turn.set_plan(None, &mut self.plan_bytes);
                    turn.changed();
                }
            }
            changed.get_or_insert(self.turns.len().saturating_sub(1));
            let start = self.start(keep);
            for (source, child) in children.iter().enumerate().skip(start) {
                let component = child.borrow();
                if component.as_any().is::<Spacer>() {
                    continue;
                }
                let facts = Facts::read(&*component);
                let continuation = matches!(facts, Facts::User { skill: None, .. })
                    && self.rows.last().is_some_and(|r| matches!(r.facts, Facts::User { skill: Some(_), .. }));
                if self.turns.is_empty() || (matches!(facts, Facts::User { .. }) && !continuation) {
                    if let Some(previous) = self.turns.last_mut()
                        && previous.running
                    {
                        previous.running = false;
                        previous.changed();
                    }
                    let index = self.rows.len();
                    self.turns.push(Turn { rows: index..index, ..Default::default() });
                }
                if matches!(facts, Facts::Assistant { streaming: true, .. }) {
                    self.stream = Some(self.rows.len());
                }
                self.next_id += 1;
                self.rows.push(Row { id: self.next_id, source, component: Rc::downgrade(child), facts });
                let turn = self.turns.last_mut().unwrap();
                turn.rows.end += 1;
                turn.changed();
            }
            self.length = children.len();
            self.last = children.last().map(Rc::downgrade);
        }
        let last_index = self.turns.len().saturating_sub(1);
        let Some(turn) = self.turns.last_mut() else { return changed };
        if dirty {
            let mut updated = false;
            for row in &mut self.rows[turn.rows.clone()] {
                updated |= row.facts.update(&*children[row.source].borrow());
            }
            if updated {
                turn.changed();
                changed.get_or_insert(last_index);
            }
        }
        if let Some(index) = self.stream {
            let row = &mut self.rows[index];
            if let Facts::Assistant { text, streaming: true, .. } = &mut row.facts {
                if !*text
                    && children[row.source]
                        .borrow()
                        .as_any()
                        .downcast_ref::<AssistantMessageComponent>()
                        .is_some_and(says_something)
                {
                    *text = true;
                    turn.changed();
                    changed.get_or_insert(last_index);
                }
            } else {
                self.stream = None;
            }
        }
        if turn.running != running {
            turn.running = running;
            turn.changed();
            changed.get_or_insert(last_index);
        }
        changed
    }
}
