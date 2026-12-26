//! Timer queue for `setTimeout` and `setInterval`, ordered by deadline then creation.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::time::{Duration, Instant};

use rquickjs::{Function, Persistent};

struct Immediate {
    id: u64,
    callback: Persistent<Function<'static>>,
    referenced: bool,
}

#[derive(Default)]
pub(crate) struct Immediates(VecDeque<Immediate>);

impl Immediates {
    pub fn insert(&mut self, id: u64, callback: Persistent<Function<'static>>) {
        self.0.push_back(Immediate { id, callback, referenced: true });
    }

    pub fn remove(&mut self, id: u64) {
        self.0.retain(|item| item.id != id);
    }

    pub fn set_referenced(&mut self, id: u64, referenced: bool) {
        if let Some(item) = self.0.iter_mut().find(|item| item.id == id) {
            item.referenced = referenced;
        }
    }

    pub fn is_referenced(&self, id: u64) -> bool {
        self.0.iter().any(|item| item.id == id && item.referenced)
    }

    pub fn has_referenced(&self) -> bool {
        self.0.iter().any(|item| item.referenced)
    }

    pub fn last_id(&self) -> Option<u64> {
        self.0.back().map(|item| item.id)
    }

    pub fn pop_through(&mut self, last: u64) -> Option<Persistent<Function<'static>>> {
        if self.0.front()?.id > last {
            return None;
        }
        self.0.pop_front().map(|item| item.callback)
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

struct Timer {
    callback: Persistent<Function<'static>>,
    deadline: Instant,
    delay: Duration,
    repeat: bool,
    referenced: bool,
}

#[derive(Default)]
pub(crate) struct Timers {
    queue: BTreeSet<(Instant, u64)>,
    entries: HashMap<u64, Timer>,
}

impl Timers {
    pub fn insert(&mut self, id: u64, callback: Persistent<Function<'static>>, delay: Duration, repeat: bool) {
        let deadline = Instant::now() + delay;
        self.queue.insert((deadline, id));
        self.entries.insert(id, Timer { callback, deadline, delay, repeat, referenced: true });
    }

    pub fn remove(&mut self, id: u64) {
        if let Some(timer) = self.entries.remove(&id) {
            self.queue.remove(&(timer.deadline, id));
        }
    }

    pub fn set_referenced(&mut self, id: u64, referenced: bool) {
        if let Some(timer) = self.entries.get_mut(&id) {
            timer.referenced = referenced;
        }
    }

    pub fn is_referenced(&self, id: u64) -> bool {
        self.entries.get(&id).is_some_and(|timer| timer.referenced)
    }

    /// Restart the timer's delay from now (`timeout.refresh()`).
    pub fn refresh(&mut self, id: u64) {
        if let Some(timer) = self.entries.get_mut(&id) {
            self.queue.remove(&(timer.deadline, id));
            timer.deadline = Instant::now() + timer.delay;
            self.queue.insert((timer.deadline, id));
        }
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.queue.first().map(|(deadline, _)| *deadline)
    }

    pub fn has_referenced(&self) -> bool {
        self.entries.values().any(|timer| timer.referenced)
    }

    /// Take the next timer due at `now`. Intervals are re-armed; timeouts are removed.
    pub fn pop_due(&mut self, now: Instant) -> Option<Persistent<Function<'static>>> {
        let (deadline, id) = *self.queue.first()?;
        if deadline > now {
            return None;
        }
        self.queue.remove(&(deadline, id));
        let timer = self.entries.get_mut(&id)?;
        let callback = timer.callback.clone();
        if timer.repeat {
            // From when the callback runs, not when the batch began, so a late batch cannot bunch the ticks.
            timer.deadline = Instant::now().max(now) + timer.delay.max(Duration::from_millis(1));
            self.queue.insert((timer.deadline, id));
        } else {
            self.entries.remove(&id);
        }
        Some(callback)
    }

    pub fn clear(&mut self) {
        self.queue.clear();
        self.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{JsRuntime, JsRuntimeOptions, state::state};

    #[tokio::test]
    async fn active_turn_runs_due_unref_timer_after_check() {
        let dir = tempfile::tempdir().unwrap();
        let mut options = JsRuntimeOptions::new(dir.path());
        options.tokio = Some(tokio::runtime::Handle::current());
        let runtime = JsRuntime::new(options).unwrap();
        runtime
            .post(|scope| {
                let ctx = scope.ctx();
                let state = state();
                state.emit_before_exit.set(true);
                ctx.eval::<(), _>(
                    r#"
                globalThis.events = [];
                setImmediate(() => events.push("check"));
                process.once("beforeExit", () => events.push("before"));
                void 0;
            "#,
                )
                .unwrap();
                // Insert an already due timer without relying on wall-clock scheduling.
                let callback = ctx.eval::<Function, _>("() => events.push('due')").unwrap();
                let id = state.next_id();
                let mut timers = state.timers.borrow_mut();
                timers.insert(id, Persistent::save(ctx, callback), Duration::ZERO, false);
                timers.set_referenced(id, false);
            })
            .unwrap();
        let stage = dir.path().join("stage");
        tokio::time::timeout(Duration::from_secs(30), async {
            std::fs::write(&stage, "wait for beforeExit").unwrap();
            runtime.idle().await.unwrap();
            std::fs::write(&stage, "read event order").unwrap();
            let result = runtime.eval("events").await.unwrap().into_json();
            assert_eq!(result, serde_json::json!(["check", "due", "before"]));
        })
        .await
        .unwrap_or_else(|_| panic!("timed out at {}", std::fs::read_to_string(stage).unwrap()));
    }
}
