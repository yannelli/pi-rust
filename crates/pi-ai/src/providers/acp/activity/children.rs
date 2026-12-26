//! Child updates are widget activity, never a continuation of the root agent's reply.

use serde_json::Value;

use super::{Activity, MAX_TRACKED, append_block, display, id, replace_blocks};

#[derive(Default)]
pub(super) struct Child {
    id: String,
    parent: String,
    fallback: String,
    title: String,
    description: String,
    state: String,
    stop_reason: String,
    progress: String,
}

impl Child {
    fn name(&self) -> &str {
        if !self.title.is_empty() {
            &self.title
        } else if !self.description.is_empty() {
            &self.description
        } else {
            &self.fallback
        }
    }

    fn line(&self) -> Option<String> {
        let state = match self.state.as_str() {
            "idle" => return None,
            "" => "unconfirmed",
            "requires_action" => "requires action",
            other => other,
        };
        let mut line = format!("Subagent {}: {state}", self.name());
        if !self.progress.is_empty() {
            line.push_str(" · ");
            line.push_str(&self.progress);
        }
        Some(line)
    }
}

#[derive(Default, PartialEq, Clone)]
pub(super) struct SessionMessage {
    session: String,
    id: String,
    sender: String,
    recipient: String,
    content: String,
}

impl SessionMessage {
    // Only the enclosing transcript owns this view. A matching id in another session is unrelated.
    fn child(&self, root: &str) -> &str {
        if self.session != root {
            &self.session
        } else if !self.sender.is_empty() && self.sender != root {
            &self.sender
        } else {
            &self.recipient
        }
    }

    fn preview(&self, child: &str) -> String {
        let direction = if self.sender == child {
            "Sent"
        } else if self.recipient == child {
            "Received"
        } else {
            "Message"
        };
        format!("{direction}: {}", self.content.trim())
    }
}

impl Activity {
    pub fn is_child(&self, id: &str) -> bool {
        self.children.iter().any(|child| child.id == id)
    }

    pub(super) fn labelled(&self, session: &str, text: String) -> String {
        match self.children.iter().find(|child| child.id == session) {
            Some(child) => format!("Subagent {}: {text}", child.name()),
            None => text,
        }
    }

    pub(super) fn child_status(&self, lines: &mut Vec<String>) {
        for child in &self.children {
            let Some(mut line) = child.line() else { continue };
            if let Some(message) =
                self.messages.iter().rev().find(|m| m.child(&self.root) == child.id && !m.content.trim().is_empty())
            {
                line.push_str(" · ");
                line.push_str(&message.preview(&child.id));
            }
            lines.push(line);
        }
    }

    pub(super) fn subagent(&mut self, parent: &str, update: &Value) -> bool {
        let Some(id) = id(&update["sessionId"]) else { return false };
        if id == self.root || id == parent {
            return false;
        }
        let index = self.children.iter().position(|child| child.id == id).unwrap_or(self.children.len());
        if index == MAX_TRACKED {
            return false;
        }
        let previous = self.children.get(index).and_then(Child::line);
        if index == self.children.len() {
            self.children.push(Child {
                id: id.into(),
                parent: parent.into(),
                fallback: format!("#{}", index + 1),
                ..Default::default()
            });
        }
        let child = &mut self.children[index];
        if child.parent != parent {
            return false;
        }
        if let Some(title) = update.get("title") {
            child.title = display(title.as_str().unwrap_or_default());
        }
        if let Some(description) = update.get("description") {
            child.description = display(description.as_str().unwrap_or_default());
        }
        if let Some(snapshot) = update.get("state") {
            let state = display(snapshot["state"].as_str().unwrap_or_default());
            let reason = display(snapshot["stopReason"].as_str().unwrap_or_default());
            if child.state != state || child.stop_reason != reason {
                child.state = state;
                child.stop_reason = reason;
                child.progress.clear();
                if child.state == "idle" {
                    self.messages.retain(|m| m.child(&self.root) != id);
                    let reason = &child.stop_reason;
                    let text = if reason.is_empty() { "idle".to_string() } else { format!("idle ({reason})") };
                    self.notify(id, text);
                    return true;
                }
            }
        }
        previous != child.line()
    }

    pub(super) fn progress(&mut self, session: &str, kind: &str, update: &Value) -> bool {
        let Some(child) = self.children.iter_mut().find(|child| child.id == session) else { return false };
        if child.state == "idle" {
            return false;
        }
        let progress = match kind {
            "agent_thought_chunk" => "Thinking".to_string(),
            "agent_message_chunk" => "Replying".to_string(),
            "tool_call" | "tool_call_update" => {
                let title = display(update["title"].as_str().unwrap_or("Tool call"));
                match update["status"].as_str() {
                    Some(status) => format!("{title}: {}", display(status)),
                    None => title,
                }
            }
            "plan" | "plan_update" => "Updated plan".to_string(),
            "plan_removed" => "Removed plan".to_string(),
            _ => return false,
        };
        if child.progress == progress {
            return false;
        }
        child.progress = progress;
        true
    }

    pub(super) fn message(&mut self, session: &str, kind: &str, update: &Value) -> bool {
        let Some(message_id) = id(&update["messageId"]) else { return false };
        let index = self.messages.iter().position(|m| m.session == session && m.id == message_id);
        let mut message = match index {
            Some(index) => self.messages[index].clone(),
            None => SessionMessage { session: session.into(), id: message_id.into(), ..Default::default() },
        };
        if kind == "session_message_chunk" {
            if !update["content"].is_object() {
                return false;
            }
            append_block(&mut message.content, &update["content"]);
        } else {
            for (field, target) in
                [("senderSessionId", &mut message.sender), ("recipientSessionId", &mut message.recipient)]
            {
                if let Some(value) = update.get(field) {
                    if value.is_null() {
                        target.clear();
                    } else if let Some(participant) = id(value).filter(|p| *p == self.root || self.is_child(p)) {
                        participant.clone_into(target);
                    } else {
                        return false;
                    }
                }
            }
            if !message.sender.is_empty()
                && !message.recipient.is_empty()
                && (message.sender == message.recipient || (message.sender != session && message.recipient != session))
            {
                return false;
            }
            replace_blocks(&mut message.content, update.get("content"));
        }
        let visible = |m: &SessionMessage| {
            !m.content.trim().is_empty()
                && self.children.iter().any(|c| c.id == m.child(&self.root) && c.state != "idle")
        };
        let mut changed = visible(&message);
        if let Some(index) = index {
            if self.messages[index] == message {
                return false;
            }
            changed |= visible(&self.messages[index]);
            self.messages[index] = message;
        } else {
            if self.messages.len() == MAX_TRACKED {
                changed |= visible(&self.messages.remove(0));
            }
            self.messages.push(message);
        }
        changed
    }
}
