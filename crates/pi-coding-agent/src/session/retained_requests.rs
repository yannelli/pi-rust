//! User text carried alongside a summary, rebuilt from the branch rather than an earlier summary.

use std::collections::HashMap;

use pi_ai::Message;
use pi_codemode::js::{utf16_slice, utf16_tail};

use super::entry::{Entry, EntryData};
use super::ids::js_len;

const MAX_TOKENS: u64 = 20_000;
const MIN_EXCERPT: usize = 128;
const HEADER: &str = "\n\nEarlier user messages (history, oldest first). Later corrections take precedence:";
const GAP: &str = "\n\n[See session history for omitted messages.]";
const OMITTED: &str = "\n[Middle omitted. See original session entry.]\n";

fn excerpt(text: String, limit: usize) -> String {
    if js_len(&text) <= limit {
        return text;
    }
    let room = limit - OMITTED.len();
    let start = utf16_slice(&text, 0, room / 2);
    let end = utf16_tail(&text, room.div_ceil(2));
    format!("{start}{OMITTED}{end}")
}

pub(super) fn build(history: &[&Entry], edits: &HashMap<&str, &Entry>, tokens_before: u64) -> Option<String> {
    // Use the same UTF-16 estimate as compaction. Leave room for both the opening and latest request.
    let limit = (tokens_before / 10).min(MAX_TOKENS) as usize * 4;
    let available = limit.checked_sub(HEADER.len() + GAP.len())?;
    if available < 2 * MIN_EXCERPT {
        return None;
    }
    let mut requests = history.iter().enumerate().filter_map(|(index, entry)| {
        let EntryData::Message(Message::User(user)) = entry.metadata_view()? else { return None };
        let text = match edits.get(entry.id()).map(|edit| edit.data()) {
            Some(EntryData::ContextEdit { replacement, .. }) => replacement.as_ref()?.user_content().text(),
            _ => user.content.text(),
        };
        (!text.trim().is_empty()).then(|| format!("\n\n[User #{index}]\n{text}"))
    });
    let first = requests.next()?;
    let reserved = js_len(&first).min(available / 2);
    let mut remaining = available - reserved;
    let mut recent = Vec::new();
    let mut omitted = false;
    for request in requests.rev() {
        let Some(left) = remaining.checked_sub(js_len(&request)) else {
            if remaining >= MIN_EXCERPT {
                recent.push(excerpt(request, remaining));
                remaining = 0;
            }
            omitted = true;
            break;
        };
        recent.push(request);
        remaining = left;
    }

    let mut output = String::from(HEADER);
    output.push_str(&excerpt(first, reserved + remaining));
    if omitted {
        output.push_str(GAP);
    }
    for request in recent.iter().rev() {
        output.push_str(request);
    }
    Some(output)
}
