//! Rebuild model context from the entry tree: follow the active branch, apply the latest
//! compaction, then apply `context_edit` entries. Port of upstream `buildSessionProjection`.

use std::collections::HashMap;

use pi_ai::{ContentBlock, Message, ThinkingLevel, UserContent};
use serde_json::Value;

use super::entry::{ContextReplacement, Entry, EntryData};
use super::retained_requests;
use crate::messages::{
    RETAINED_USER_MESSAGES, create_branch_summary_message, create_compaction_summary_message, create_custom_message,
};

/// Which entry a path ends at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaf<'a> {
    /// The last entry in file order.
    Last,
    /// Before the first entry: an empty path.
    Root,
    /// This entry, or the last entry when the id is unknown.
    Entry(&'a str),
}

impl<'a> From<Option<&'a str>> for Leaf<'a> {
    fn from(leaf: Option<&'a str>) -> Self {
        leaf.map_or(Leaf::Root, Leaf::Entry)
    }
}

/// Messages, model, and thinking level rebuilt from the current branch.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionContext {
    pub messages: Vec<Message>,
    /// `(provider, model id)` from the latest model change or assistant message.
    pub model: Option<(String, String)>,
    /// The latest thinking level change, if any (upstream reports `off` when absent).
    pub thinking_level: Option<ThinkingLevel>,
}

/// One selected entry and the messages it contributes after context edits.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedEntry<'a> {
    pub source: &'a Entry,
    /// Empty for state-only entries and omitted targets.
    pub messages: Vec<Message>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionProjection<'a> {
    pub entries: Vec<ProjectedEntry<'a>>,
    pub messages: Vec<Message>,
    pub model: Option<(String, String)>,
    pub thinking_level: Option<ThinkingLevel>,
}

impl SessionProjection<'_> {
    pub fn into_context(self) -> SessionContext {
        SessionContext { messages: self.messages, model: self.model, thinking_level: self.thinking_level }
    }
}

/// Entries from the root to `leaf`, following `parentId` links.
pub fn build_session_path<'a>(entries: &'a [Entry], leaf: Leaf<'_>) -> Vec<&'a Entry> {
    let index: HashMap<&str, &Entry> = entries.iter().map(|entry| (entry.id(), entry)).collect();
    let start = match leaf {
        Leaf::Root => return Vec::new(),
        Leaf::Last => entries.last(),
        Leaf::Entry(id) => index.get(id).copied().or(entries.last()),
    };
    let mut path = Vec::new();
    let mut current = start;
    while let Some(entry) = current {
        path.push(entry);
        if path.len() > entries.len() {
            break;
        }
        current = entry.parent_id().and_then(|parent| index.get(parent).copied());
    }
    path.reverse();
    path
}

/// The path from the root to the last of `entries`, following `parentId` within them.
pub fn path_to_last<'a>(entries: &[&'a Entry]) -> Vec<&'a Entry> {
    let index: HashMap<&str, &Entry> = entries.iter().map(|entry| (entry.id(), *entry)).collect();
    let mut path = Vec::new();
    let mut current = entries.last().copied();
    while let Some(entry) = current {
        path.push(entry);
        if path.len() > entries.len() {
            break;
        }
        current = entry.parent_id().and_then(|parent| index.get(parent).copied());
    }
    path.reverse();
    path
}

/// The latest compaction entry in `entries`.
pub fn latest_compaction<'a>(entries: &[&'a Entry]) -> Option<&'a Entry> {
    entries.iter().rev().find(|entry| entry.compaction().is_some()).copied()
}

/// The active entries: the latest compaction first, then its kept non-system entries, then later entries.
pub fn build_context_entries<'a>(entries: &'a [Entry], leaf: Leaf<'_>) -> Vec<&'a Entry> {
    context_entries_of_path(build_session_path(entries, leaf))
}

pub(crate) fn context_entries_of_path(path: Vec<&Entry>) -> Vec<&Entry> {
    split_context(path).1
}

