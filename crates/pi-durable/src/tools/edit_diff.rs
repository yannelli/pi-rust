//! Matching, replacement, and diff helpers for the edit tool (upstream `tools/edit-diff.ts`). Errors are the messages
//! the tool throws.

use unicode_normalization::UnicodeNormalization;

pub use crate::diff::{
    DEFAULT_CONTEXT_LINES, EditDiff, generate_diff_string, generate_edit_diff, generate_unified_patch,
};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Edit {
    pub old_text: String,
    pub new_text: String,
}

pub fn detect_line_ending(content: &str) -> &'static str {
    match (content.find("\r\n"), content.find('\n')) {
        (Some(crlf), Some(lf)) if crlf < lf => "\r\n",
        _ => "\n",
    }
}

pub fn normalize_to_lf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

pub fn restore_line_endings(text: &str, ending: &str) -> String {
    if ending == "\r\n" { text.replace('\n', "\r\n") } else { text.to_string() }
}

/// Strip a UTF-8 BOM if present; returns the BOM (or "") and the text without it.
pub fn strip_bom(content: &str) -> (&'static str, &str) {
    match content.strip_prefix('\u{FEFF}') {
        Some(text) => ("\u{FEFF}", text),
        None => ("", content),
    }
}

/// NFKC, strip trailing whitespace per line, and map smart quotes, dashes, and special spaces to ASCII.
pub fn normalize_for_fuzzy_match(text: &str) -> String {
    let nfkc: String = text.nfkc().collect();
    let trimmed = nfkc.split('\n').map(str::trim_end).collect::<Vec<_>>().join("\n");
    trimmed
        .chars()
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => '\'',
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => '"',
            '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
            '\u{00A0}' | '\u{2002}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' => ' ',
            other => other,
        })
        .collect()
}

#[derive(Clone, Debug)]
struct Replacement {
    edit_index: usize,
    start: usize,
    len: usize,
    new_text: String,
}

/// Index and length of `old` in `content`, falling back to fuzzy-normalized matching.
fn fuzzy_find(content: &str, old: &str) -> Option<(usize, usize, bool)> {
    if let Some(i) = content.find(old) {
        return Some((i, old.len(), false));
    }
    let fuzzy_old = normalize_for_fuzzy_match(old);
    normalize_for_fuzzy_match(content).find(&fuzzy_old).map(|i| (i, fuzzy_old.len(), true))
}

fn count_occurrences(content: &str, old: &str) -> usize {
    let fuzzy_old = normalize_for_fuzzy_match(old);
    if fuzzy_old.is_empty() {
        return 0;
    }
    normalize_for_fuzzy_match(content).matches(&fuzzy_old).count()
}

fn apply_replacements(content: &str, replacements: &[Replacement], offset: usize) -> String {
    let mut result = content.to_string();
    for r in replacements.iter().rev() {
        let start = r.start - offset;
        result.replace_range(start..start + r.len, &r.new_text);
    }
    result
}

fn line_spans(content: &str) -> Vec<(usize, usize)> {
    let mut offset = 0;
    content
        .split_inclusive('\n')
        .map(|line| {
            let span = (offset, offset + line.len());
            offset = span.1;
            span
        })
        .collect()
}

fn replacement_line_range(lines: &[(usize, usize)], r: &Replacement) -> Result<(usize, usize), String> {
    let end = r.start + r.len;
    let start_line = lines
        .iter()
        .position(|(s, e)| r.start >= *s && r.start < *e)
        .ok_or_else(|| "Replacement range is outside the base content.".to_string())?;
    let mut end_line = start_line;
    while end_line < lines.len() && lines[end_line].1 < end {
        end_line += 1;
    }
    if end_line >= lines.len() {
        return Err("Replacement range is outside the base content.".to_string());
    }
    Ok((start_line, end_line + 1))
}

/// Apply replacements matched against `base` (a normalized view of `original`), rewriting only
/// the touched lines from `base` and copying every other line from `original`.
fn apply_preserving_unchanged_lines(
    original: &str,
    base: &str,
    replacements: &[Replacement],
) -> Result<String, String> {
    let original_lines: Vec<&str> = original.split_inclusive('\n').collect();
    let base_lines = line_spans(base);
    if original_lines.len() != base_lines.len() {
        return Err("Cannot preserve unchanged lines because the base content has a different line count.".to_string());
    }
    let mut sorted = replacements.to_vec();
    sorted.sort_by_key(|r| r.start);
    let mut groups: Vec<(usize, usize, Vec<Replacement>)> = Vec::new();
    for r in sorted {
        let (start, end) = replacement_line_range(&base_lines, &r)?;
        if let Some(current) = groups.last_mut().filter(|g| start < g.1) {
            current.1 = current.1.max(end);
            current.2.push(r);
            continue;
        }
        groups.push((start, end, vec![r]));
    }

    let mut result = String::new();
    let mut original_index = 0;
    for (start, end, group) in &groups {
        result.extend(original_lines[original_index..*start].iter().copied());
        let group_start = base_lines[*start].0;
        let group_end = base_lines[end - 1].1;
        result.push_str(&apply_replacements(&base[group_start..group_end], group, group_start));
        original_index = *end;
    }
    result.extend(original_lines[original_index..].iter().copied());
    Ok(result)
}

