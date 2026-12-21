//! Persistent reasoning for GPT-6.3 Astra (pi-rust extension) on two wires.
//!
//! - Hosted: the OpenAI API with an API key and Azure take `reasoning.experimental.persistent`
//!   with the hosted `clock` tool and no effort. Replies carry timing items, which the reply keeps
//!   as signed thinking blocks so that later requests replay them in order. A `configuration_update`
//!   item renews the deadline when a turn runs past half of it.
//! - Harness: the Codex backend and Sign in with ChatGPT reject the hosted clock. They take the
//!   effort `disabled` and the deadline in developer messages, as the Codex CLI sends them.
//!
//! Every inserted item depends only on the transcript, so the input prefix of the next request is
//! unchanged and the prompt cache holds.

use serde_json::{Value, json};

use crate::types::{AssistantMessage, ContentBlock, Message, StopReason, ThinkingLevel};
use crate::usage::{iso_from_unix, unix_from_iso};

const DAY_MS: i64 = 86_400_000;
/// Codex renews the deadline every 12 hours (`refresh_interval_seconds` 43200).
const RENEW_MS: i64 = DAY_MS / 2;

/// The Codex wire value of persistent reasoning.
pub(crate) const DISABLED_EFFORT: &str = "disabled";

/// The turn budget of the Codex catalog for `gpt-6.3-astra`, with the shell in place of Codex's clock tool.
const HARNESS_BUDGET: &str = "# Instructions\n\nBe extremely persistent. Use your 24-hour time budget fully to produce the best answer you can. Keep improving and verifying your work before submitting your final answer.\n\nBefore ending your turn, ask yourself what you would do next if the user simply replied \"keep going.\" If that would meaningfully improve, complete, or verify the requested result and is within scope, do it now and reassess.\n\nYou will be given a deadline to complete your task. Make sure to be as thorough as possible within that time budget. To check the current time after long periods of work, run `date -u` (or `Get-Date` in PowerShell).";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PersistentWire {
    Hosted,
    Harness,
}

/// `reasoning` of a hosted persistent request.
pub(crate) fn hosted_reasoning(summary: &str) -> Value {
    json!({"experimental": {"persistent": {"deadline": "24h"}}, "summary": summary})
}

/// Add the hosted `clock` tool that hosted persistent reasoning requires.
pub(crate) fn add_clock_tool(body: &mut serde_json::Map<String, Value>) {
    let tools = body.entry("tools").or_insert_with(|| Value::Array(Vec::new()));
    if let Some(tools) = tools.as_array_mut()
        && !tools.iter().any(|tool| tool["type"] == "clock")
    {
        tools.push(json!({"type": "clock"}));
    }
}

/// Output items of hosted persistent reasoning that later requests replay.
pub(crate) fn is_timing_item(kind: &str) -> bool {
    matches!(kind, "reasoning_deadline" | "current_time_reminder" | "clock_call" | "clock_call_output")
}

/// The line the thinking block of a timing item shows.
pub(crate) fn timing_item_text(item: &Value) -> String {
    let field = |key: &str| item[key].as_str().unwrap_or_default();
    match item["type"].as_str().unwrap_or_default() {
        "reasoning_deadline" => format!("Deadline {} ({})", field("deadline"), field("reason")),
        "current_time_reminder" => format!("Current time {}", field("current_time")),
        "clock_call" => "Checking the clock".into(),
        _ => format!("Clock {}", field("output")),
    }
}

fn iso(ms: i64) -> String {
    iso_from_unix(ms.div_euclid(1000))
}

/// Whether `assistant` was a persistent reply: the agent records its thinking level, and Codex
/// replies record the `disabled` effort.
fn persistent_reply(assistant: &AssistantMessage) -> bool {
    assistant.thinking_level == Some(ThinkingLevel::Persistent)
        || assistant.provider_thinking_level.as_deref() == Some(DISABLED_EFFORT)
}

/// Places the deadline items of one persistent request while [`super::convert_input`] walks the
/// transcript. A turn starts at a user message after a final answer, so steering messages within a
/// turn keep its deadline. Each persistent turn keeps its budget, so later turns do not change the
/// input of earlier ones.
pub(crate) struct DeadlineItems {
    wire: PersistentWire,
    instruction_role: &'static str,
    /// Messages that start a turn, and whether the turn is persistent.
    turns: Vec<(usize, bool)>,
    /// The first turn at or after the message being placed; messages come in order.
    next_turn: usize,
    /// When the deadline of the current window was set, in Unix milliseconds.
    window_start: Option<i64>,
}