/// The prefix replaced by the latest summary and the entries still in context.
fn split_context(mut path: Vec<&Entry>) -> (Vec<&Entry>, Vec<&Entry>) {
    let Some(index) = path.iter().rposition(|entry| entry.compaction().is_some()) else {
        return (Vec::new(), path);
    };
    let compaction = path[index];
    let first_kept = &compaction.compaction().unwrap().first_kept_entry_id;
    let cut = path[..index].iter().position(|entry| entry.id() == first_kept).unwrap_or(index);
    let mut selected = vec![compaction];
    selected.extend(path[cut..index].iter().copied().filter(|entry| !entry.is_message_role("system")));
    selected.extend_from_slice(&path[index + 1..]);
    path.truncate(cut);
    (path, selected)
}

/// Messages one entry contributes to context, before context edits.
pub fn session_entry_to_context_messages(entry: &Entry) -> Vec<Message> {
    match entry.data() {
        EntryData::Message(message) => vec![message.clone()],
        EntryData::CustomMessage(custom) => vec![create_custom_message(
            &custom.custom_type,
            custom.content.clone(),
            custom.display,
            custom.details.clone(),
            entry.timestamp(),
        )],
        EntryData::BranchSummary(summary) if !summary.summary.is_empty() => {
            vec![create_branch_summary_message(&summary.summary, &summary.from_id, entry.timestamp())]
        }
        EntryData::Compaction(compaction) => {
            let summary =
                create_compaction_summary_message(&compaction.summary, compaction.tokens_before, entry.timestamp());
            compaction.system_message.clone().map(Message::System).into_iter().chain([summary]).collect()
        }
        _ => Vec::new(),
    }
}

fn block_content(content: &Value) -> Vec<ContentBlock> {
    match content {
        Value::String(text) => vec![ContentBlock::text(text.clone())],
        other => serde_json::from_value(other.clone()).unwrap_or_default(),
    }
}

impl ContextReplacement {
    pub(super) fn user_content(&self) -> UserContent {
        serde_json::from_value(self.content.clone()).unwrap_or(UserContent::Blocks(Vec::new()))
    }
}

fn replace_content(message: Message, replacement: &ContextReplacement) -> Message {
    match message {
        Message::User(mut user) => {
            user.content = replacement.user_content();
            Message::User(user)
        }
        Message::Assistant(mut assistant) => {
            assistant.content = block_content(&replacement.content);
            Message::Assistant(assistant)
        }
        Message::Custom(mut custom) if custom.role == "custom" => {
            custom.fields.insert("content".into(), replacement.content.clone());
            Message::Custom(custom)
        }
        other => other,
    }
}

/// The model messages of `entry` with its latest `context_edit` applied.
pub(crate) fn project_entry(entry: &Entry, edit: Option<&Entry>) -> Vec<Message> {
    let Some(EntryData::ContextEdit { replacement, .. }) = edit.map(Entry::data) else {
        return session_entry_to_context_messages(entry);
    };
    let Some(replacement) = replacement else { return Vec::new() };
    if let Some(Message::ToolResult(result)) = entry.message() {
        // A replacement can stand in for a large file. Never copy the discarded content.
        return vec![Message::ToolResult(pi_ai::ToolResultMessage {
            content: block_content(&replacement.content),
            tool_call_id: result.tool_call_id.clone(),
            tool_name: result.tool_name.clone(),
            details: result.details.clone(),
            usage: result.usage,
            nested_calls: result.nested_calls.clone(),
            ..*result
        })];
    }
    session_entry_to_context_messages(entry).into_iter().map(|message| replace_content(message, replacement)).collect()
}

/// Model and thinking level from the whole path, as upstream `getSessionContextSettings`.
pub fn context_settings(path: &[&Entry]) -> (Option<(String, String)>, Option<ThinkingLevel>) {
    let model = path.iter().rev().find_map(|entry| match entry.metadata_view()? {
        EntryData::ModelChange { provider, model_id } => Some((provider.clone(), model_id.clone())),
        EntryData::Message(Message::Assistant(assistant)) => {
            Some((assistant.provider.clone(), assistant.model.clone()))
        }
        _ => None,
    });
    let thinking_level = path.iter().rev().find_map(|entry| match entry.metadata_view()? {
        EntryData::ThinkingLevelChange { thinking_level } => thinking_level.parse().ok(),
        _ => None,
    });
    (model, thinking_level)
}

