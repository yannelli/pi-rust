//! Idle settlement by scope and the expiry of kept context ranges (upstream `#settleIdle`, `#idleOrder`).
//!
//! A task change can change the idleness only of the conversations above it, so a commit settles only those; an
//! unknown chain, or a chain load that resolved one, checks every scope. Idle kept contexts sit in an index ordered by
//! `idle_since`, so neither an expiry nor finding the next one scans every kept context.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashSet};

use super::ownership::Step;
use super::{Node, SchedState, Scheduler};
use crate::harness::util::lock;
use crate::ids::ConversationId;
use crate::types::TaskRecord;

/// An idle period's start, totally ordered for the expiry index.
#[derive(Clone, Copy, Debug)]
pub(crate) struct IdleSince(pub f64);

impl PartialEq for IdleSince {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for IdleSince {}

impl PartialOrd for IdleSince {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for IdleSince {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// The kept contexts' idle state against a full recompute, for tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IdleState {
    /// Kept context ranges.
    pub contexts: usize,
    /// Kept context ranges in an idle period.
    pub idle_contexts: usize,
    /// Disagreements with a full recompute: an idle period without an idle conversation or the reverse, or an expiry
    /// index entry that differs from the idle periods.
    pub idle_mismatches: usize,
    /// Idle checks that covered every scope.
    pub full_idle_checks: usize,
}

impl SchedState {
    /// Start the idle period of the kept context of `id` at `since`, in the expiry order.
    pub(super) fn mark_idle(&mut self, id: ConversationId, since: f64) {
        let Some(kept) = self.contexts.get_mut(&id) else { return };
        if let Some(previous) = kept.idle_since.replace(since) {
            self.idle_order.remove(&(IdleSince(previous), id));
        }
        self.idle_order.insert((IdleSince(since), id));
    }

    /// End the idle period of the kept context of `id`, if one runs.
    pub(super) fn mark_busy(&mut self, id: ConversationId) {
        let Some(kept) = self.contexts.get_mut(&id) else { return };
        if let Some(previous) = kept.idle_since.take() {
            self.idle_order.remove(&(IdleSince(previous), id));
        }
    }

    /// Forget a kept context, idle or not, and its place in the expiry order.
    pub(super) fn drop_context(&mut self, id: ConversationId) {
        if let Some(since) = self.contexts.remove(&id).and_then(|kept| kept.idle_since) {
            self.idle_order.remove(&(IdleSince(since), id));
        }
    }

    /// Drop the kept contexts idle for at least `retention`, oldest first; with no retention, every idle one, also
    /// those whose idle period a clock that went back makes start after `now`.
    pub(super) fn expire_contexts(&mut self, now: f64, retention: f64) {
        while let Some(&(IdleSince(since), id)) = self.idle_order.first() {
            if retention > 0.0 && now - since < retention {
                return;
            }
            self.drop_context(id);
        }
    }

    /// When the oldest idle context expires.
    pub(super) fn next_expiry(&self, retention: f64) -> Option<f64> {
        self.idle_order.first().map(|(IdleSince(since), _)| since + retention)
    }

    /// Add the conversations above `record` to `scopes`: those whose idleness a change of it can change. False when a
    /// node on the way up is not known. A conversation already in `scopes` has everything above it there too.
    pub(super) fn add_scopes_above(&self, record: &TaskRecord, scopes: &mut HashSet<ConversationId>) -> bool {
        for step in self.above(Node::of(record), None) {
            match step {
                Step::Unknown => return false,
                Step::Conversation(id) if !scopes.insert(id) => return true,
                _ => {}
            }
        }
        true
    }

    /// Whether a live task's chain is not loaded yet: one `idle()` counts as inside every scope it may be in.
    pub(super) fn live_unloaded(&self) -> bool {
        self.unloaded.iter().any(|id| self.live.contains_key(id))
    }

    fn idle_state(&self) -> IdleState {
        let mut state = IdleState {
            contexts: self.contexts.len(),
            full_idle_checks: self.full_idle_checks,
            ..IdleState::default()
        };
        for (id, kept) in &self.contexts {
            state.idle_contexts += usize::from(kept.idle_since.is_some());
            state.idle_mismatches += usize::from(kept.idle_since.is_some() != self.idle(Some(*id)));
            let indexed = kept.idle_since.is_some_and(|since| self.idle_order.contains(&(IdleSince(since), *id)));
            state.idle_mismatches += usize::from(kept.idle_since.is_some() != indexed);
        }
        for (IdleSince(since), id) in &self.idle_order {
            let kept = self.contexts.get(id).and_then(|kept| kept.idle_since);
            state.idle_mismatches += usize::from(kept != Some(*since));
        }
        state
    }
}

impl Scheduler {
    /// `context_retention_ms` of the settings.
    pub(super) fn context_retention_ms(&self) -> f64 {
        self.core.settings().context_retention_ms
    }

