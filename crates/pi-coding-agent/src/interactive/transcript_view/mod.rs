#[cfg(test)]
mod bench;
#[cfg(test)]
mod bench_frames;
mod facts;
mod headers;
mod lines;
#[cfg(test)]
mod model_tests;
pub(super) mod plan;
pub(super) mod projection;
#[cfg(test)]
mod projection_tests;
mod replies;
mod requests;
mod turns;

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pi_tui::ScrollViewScrollToOptions;
use serde_json::{Value, json};

use super::bridge::UiEvent;
use super::mode::InteractiveMode;
use crate::extensions::ExtensionRunner;
use projection::{OpenState, Projection, TranscriptRows};
use replies::Failures;
use requests::{Batch, Requests};
use turns::Model;

#[derive(Default)]
pub(super) struct TranscriptView {
    model: Model,
    generation: u64,
    open: OpenState,
    projection: Projection,
    requests: Requests,
    failures: Failures,
    reply: Option<(Batch, Result<Value, String>)>,
    dirty: bool,
    running: bool,
    hidden: bool,
    changed: Option<usize>,
}

impl TranscriptView {
    fn redraw(&mut self, index: usize) {
        self.changed = Some(self.changed.map_or(index, |first| first.min(index)));
    }

    pub(super) fn event(&mut self, event: &UiEvent) {
        match event {
            UiEvent::AgentStart => self.running = true,
            UiEvent::AgentSettled { .. } => self.running = false,
            UiEvent::MessageStart(_)
            | UiEvent::MessageEnd(_)
            | UiEvent::ToolStart { .. }
            | UiEvent::ToolEnd { .. }
            | UiEvent::EntryAppended(_)
            | UiEvent::CacheMiss(_)
            | UiEvent::AgentEnd => {}
            _ => return,
        }
        self.dirty = true;
    }

    fn set(&mut self, id: &str, value: &Value) {
        let target = self.model.turns.iter().enumerate().rev().find_map(|(i, t)| {
            let plan = t.plan.as_ref()?;
            let block = if matches!(id, "last" | "all") {
                plan.last()
            } else {
                plan.blocks.iter().find(|b| b.id == id).map(Rc::as_ref)
            }?;
            Some((i, block))
        });
        if id == "all" {
            self.open.set(id, value, target.is_some_and(|(_, block)| self.open.open(block)));
            self.redraw(0);
        } else if let Some((i, block)) = target {
            self.open.set(&block.id, value, self.open.open(block));
            self.redraw(i);
        }
    }

    fn actions(&mut self, mode: &InteractiveMode, runner: &Arc<ExtensionRunner>, rows: &TranscriptRows) {
        for click in rows.actions.take() {
            let Some(plan) = self.model.turns.get(click.turn).and_then(|t| t.plan.as_ref()) else { continue };
            if click.owner != plan.owner || !plan.blocks.iter().any(|b| b.id == click.block.id) {
                continue;
            }
            let value = match click.action.as_str() {
                "open" => Value::Bool(true),
                "close" => Value::Bool(false),
                "toggle" => json!("toggle"),
                _ => {
                    let e = click.event;
                    let action = json!({"turnId":self.model.id(click.turn),"blockId":click.block.id,"action":click.action,"on":click.side,
                        "line":e.y,"col":e.x,"button":e.button,"clickCount":e.click_count.unwrap_or(1),"shift":e.shift,"alt":e.alt,"ctrl":e.ctrl});
                    let runner = runner.clone();
                    let owner = json!(click.owner.as_ref());
                    tokio::task::spawn_local(async move {
                        let _ = tokio::time::timeout(
                            Duration::from_secs(2),
                            runner.call_json("transcriptAction", vec![owner, action]),
                        )
                        .await;
                    });
                    continue;
                }
            };
            let scroll = &mode.ui.transcript;
            if scroll.is_following_end() {
                scroll.scroll_to(scroll.scroll_top() as i64, ScrollViewScrollToOptions { disable_follow: true });
            }
            self.open.set(&click.block.id, &value, self.open.open(&click.block));
            self.redraw(click.turn);
        }
    }

    fn schedule(&mut self, mode: &InteractiveMode, runner: Arc<ExtensionRunner>, now: Instant) {
        if mode.planning.get() {
            return;
        }
        let Some((batch, request)) = self.requests.request(&mut self.model, self.generation, self.hidden, now) else {
            return;
        };
        mode.planning.set(true);
        let weak = mode.weak.clone();
        let skip = json!(self.failures.disabled);
        tokio::task::spawn_local(async move {
            let call = runner.call_json("planTranscript", vec![request, skip]);
            // Allow 250 ms for JS to return other plans after a view times out.
            let result = tokio::time::timeout(Duration::from_millis(2250), call)
                .await
                .map_err(|_| "Transcript view timed out".to_string())
                .and_then(|r| r.map_err(|e| e.message));
            let Some(mode) = weak.upgrade() else { return };
            mode.planning.set(false);
            mode.bridge.waker().wake();
            if let Some(view) = mode.views.borrow_mut().as_mut()
                && view.generation == batch.generation
                && view.model.epoch == batch.epoch
            {
                view.reply = Some((batch, result));
            }
        });
    }
}