/// Provenance-preserving, compaction-aware model context for `leaf`.
pub fn build_session_projection<'a>(entries: &'a [Entry], leaf: Leaf<'_>) -> SessionProjection<'a> {
    project_path(build_session_path(entries, leaf))
}

pub(crate) fn project_path(path: Vec<&Entry>) -> SessionProjection<'_> {
    let (model, thinking_level) = context_settings(&path);
    let entries: Vec<ProjectedEntry> = project_path_shared(path)
        .into_iter()
        .map(|(source, messages)| ProjectedEntry {
            source,
            messages: messages.unwrap_or_else(|| session_entry_to_context_messages(source)),
        })
        .collect();
    let messages = entries.iter().flat_map(|entry| entry.messages.iter().cloned()).collect();
    SessionProjection { entries, messages, model, thinking_level }
}

/// `None` stands for the entry's own unedited message.
pub(crate) type SharedEntry<'a> = (&'a Entry, Option<Vec<Message>>);

pub(crate) fn shared_messages<'a>((source, projected): &'a SharedEntry<'_>) -> &'a [Message] {
    projected.as_deref().unwrap_or_else(|| source.message().map_or(&[], std::slice::from_ref))
}

/// Replay only system messages, without materializing the rest of the transcript.
pub(crate) fn shared_system_message(projection: &[SharedEntry<'_>]) -> Option<pi_ai::SystemMessage> {
    let systems: Vec<_> =
        projection.iter().flat_map(shared_messages).filter(|m| matches!(m, Message::System(_))).cloned().collect();
    pi_ai::transcript::current_system_message(&systems)
}

/// Project `path` without copying unedited messages.
pub(crate) fn project_path_shared(path: Vec<&Entry>) -> Vec<SharedEntry<'_>> {
    let mut edits: HashMap<&str, &Entry> = HashMap::new();
    for entry in &path {
        if let Some(EntryData::ContextEdit { target_id, .. }) = entry.metadata_view() {
            edits.insert(target_id.as_str(), entry);
        }
    }
    let (history, selected) = split_context(path);
    selected
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let edit = edits.get(entry.id()).copied();
            // Only the newest compaction, projected first, contributes a checkpoint and summary.
            let messages = if entry.compaction().is_some() && index > 0 {
                Some(Vec::new())
            } else if edit.is_none() && matches!(entry.data(), EntryData::Message(_)) {
                None
            } else {
                let mut messages = project_entry(entry, edit);
                if let Some(compaction) = entry.compaction()
                    && let Some(Message::Custom(summary)) = messages.last_mut()
                    && let Some(requests) = retained_requests::build(&history, &edits, compaction.tokens_before)
                {
                    summary.fields.insert(RETAINED_USER_MESSAGES.into(), Value::String(requests));
                }
                Some(messages)
            };
            (*entry, messages)
        })
        .collect()
}

/// The finalized model context for `leaf`.
pub fn build_session_context(entries: &[Entry], leaf: Leaf<'_>) -> SessionContext {
    context_of_path(build_session_path(entries, leaf))
}

/// The finalized model context of `path`. Unlike [`project_path`], it copies each message once.
pub(crate) fn context_of_path(path: Vec<&Entry>) -> SessionContext {
    let (model, thinking_level) = context_settings(&path);
    let projection = project_path_shared(path);
    let mut messages = Vec::with_capacity(projection.iter().map(|entry| shared_messages(entry).len()).sum());
    for (source, projected) in projection {
        match projected {
            Some(owned) => messages.extend(owned),
            None => messages.extend(source.message().cloned()),
        }
    }
    SessionContext { messages, model, thinking_level }
}