fn edit_ref(path: &str, i: usize, total: usize, single: &str, multi: &str) -> String {
    if total == 1 { format!("{single} in {path}") } else { format!("edits[{i}]{multi} in {path}") }
}

/// Apply edits to LF-normalized content. Returns `(base_content, new_content)`.
pub fn apply_edits_to_normalized_content(
    content: &str,
    edits: &[Edit],
    path: &str,
) -> Result<(String, String), String> {
    let edits: Vec<Edit> = edits
        .iter()
        .map(|e| Edit { old_text: normalize_to_lf(&e.old_text), new_text: normalize_to_lf(&e.new_text) })
        .collect();
    let total = edits.len();
    for (i, edit) in edits.iter().enumerate() {
        if edit.old_text.is_empty() {
            if total == 1 {
                return Err(format!("oldText must not be empty in {path}."));
            }
            return Err(format!("edits[{i}].oldText must not be empty in {path}."));
        }
    }

    let used_fuzzy = edits.iter().any(|e| matches!(fuzzy_find(content, &e.old_text), Some((_, _, true))));
    let base = if used_fuzzy { normalize_for_fuzzy_match(content) } else { content.to_string() };

    let mut matched = Vec::with_capacity(total);
    for (i, edit) in edits.iter().enumerate() {
        let Some((start, len, _)) = fuzzy_find(&base, &edit.old_text) else {
            if total == 1 {
                return Err(format!(
                    "Could not find the exact text in {path}. The old text must match exactly including all whitespace and newlines."
                ));
            }
            return Err(format!(
                "Could not find edits[{i}] in {path}. The oldText must match exactly including all whitespace and newlines."
            ));
        };
        let occurrences = count_occurrences(&base, &edit.old_text);
        if occurrences > 1 {
            let what = edit_ref(path, i, total, "the text", "");
            let rule = if total == 1 { "The text must be unique" } else { "Each oldText must be unique" };
            return Err(format!(
                "Found {occurrences} occurrences of {what}. {rule}. Please provide more context to make it unique."
            ));
        }
        matched.push(Replacement { edit_index: i, start, len, new_text: edit.new_text.clone() });
    }

    matched.sort_by_key(|r| r.start);
    for pair in matched.windows(2) {
        if pair[0].start + pair[0].len > pair[1].start {
            let (a, b) = (pair[0].edit_index, pair[1].edit_index);
            return Err(format!(
                "edits[{a}] and edits[{b}] overlap in {path}. Merge them into one edit or target disjoint regions."
            ));
        }
    }

    let new_content = if used_fuzzy {
        apply_preserving_unchanged_lines(content, &base, &matched)?
    } else {
        apply_replacements(&base, &matched, 0)
    };
    if new_content == content {
        if total == 1 {
            return Err(format!(
                "No changes made to {path}. The replacement produced identical content. This might indicate an issue with special characters or the text not existing as expected."
            ));
        }
        return Err(format!("No changes made to {path}. The replacements produced identical content."));
    }
    Ok((content.to_string(), new_content))
}

/// Computes the patch and display diff outside the caller's executor.
pub async fn spawn_edit_diff(path: String, old: String, new: String) -> EditDiff {
    spawn_diff_work(move || generate_edit_diff(&path, &old, &new)).await
}

/// Runs a diff computation outside the caller's executor.
pub async fn spawn_diff_work<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        let (send, receive) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || send.send(work()));
        return receive.await.expect("edit diff worker stopped");
    };
    match runtime.spawn_blocking(work).await {
        Ok(diff) => diff,
        Err(error) => std::panic::resume_unwind(error.into_panic()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_diff_runs_without_a_tokio_runtime() {
        let diff = futures::executor::block_on(spawn_edit_diff("f".into(), "a".into(), "b".into()));
        assert_eq!(diff, generate_edit_diff("f", "a", "b"));
    }

    #[test]
    fn spawn_edit_diff_waits_for_a_blocking_worker_and_matches_the_inline_diff() {
        let runtime = tokio::runtime::Builder::new_current_thread().max_blocking_threads(1).build().unwrap();
        runtime.block_on(async {
            let (release, gate) = std::sync::mpsc::channel::<()>();
            let occupied = tokio::task::spawn_blocking(move || gate.recv());
            let (old, new) = ("alpha\nbeta\ngamma\n", "alpha\nBETA\ngamma\n");
            let mut diff = std::pin::pin!(spawn_edit_diff("f.txt".into(), old.into(), new.into()));
            assert!(futures::poll!(diff.as_mut()).is_pending());
            release.send(()).unwrap();
            occupied.await.unwrap().unwrap();
            assert_eq!(diff.await, generate_edit_diff("f.txt", old, new));
        });
    }
}
