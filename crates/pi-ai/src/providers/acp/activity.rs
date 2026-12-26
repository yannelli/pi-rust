//! Display state for one ACP session tree. Only the root's checklist is reply content.

mod children;
#[cfg(test)]
mod tests;

use serde_json::Value;

use super::PlanEntry;
use children::{Child, SessionMessage};

const MAX_TRACKED: usize = 64;
const PREVIEW_BYTES: usize = 512;

#[derive(Default)]
pub(super) struct Activity {
    root: String,
    pub plan: Vec<PlanEntry>,
    // Each plan occupies a contiguous run in the host's flat checklist, in announcement order.
    plans: Vec<(Option<String>, usize)>,
    notices: Vec<String>,
    compactions: Vec<Compaction>,
    children: Vec<Child>,
    messages: Vec<SessionMessage>,
}

#[derive(Default)]
struct Compaction {
    session: String,
    id: String,
    status: String,
    summary: String,
    error: String,
}

impl Compaction {
    fn finished(&self) -> bool {
        matches!(self.status.as_str(), "completed" | "cancelled" | "failed")
    }
}

fn id(value: &Value) -> Option<&str> {
    value.as_str().filter(|id| !id.is_empty() && id.len() <= 1024)
}

fn append(text: &mut String, part: &str) {
    if text.len() > PREVIEW_BYTES {
        return;
    }
    for ch in part.chars() {
        if text.len() >= PREVIEW_BYTES {
            text.push('…');
            break;
        }
        text.push(if ch.is_control() { ' ' } else { ch });
    }
}

fn display(s: &str) -> String {
    let mut text = String::new();
    append(&mut text, s);
    text.trim().to_string()
}

fn append_block(text: &mut String, block: &Value) {
    let part = match block["type"].as_str() {
        Some("text") => block["text"].as_str().unwrap_or_default(),
        Some("image") => "[image]",
        Some("audio") => "[audio]",
        Some("resource" | "resource_link") => "[resource]",
        _ => return,
    };
    append(text, part);
}

fn replace_blocks(text: &mut String, patch: Option<&Value>) {
    match patch {
        Some(Value::Null) => text.clear(),
        Some(Value::Array(blocks)) => {
            text.clear();
            for block in blocks.iter().take(MAX_TRACKED) {
                append_block(text, block);
            }
        }
        _ => {}
    }
}

impl Activity {
    /// The caller checks the first outer id against the connection's root before dispatch.
    pub fn apply(&mut self, session_id: &str, update: &Value) -> bool {
        if session_id.is_empty() {
            return false;
        }
        if self.root.is_empty() {
            self.root = session_id.to_string();
        }
        let child = session_id != self.root;
        if child && !self.is_child(session_id) {
            return false;
        }
        let kind = update["sessionUpdate"].as_str().unwrap_or_default();
        match kind {
            "notice" => {
                let (Some(severity), Some(title)) = (update["severity"].as_str(), update["title"].as_str()) else {
                    return false;
                };
                let title = display(title);
                if title.is_empty() {
                    return false;
                }
                let mut text = format!("[{}] {title}", display(severity));
                if let Some(detail) = update["description"].as_str().map(display).filter(|s| !s.is_empty()) {
                    text.push_str(": ");
                    text.push_str(&detail);
                }
                self.notify(session_id, text);
                true
            }
            "compaction_update" | "compaction_summary_chunk" => self.compact(session_id, kind, update),
            "subagent_update" => self.subagent(session_id, update),
            "session_message" | "session_message_chunk" => self.message(session_id, kind, update),
            _ if child => self.progress(session_id, kind, update),
            "plan" | "plan_update" | "plan_removed" => self.update_plan(kind, update),
            _ => false,
        }
    }

    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    fn notify(&mut self, session: &str, text: String) {
        let text = self.labelled(session, text);
        if self.notices.len() == MAX_TRACKED {
            self.notices.remove(0);
        }
        self.notices.push(text);
    }

