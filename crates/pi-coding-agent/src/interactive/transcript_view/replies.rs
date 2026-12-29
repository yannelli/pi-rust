use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::TranscriptView;
use super::plan::Plan;
use super::requests::Batch;
use crate::extensions::{ExtensionError, ExtensionRunner};

const TEXT_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Failures {
    pub disabled: HashSet<String>,
    pub reported: HashSet<String>,
    pub consecutive: HashMap<String, u8>,
}

impl TranscriptView {
    pub(super) fn reply(
        &mut self,
        runner: &ExtensionRunner,
        batch: Batch,
        reply: Result<Value, String>,
    ) -> Vec<String> {
        if batch.epoch != self.model.epoch || batch.generation != self.generation {
            return Vec::new();
        }
        self.requests.in_flight = false;
        let mut warnings = Vec::new();
        let mut owned = HashSet::new();
        let answers = reply.as_ref().ok().and_then(|v| v["answers"].as_array());
        let views = runner.registry().transcript_views.clone();
        for view in views {
            if self.failures.disabled.contains(&view) {
                continue;
            }
            let answer = answers.and_then(|answers| answers.iter().find(|v| v["view"] == view));
            let plans = answer.and_then(|v| v["plans"].as_object());
            let mut failed = plans.is_none().then(|| {
                answer
                    .and_then(|v| v["error"].as_str())
                    .or_else(|| reply.as_ref().err().map(String::as_str))
                    .unwrap_or("Expected transcript plans")
                    .to_string()
            });
            let owner: Rc<str> = view.as_str().into();
            for asked in &batch.turns {
                let index = asked.index;
                let id = self.model.id(index);
                let Some(turn) = self.model.turns.get_mut(index) else { continue };
                if turn.rev != asked.revision && turn.stale && !turn.running && asked.running {
                    continue;
                }
                let Some(plans) = plans else {
                    owned.insert(index);
                    continue;
                };
                let Some(value) = plans.get(&id).filter(|v| !v.is_null()) else { continue };
                let rows = &self.model.rows[turn.rows.clone()];
                if rows.last().is_none_or(|row| row.id < asked.seen) {
                    continue;
                }
                match Plan::parse(owner.clone(), value, rows, asked.seen, asked.running) {
                    Ok(plan) if owned.insert(index) => {
                        if turn.set_plan(Some(plan), &mut self.model.plan_bytes) {
                            self.redraw(index);
                        }
                    }
                    Ok(_) => {}
                    Err(reason) => {
                        if turn.rev == asked.revision {
                            failed = Some(reason);
                        }
                        owned.insert(index);
                    }
                }
            }
            if let Some(error) = failed {
                let path = view.rsplit_once('#').map_or(view.as_str(), |p| p.0);
                if self.failures.reported.insert(view.clone()) {
                    runner.emit_error(ExtensionError {
                        extension_path: path.into(),
                        event: "transcript".into(),
                        error,
                        stack: None,
                    });
                }
                let count = self.failures.consecutive.entry(view.clone()).or_default();
                *count += 1;
                if *count >= 3 {
                    warnings.push(format!("Transcript view of {path} turned off after 3 failed plans"));
                    self.failures.disabled.insert(view.clone());
                    let mut first = None;
                    for (index, turn) in self.model.turns.iter_mut().enumerate() {
                        if turn.plan.as_ref().is_some_and(|p| p.owner.as_ref() == view) {
                            turn.set_plan(None, &mut self.model.plan_bytes);
                            first.get_or_insert(index);
                        }
                        if turn.asked {
                            turn.changed();
                        }
                    }
                    self.requests.changed(&self.model, 0);
                    if let Some(index) = first {
                        self.redraw(index);
                    }
                }
            } else {
                self.failures.consecutive.remove(&view);
            }
        }
        for asked in &batch.turns {
            let index = asked.index;
            if !owned.contains(&index)
                && let Some(turn) = self.model.turns.get_mut(index)
                && turn.rev == asked.revision
                && turn.set_plan(None, &mut self.model.plan_bytes)
            {
                self.redraw(index);
            }
        }
        if let Some(index) = self.model.trim_plans(TEXT_LIMIT) {
            self.redraw(index);
        }
        warnings
    }
}