impl DeadlineItems {
    /// `raw` is the transcript before conversion, which keeps the aborted and failed replies that
    /// end a turn; `messages` is the converted transcript the items are placed in. `active` when
    /// this request is persistent, which makes its turn persistent.
    pub(crate) fn new(
        wire: PersistentWire,
        raw: &[Message],
        messages: &[Message],
        instruction_role: &'static str,
        active: bool,
    ) -> Self {
        // Turns by the ordinal of their first user message; conversion keeps every user message.
        let mut raw_turns: Vec<(usize, bool)> = Vec::new();
        let (mut open, mut users) = (false, 0);
        for message in raw {
            match message {
                Message::User(_) => {
                    if !open {
                        raw_turns.push((users, false));
                        open = true;
                    }
                    users += 1;
                }
                Message::Assistant(assistant) => {
                    if let Some(turn) = raw_turns.last_mut() {
                        turn.1 |= persistent_reply(assistant);
                    }
                    open = assistant.stop_reason == StopReason::ToolUse;
                }
                _ => {}
            }
        }
        if let Some(turn) = raw_turns.last_mut() {
            turn.1 |= active;
        }
        let user_indexes = messages.iter().enumerate().filter(|(_, message)| matches!(message, Message::User(_)));
        let user_indexes: Vec<usize> = user_indexes.map(|(index, _)| index).collect();
        let turns = raw_turns
            .into_iter()
            .filter_map(|(ordinal, persistent)| Some((*user_indexes.get(ordinal)?, persistent)))
            .collect();
        Self { wire, instruction_role, turns, next_turn: 0, window_start: None }
    }

    /// The item to add after `messages[index]`, given the message after it.
    pub(crate) fn after(&mut self, index: usize, message: &Message, next: Option<&Message>) -> Option<Value> {
        while self.turns.get(self.next_turn).is_some_and(|(start, _)| *start < index) {
            self.next_turn += 1;
        }
        if let Some(&(_, persistent)) = self.turns.get(self.next_turn).filter(|(start, _)| *start == index) {
            self.window_start = None;
            let (PersistentWire::Harness, true, Message::User(user)) = (self.wire, persistent, message) else {
                return None;
            };
            // Without a timestamp the deadline would change between requests, so it is left out.
            let deadline = (user.timestamp > 0).then(|| {
                self.window_start = Some(user.timestamp);
                format!("\n\nThe task deadline is {}.", iso(user.timestamp + DAY_MS))
            });
            let text = format!("{HARNESS_BUDGET}{}", deadline.unwrap_or_default());
            return Some(json!({"role": self.instruction_role, "content": text}));
        }
        match message {
            Message::Assistant(assistant) if self.wire == PersistentWire::Hosted => {
                for block in &assistant.content {
                    if let ContentBlock::Thinking { thinking_signature: Some(signature), .. } = block
                        && let Ok(item) = serde_json::from_str::<Value>(signature)
                        && item["type"] == "reasoning_deadline"
                        && let Some(deadline) = item["deadline"].as_str().and_then(unix_from_iso)
                    {
                        self.window_start = Some(deadline * 1000 - DAY_MS);
                    }
                }
                None
            }
            Message::ToolResult(result) if !matches!(next, Some(Message::ToolResult(_))) => {
                let start = self.window_start?;
                if result.timestamp < start + RENEW_MS {
                    return None;
                }
                self.window_start = Some(result.timestamp);
                Some(match self.wire {
                    PersistentWire::Hosted => json!({
                        "type": "configuration_update",
                        "reasoning": {"experimental": {"persistent": {"deadline": "24h"}}}
                    }),
                    PersistentWire::Harness => json!({
                        "role": self.instruction_role,
                        "content": format!(
                            "The task deadline is now {}. Current time: {}.",
                            iso(result.timestamp + DAY_MS),
                            iso(result.timestamp)
                        ),
                    }),
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "persistent_tests.rs"]
mod tests;