    /// The kept contexts' idle state and its disagreements with a full recompute, for tests.
    pub fn idle_state(&self) -> IdleState {
        lock(&self.state).idle_state()
    }

    /// After task changes below the conversations in `scopes` (every conversation when `None`): resolve their idle
    /// waiters and the Harness-wide ones, drop the kept contexts whose idle period passed the retention, then start or
    /// end the idle periods of the kept contexts in `scopes`.
    pub(crate) fn settle_idle(&self, scopes: Option<&HashSet<ConversationId>>) {
        let retention = self.context_retention_ms();
        let now = self.core.now();
        let idle_keys = {
            let mut state = lock(&self.state);
            let all = std::mem::take(&mut state.unknowns_changed) || scopes.is_none();
            if all {
                state.full_idle_checks += 1;
            }
            let scopes = if all { None } else { scopes };
            let keys = self.idle_keys(&state, scopes);
            // Expired first: a context past its retention is dropped even when the same commit makes it busy again.
            state.expire_contexts(now, retention);
            let ids: Vec<ConversationId> = match scopes {
                None => state.contexts.keys().copied().collect(),
                Some(scopes) => scopes.iter().copied().collect(),
            };
            for id in ids {
                let Some(kept) = state.contexts.get(&id) else { continue };
                let was_idle = kept.idle_since.is_some();
                if !state.idle(Some(id)) {
                    state.mark_busy(id);
                } else if retention <= 0.0 {
                    state.drop_context(id);
                } else if !was_idle {
                    state.mark_idle(id, now);
                }
            }
            keys
        };
        self.resolve_idle(idle_keys);
        self.schedule_expiry();
    }

    /// At the end of a reconcile pass: its commit's task changes were settled at their publication, so a waiter that
    /// asked for the pass checks again, and expiry is checked for hosts that decline the expiry timer. What a chain load
    /// resolved can make any scope idle: then every scope is settled.
    pub(super) fn settle_idle_after_reconcile(&self) {
        let (now, retention) = (self.core.now(), self.context_retention_ms());
        let keys = {
            let mut state = lock(&self.state);
            if state.unknowns_changed {
                drop(state);
                self.settle_idle(None);
                return;
            }
            state.expire_contexts(now, retention);
            self.idle_keys(&state, None)
        };
        self.resolve_idle(keys);
        self.schedule_expiry();
    }

    /// Idle waiter keys that are idle now: those of the conversations in `scopes` (all when `None`) and the
    /// Harness-wide ones.
    fn idle_keys(&self, state: &SchedState, scopes: Option<&HashSet<ConversationId>>) -> Vec<Option<ConversationId>> {
        let keys = self.idle_waiters.keys().into_iter();
        let in_scope = |key: &Option<ConversationId>| match (key, scopes) {
            (Some(id), Some(scopes)) => scopes.contains(id),
            _ => true,
        };
        keys.filter(|key| in_scope(key) && state.idle(*key)).collect()
    }

    fn resolve_idle(&self, keys: Vec<Option<ConversationId>>) {
        for key in keys {
            self.idle_waiters.resolve(&key, ());
        }
    }

    /// Drop the expired contexts when the earliest idle context expires, on a background timer. Where the host
    /// declines it, none is kept, and task changes and reconcile passes alone check expiry.
    pub(crate) fn schedule_expiry(&self) {
        let retention = self.context_retention_ms();
        let (at, replaced) = {
            let mut state = lock(&self.state);
            let at = state.next_expiry(retention);
            if at.is_some() && state.expiry.as_ref().map(|(at, _)| *at) == at {
                return;
            }
            (at.filter(|_| !state.closing), state.expiry.take())
        };
        if let Some((_, disarm)) = replaced {
            disarm();
        }
        let Some(at) = at else { return };
        let weak = self.weak.clone();
        let expire = Box::new(move || {
            if let Some(scheduler) = weak.upgrade() {
                let (now, retention) = (scheduler.core.now(), scheduler.context_retention_ms());
                {
                    let mut state = lock(&scheduler.state);
                    state.expiry = None;
                    state.expire_contexts(now, retention);
                }
                scheduler.schedule_expiry();
            }
        });
        let Some(disarm) = self.core.timers.background(expire, at - self.core.now()) else { return };
        let stale = lock(&self.state).expiry.replace((at, disarm));
        if let Some((_, disarm)) = stale {
            disarm();
        }
    }
}

/// An expiry index of `(idle start, conversation)`, oldest first.
pub(crate) type IdleOrder = BTreeSet<(IdleSince, ConversationId)>;
