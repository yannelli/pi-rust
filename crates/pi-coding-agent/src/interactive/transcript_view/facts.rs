//! Send row facts to views without serializing messages or tool results.
use pi_ai::{ContentBlock, StopReason};
use pi_tui::Component;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::interactive::components::{
    AssistantMessageComponent, BashExecutionComponent, Collapsible, CollapsibleMessage, CustomEntryComponent,
    CustomMessageComponent, ThemedText, ToolExecutionComponent, UserMessageComponent,
};

#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub(super) enum Facts {
    User {
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        entry_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        skill: Option<String>,
    },
    Assistant {
        timestamp: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        entry_id: Option<String>,
        text: bool,
        thinking: usize,
        tool_calls: usize,
        stop_reason: StopReason,
        streaming: bool,
    },
    Tool(Box<Tool>),
    Bash {
        status: &'static str,
        excluded: bool,
    },
    Custom {
        custom_type: String,
        timestamp: i64,
    },
    Entry {
        custom_type: String,
    },
    Summary {
        summary: &'static str,
    },
    Notice {
        #[serde(skip_serializing_if = "Option::is_none")]
        level: Option<&'static str>,
    },
    Other,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Tool {
    pub tool_name: String,
    pub tool_call_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    timestamp: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    entry_id: Option<String>,
    status: &'static str,
    pub expanded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_lines: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    images: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    args_preview: Option<Map<String, Value>>,
}

fn args_preview(args: &Value) -> Map<String, Value> {
    let mut result = Map::new();
    let Some(args) = args.as_object() else { return result };
    for (key, value) in args {
        if key.len() > 512 || value.is_array() || value.is_object() {
            continue;
        }
        let value = match value.as_str() {
            Some(s) if s.len() > 120 => {
                let mut end = 120;
                while !s.is_char_boundary(end) {
                    end -= 1;
                }
                Value::String(format!("{}…", &s[..end]))
            }
            _ => value.clone(),
        };
        result.insert(key.clone(), value);
        if serde_json::to_vec(&result).is_ok_and(|bytes| bytes.len() > 512) {
            result.remove(key);
            break;
        }
        if result.len() == 4 {
            break;
        }
    }
    result
}

impl Tool {
    fn update(&mut self, row: &ToolExecutionComponent) -> bool {
        let mut changed = self.expanded != row.is_expanded();
        self.expanded = row.is_expanded();
        let result = row.result.as_ref().filter(|_| !row.is_partial);
        let status = match result {
            Some(r) if r.is_error => "error",
            Some(_) => "done",
            None if row.execution_started || row.result.is_some() => "running",
            None => "pending",
        };
        if self.args_preview.is_none()
            && (row.args_complete || row.execution_started || result.is_some() || row.entry_id.is_some())
        {
            self.args_preview = Some(args_preview(&row.args));
            changed = true;
        }
        if self.output_lines.is_none()
            && let Some(result) = result
        {
            self.duration_ms = result.duration_ms;
            self.output_lines = Some(
                result.content.iter().filter_map(ContentBlock::as_text).map(|text| text.matches('\n').count()).sum(),
            );
            self.images = Some(result.content.iter().filter(|c| matches!(c, ContentBlock::Image { .. })).count());
        }
        changed |= status != self.status;
        self.status = status;
        changed
    }
}

impl Facts {
    pub fn read(row: &dyn Component) -> Self {
        let any = row.as_any();
        if let Some(user) = any.downcast_ref::<UserMessageComponent>() {
            return Self::User {
                timestamp: user.timestamp,
                entry_id: user.meta.as_ref().map(|m| m.id.clone()),
                skill: None,
            };
        }
        if let Some(assistant) = any.downcast_ref::<AssistantMessageComponent>() {
            let message = assistant.message();
            return Self::Assistant {
                timestamp: message.map_or(0, |m| m.timestamp),
                entry_id: assistant.meta.as_ref().map(|m| m.id.clone()),
                text: says_something(assistant),
                thinking: assistant.thinking_runs,
                tool_calls: message
                    .map_or(0, |m| m.content.iter().filter(|b| matches!(b, ContentBlock::ToolCall(_))).count()),
                stop_reason: message.map_or(StopReason::Pending, |m| m.stop_reason),
                streaming: assistant.is_streaming,
            };
        }
        if let Some(row) = any.downcast_ref::<ToolExecutionComponent>() {
            let mut tool = Box::new(Tool {
                tool_name: row.tool_name.clone(),
                tool_call_id: row.tool_call_id().to_owned(),
                timestamp: row.timestamp,
                entry_id: row.entry_id.clone(),
                status: "pending",
                expanded: false,
                duration_ms: None,
                output_lines: None,
                images: None,
                args_preview: None,
            });
            tool.update(row);
            return Self::Tool(tool);
        }
        if let Some(bash) = any.downcast_ref::<BashExecutionComponent>() {
            let (status, excluded) = bash.transcript_status();
            return Self::Bash { status, excluded };
        }
        if let Some(row) = any.downcast_ref::<CollapsibleMessage>() {
            return match row.kind() {
                Collapsible::Skill(skill) => {
                    Self::User { timestamp: None, entry_id: None, skill: Some(skill.name.clone()) }
                }
                Collapsible::Compaction { .. } => Self::Summary { summary: "compaction" },
                Collapsible::BranchSummary { .. } => Self::Summary { summary: "branch" },
            };
        }
        if let Some(row) = any.downcast_ref::<CustomMessageComponent>() {
            return Self::Custom { custom_type: row.message.custom_type.clone(), timestamp: row.message.timestamp };
        }
        if let Some(row) = any.downcast_ref::<CustomEntryComponent>() {
            return Self::Entry { custom_type: row.custom_type.clone() };
        }
        if let Some(row) = any.downcast_ref::<ThemedText>() {
            return Self::Notice { level: row.level };
        }
        Self::Other
    }

    pub fn update(&mut self, row: &dyn Component) -> bool {
        match self {
            Self::Tool(tool) => {
                row.as_any().downcast_ref::<ToolExecutionComponent>().is_some_and(|row| tool.update(row))
            }
            Self::Assistant { streaming: true, .. } | Self::Bash { status: "running", .. } => {
                let new = Self::read(row);
                if *self == new {
                    return false;
                }
                *self = new;
                true
            }
            _ => false,
        }
    }

    pub fn outcome(&self) -> Option<&'static str> {
        let Self::Assistant { stop_reason, .. } = self else { return None };
        Some(match stop_reason {
            StopReason::Aborted => "aborted",
            StopReason::Error => "error",
            StopReason::Length => "length",
            _ => "completed",
        })
    }
}

pub(super) fn says_something(assistant: &AssistantMessageComponent) -> bool {
    assistant
        .message()
        .is_some_and(|m| m.content.iter().filter_map(ContentBlock::as_text).any(|text| !text.trim().is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn previews_are_bounded_by_encoded_bytes() {
        let fields = args_preview(&json!({"a":"界".repeat(41),"b":[1],"c":true,"d":null,"e":2,"f":3,"g":{}}));
        assert_eq!(fields.len(), 4);
        assert_eq!(fields["a"], format!("{}…", "界".repeat(40)));
        assert!(!fields.contains_key("b"));
        let large = args_preview(&json!({"a":"\t".repeat(120),"b":"\t".repeat(120),"c":"\t".repeat(120)}));
        assert!(serde_json::to_vec(&large).unwrap().len() <= 512);
    }
}