    pub fn status(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for job in self.compactions.iter().filter(|job| !job.finished()) {
            let text = if job.status == "in_progress" {
                "Compacting context".to_string()
            } else {
                format!("Compaction: {}", job.status)
            };
            lines.push(self.labelled(&job.session, text));
        }
        self.child_status(&mut lines);
        lines
    }

    fn update_plan(&mut self, kind: &str, update: &Value) -> bool {
        let plan = if kind == "plan_update" { &update["plan"] } else { update };
        let key = if kind == "plan" {
            None
        } else {
            let Some(key) = id(&plan["planId"]) else { return false };
            Some(key)
        };
        let index = self.plans.iter().position(|(name, _)| name.as_deref() == key).unwrap_or(self.plans.len());
        let start: usize = self.plans[..index].iter().map(|(_, len)| len).sum();
        if kind == "plan_removed" {
            if index == self.plans.len() {
                return false;
            }
            let (_, count) = self.plans.remove(index);
            self.plan.drain(start..start + count);
            return count > 0;
        }
        if index == MAX_TRACKED {
            return false;
        }
        let entries: Vec<PlanEntry> = match if kind == "plan" { Some("items") } else { plan["type"].as_str() } {
            Some("items") => {
                let Some(items) = plan["entries"].as_array() else { return false };
                items
                    .iter()
                    .take(MAX_TRACKED)
                    .filter_map(|item| {
                        Some(PlanEntry {
                            content: display(item["content"].as_str()?),
                            status: display(item["status"].as_str().unwrap_or("pending")),
                        })
                    })
                    .collect()
            }
            Some("markdown") => {
                let Some(markdown) = plan["content"].as_str() else { return false };
                let content =
                    markdown.chars().take(8192).filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t')).collect();
                vec![PlanEntry { content, status: "pending".into() }]
            }
            _ => return false,
        };
        if index == self.plans.len() {
            self.plans.push((key.map(str::to_string), 0));
        }
        let len = &mut self.plans[index].1;
        let range = start..start + *len;
        if self.plan[range.clone()] == entries {
            return false;
        }
        *len = entries.len();
        self.plan.splice(range, entries);
        true
    }

    fn compact(&mut self, session: &str, kind: &str, update: &Value) -> bool {
        let Some(id) = id(&update["compactionId"]) else { return false };
        let status = if kind == "compaction_update" {
            let Some(status) = update["status"].as_str() else { return false };
            Some(status)
        } else if update["content"].is_object() {
            None
        } else {
            return false;
        };
        let job = match self.compactions.iter_mut().find(|job| job.id == id && job.session == session) {
            Some(job) => job,
            None => {
                // Retain recent terminal ids so late chunks don't resurrect a finished job.
                if self.compactions.len() == MAX_TRACKED {
                    let Some(old) = self.compactions.iter().position(Compaction::finished) else { return false };
                    self.compactions.remove(old);
                }
                self.compactions.push(Compaction { id: id.into(), session: session.into(), ..Default::default() });
                self.compactions.last_mut().unwrap()
            }
        };
        let Some(status) = status else {
            append_block(&mut job.summary, &update["content"]);
            if !job.status.is_empty() {
                return false;
            }
            job.status = "in_progress".into();
            return true;
        };
        replace_blocks(&mut job.summary, update.get("summary"));
        if let Some(error) = update.get("error") {
            job.error = display(error.as_str().unwrap_or_default());
        }
        let status = display(status);
        if job.status == status {
            return false;
        }
        job.status = status;
        if job.finished() {
            let mut text = format!("Compaction {}", job.status);
            let detail = if job.status == "failed" { &job.error } else { &job.summary };
            if !detail.trim().is_empty() {
                text.push_str(": ");
                text.push_str(detail.trim());
            }
            self.notify(session, text);
        }
        true
    }
}
