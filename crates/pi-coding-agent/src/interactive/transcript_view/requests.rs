//! Timers wake the TUI for pending deadlines, not to poll extensions.
use pi_tui::ui_loop::{TimerId, clear_timer, set_timeout};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use super::turns::Model;

pub(super) const MAX_BYTES: usize = 256 * 1024;
pub(super) const MAX_ROWS: usize = 2000;
const BATCH: usize = 64;
const BUDGET: usize = 512;

pub(super) struct Asked {
    pub index: usize,
    pub revision: u64,
    pub seen: u32,
    pub running: bool,
}

pub(super) struct Batch {
    pub epoch: u64,
    pub generation: u64,
    pub turns: Vec<Asked>,
}

#[derive(Default)]
pub(super) struct Requests {
    queue: BTreeSet<usize>,
    last_running: Option<(usize, Instant)>,
    floor: usize,
    visible: Option<(usize, usize)>,
    width: usize,
    resize: Option<Instant>,
    throttle: Option<Instant>,
    timer: Option<(Instant, TimerId)>,
    pub replay: Option<Instant>,
    pub press: Option<Instant>,
    pub in_flight: bool,
}

impl Drop for Requests {
    fn drop(&mut self) {
        if let Some((_, id)) = self.timer.take() {
            clear_timer(id);
        }
    }
}

impl Requests {
    pub fn reset(&mut self, model: &Model, regular: bool, now: Instant) {
        *self = Self::default();
        self.floor = model.turns.len().saturating_sub(BUDGET);
        if regular && model.turns.len() > 1 {
            self.replay = Some(now + Duration::from_millis(300));
        }
    }

    pub fn refresh(&mut self, model: &mut Model, ids: Option<&[String]>, regular: bool, now: Instant) {
        self.last_running = None;
        if let Some(ids) = ids {
            for id in ids {
                if let Some((epoch, index)) = id.split_once('.')
                    && epoch.parse() == Ok(model.epoch)
                    && let Ok(index) = index.parse::<usize>()
                    && let Some(turn) = model.turns.get_mut(index)
                {
                    turn.changed();
                    self.queue.insert(index);
                }
            }
        } else {
            if regular {
                self.replay = Some(now + Duration::from_millis(300));
            }
            for (index, turn) in model.turns.iter_mut().enumerate() {
                if turn.asked || index >= self.floor {
                    turn.changed();
                    self.queue.insert(index);
                }
            }
        }
    }

    pub fn changed(&mut self, model: &Model, from: usize) {
        self.queue.split_off(&model.turns.len());
        self.queue.extend(
            (from..model.turns.len()).filter(|&i| model.turns[i].stale && (i >= self.floor || model.turns[i].asked)),
        );
    }

    pub fn viewport(&mut self, model: &mut Model, width: usize, range: Option<(usize, usize)>, now: Instant) {
        let resized = self.width != width && self.width != 0;
        self.width = width;
        if resized {
            self.resize = Some(now + Duration::from_millis(150));
        }
        let refresh = self.resize.is_some_and(|deadline| now >= deadline);
        if refresh {
            self.resize = None;
        }
        if !refresh && self.visible == range {
            return;
        }
        self.visible = range;
        let len = model.turns.len();
        let (start, end) = range.unwrap_or((len.saturating_sub(BATCH), len.saturating_sub(1)));
        for index in start..=end {
            let Some(turn) = model.turns.get_mut(index) else { break };
            if refresh {
                turn.changed();
            }
            if turn.stale {
                self.queue.insert(index);
            }
        }
    }

    pub fn request(
        &mut self,
        model: &mut Model,
        generation: u64,
        hidden: bool,
        now: Instant,
    ) -> Option<(Batch, Value)> {
        if self.in_flight || self.queue.is_empty() || self.width == 0 {
            return None;
        }
        let mut turns = Vec::new();
        let mut sent = Vec::new();
        let mut bytes = 128;
        let mut rows = 0;
        let (first, last) = self.visible.unwrap_or((model.turns.len().saturating_sub(BATCH), model.turns.len()));
        let candidates = self
            .queue
            .range(first..=last)
            .rev()
            .chain(self.queue.iter().rev().filter(|&i| !(first..=last).contains(i)))
            .copied()
            .take(BATCH + 1)
            .collect::<Vec<_>>();
        self.throttle = None;
        for index in candidates {
            if sent.len() == BATCH {
                break;
            }
            let id = model.id(index);
            let turn = &mut model.turns[index];
            if turn.running
                && let Some((previous, when)) = self.last_running
                && index == previous
            {
                let due = when + Duration::from_millis(if turn.rows.len() > 500 { 500 } else { 100 });
                if now < due {
                    self.throttle = Some(due);
                    continue;
                }
            }
            if turn.rows.is_empty() || turn.rows.len() > MAX_ROWS {
                self.queue.remove(&index);
                turn.stale = false;
                continue;
            }
            if rows + turn.rows.len() > MAX_ROWS {
                break;
            }
            let slice = &model.rows[turn.rows.clone()];
            let value = turn.request(&id, slice);
            let size = serde_json::to_vec(&value).ok()?.len() + 1;
            if size + bytes > MAX_BYTES {
                if !sent.is_empty() {
                    break;
                }
                self.queue.remove(&index);
                turn.stale = false;
                continue;
            }
            rows += slice.len();
            bytes += size;
            if turn.running {
                self.last_running = Some((index, now));
            }
            self.queue.remove(&index);
            turn.asked = true;
            turn.stale = false;
            sent.push(Asked { index, revision: turn.rev, seen: slice.last()?.id, running: turn.running });
            turns.push(value);
        }
        if turns.is_empty() {
            return None;
        }
        self.in_flight = true;
        let mut request = json!({"width":self.width,"thinkingHidden":hidden});
        request["turns"] = Value::Array(turns);
        Some((Batch { epoch: model.epoch, generation, turns: sent }, request))
    }

    pub fn release_replay(&mut self, now: Instant) -> bool {
        if self.replay.is_some_and(|deadline| now >= deadline || (self.queue.is_empty() && !self.in_flight)) {
            self.replay = None;
            true
        } else {
            false
        }
    }

    pub fn arm(&mut self, now: Instant) {
        let next = self.press.or_else(|| [self.resize, self.throttle, self.replay].into_iter().flatten().min());
        if self.timer.as_ref().map(|t| t.0) == next {
            return;
        }
        if let Some((_, id)) = self.timer.take() {
            clear_timer(id);
        }
        if let Some(at) = next {
            self.timer = Some((at, set_timeout(at.saturating_duration_since(now), || {})));
        }
    }
}