impl InteractiveMode {
    pub(super) fn set_transcript_block(&self, id: &str, value: &Value) {
        if let Some(view) = self.views.borrow_mut().as_mut() {
            view.set(id, value);
            self.request_render();
        }
    }

    pub(super) fn refresh_transcript(&self, ids: Option<&[String]>) {
        if let Some(view) = self.views.borrow_mut().as_mut() {
            view.requests.refresh(&mut view.model, ids, !self.tui().is_viewport(), Instant::now());
            self.bridge.waker().wake();
        }
    }

    pub(super) fn sync_transcript_view(&self) {
        // Avoid session and registry locks when no views are registered.
        if !self.view_registry_changed.replace(false) && self.views.borrow().is_none() {
            return;
        }
        let runner = self.session().extension_runner();
        let generation = runner.as_ref().map_or(0, |r| r.transcript_generation());
        let rows = &self.ui.rows;
        let mut slot = self.views.borrow_mut();
        if generation == 0 || generation == self.disabled_views.get() {
            if slot.take().is_some() {
                self.tui().reset_text_selection();
                rows.clear();
                self.request_render();
            }
            return;
        }
        let Some(runner) = runner else { return };
        let regular = !self.tui().is_viewport();
        let now = Instant::now();
        let (expanded, hidden) = {
            let state = self.state.borrow();
            (state.tool_output_expanded, state.hide_thinking_block)
        };
        let view = slot.get_or_insert_with(|| {
            Box::new(TranscriptView { running: self.session().is_streaming(), hidden, ..Default::default() })
        });
        let registered = view.generation != generation;
        let epoch = view.model.epoch;
        let structural = view.model.sync(&rows.chat.borrow().children, std::mem::take(&mut view.dirty), view.running);
        if epoch != view.model.epoch || registered {
            self.tui().reset_text_selection();
            rows.clear();
            view.generation = generation;
            view.projection = Projection::default();
            view.reply = None;
            if registered {
                view.failures = Failures::default();
            }
            view.failures.reported.clear();
            for turn in &mut view.model.turns {
                turn.set_plan(None, &mut view.model.plan_bytes);
                turn.asked = false;
                turn.changed();
            }
            view.requests.reset(&view.model, regular, now);
            view.requests.changed(&view.model, 0);
            view.redraw(0);
        }
        if let Some(index) = structural {
            view.requests.changed(&view.model, index);
            view.redraw(index);
        }
        if view.open.expanded != expanded {
            view.open = OpenState::default();
            view.open.expanded = expanded;
            for row in &mut view.model.rows {
                if let facts::Facts::Tool(tool) = &mut row.facts {
                    tool.expanded = expanded;
                }
            }
            view.redraw(0);
        }
        if hidden != view.hidden {
            view.hidden = hidden;
            view.requests.refresh(&mut view.model, None, regular, now);
        }
        view.actions(self, &runner, rows);
        // Keep click targets in place until release, but bound the wait if release never arrives.
        if !regular && (view.reply.is_some() || view.changed.is_some()) && self.tui().pending_selection_click() {
            let deadline = *view.requests.press.get_or_insert(now + Duration::from_secs(2));
            if now < deadline {
                view.requests.arm(now);
                return;
            }
            self.tui().reset_text_selection();
        }
        view.requests.press = None;
        let mut warnings = Vec::new();
        if let Some((batch, result)) = view.reply.take() {
            warnings = view.reply(&runner, batch, result);
        }
        if !view.failures.disabled.is_empty()
            && view.failures.disabled.len() == runner.registry().transcript_views.len()
        {
            self.disabled_views.set(generation);
            self.tui().reset_text_selection();
            rows.clear();
            *slot = None;
            self.request_render();
        } else {
            let range = view.projection.visible(rows);
            view.requests.viewport(&mut view.model, rows.width.get(), range, now);
            view.schedule(self, runner, now);
            view.requests.release_replay(now);
            if (view.requests.replay.is_none() || structural.is_some() || !rows.active.get())
                && let Some(from) = view.changed.take()
            {
                let scroll = &self.ui.transcript;
                view.projection.splice(rows, &view.model, &view.open, from, !regular && !scroll.is_following_end());
                if !regular && self.tui().has_active_selection() && range.is_some_and(|(_, last)| from <= last) {
                    self.tui().reset_text_selection();
                }
                self.request_render();
            }
            view.requests.arm(now);
        }
        drop(slot);
        for message in warnings {
            self.show_warning(&message);
        }
    }
}
