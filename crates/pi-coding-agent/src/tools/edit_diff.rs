//! Matching, replacement, and diff helpers for the edit tool.

use anyhow::{anyhow, bail};
use unicode_normalization::UnicodeNormalization;

use pi_durable::diff::generate_windowed_edit_diff;
pub use pi_durable::diff::{
    DEFAULT_CONTEXT_LINES, EditDiff, TextReplacement, generate_diff_string, generate_unified_patch,
};
use pi_durable::tools::edit_diff::spawn_diff_work;

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Edit {
    pub old_text: String,
    pub new_text: String,
}

pub fn normalize_to_lf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Apply replacements matched in `normalize_to_lf(original)` to `original` itself. Text outside the replaced
/// ranges keeps its bytes, including its line endings. Line breaks in the new text get the line ending of the
/// line where the replaced range starts. The result, normalized to LF, equals the replacements applied to the
/// normalized content.
pub fn apply_replacements_to_original(original: &str, replacements: &[TextReplacement]) -> String {
    // Only CRLF changes length when normalizing: the LF of the n-th CRLF (at original offset p) is at
    // p - n in the normalized text. Adding the number of CRLFs before a normalized offset gives the
    // original offset, and a range that covers that LF covers the whole CRLF.
    let mut crlfs = original.match_indices("\r\n").map(|(index, _)| index).peekable();
    let mut crlf_before = 0;
    let mut to_original = |offset: usize| {
        while crlfs.next_if(|&crlf| crlf - crlf_before < offset).is_some() {
            crlf_before += 1;
        }
        offset + crlf_before
    };

    let mut result = String::with_capacity(original.len());
    let mut push = |part: &str| {
        // A CR before a seam and an LF after it would merge into one CRLF line break, for example a kept
        // lone CR followed by inserted text that starts with LF, or both sides of a deleted range. Adding
        // an LF turns the CR into a CRLF of its own, so the written file has the line breaks the diff shows.
        if result.ends_with('\r') && part.starts_with('\n') {
            result.push('\n');
        }
        result.push_str(part);
    };
    let mut position = 0;
    for replacement in replacements {
        let start = to_original(replacement.match_index);
        push(&original[position..start]);
        match line_ending_at(original, start) {
            "\n" => push(&replacement.new_text),
            ending => push(&replacement.new_text.replace('\n', ending)),
        }
        position = to_original(replacement.match_index + replacement.match_length);
    }
    push(&original[position..]);
    result
}

/// Line ending of the line containing `offset`: its own LF or CRLF, or that of the line before for an
/// unterminated last line. A lone CR only counts in files without any LF (classic Mac line endings);
/// elsewhere it is more likely a control character inside a line.
fn line_ending_at(content: &str, offset: usize) -> &'static str {
    let bytes = content.as_bytes();
    let line_feed = match bytes[offset..].iter().position(|&byte| byte == b'\n') {
        Some(index) => offset + index,
        None => match bytes.iter().rposition(|&byte| byte == b'\n') {
            Some(index) => index,
            None if bytes.contains(&b'\r') => return "\r",
            None => return "\n",
        },
    };
    if line_feed > 0 && bytes[line_feed - 1] == b'\r' { "\r\n" } else { "\n" }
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

fn replacement_line_range(lines: &[(usize, usize)], r: &Replacement) -> anyhow::Result<(usize, usize)> {
    let end = r.start + r.len;
    let start_line = lines
        .iter()
        .position(|(s, e)| r.start >= *s && r.start < *e)
        .ok_or_else(|| anyhow!("Replacement range is outside the base content."))?;
    let mut end_line = start_line;
    while end_line < lines.len() && lines[end_line].1 < end {
        end_line += 1;
    }
    if end_line >= lines.len() {
        bail!("Replacement range is outside the base content.");
    }
    Ok((start_line, end_line + 1))
}

/// Turn replacements matched against `base` (a normalized view of `original`) into replacements of
/// `original` that keep unchanged line blocks from the original. Each replacement is widened to the lines
/// it touches, and those lines are rewritten from `base`; all other lines keep their original text.
fn widen_replacements_to_lines(
    original: &str,
    base: &str,
    replacements: &[Replacement],
) -> anyhow::Result<Vec<TextReplacement>> {
    let original_lines = line_spans(original);
    let base_lines = line_spans(base);
    if original_lines.len() != base_lines.len() {
        bail!("Cannot preserve unchanged lines because the base content has a different line count.");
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

    Ok(groups
        .iter()
        .map(|(start, end, group)| {
            let group_start = base_lines[*start].0;
            let group_end = base_lines[end - 1].1;
            let original_start = original_lines[*start].0;
            TextReplacement {
                match_index: original_start,
                match_length: original_lines[end - 1].1 - original_start,
                new_text: apply_replacements(&base[group_start..group_end], group, group_start),
            }
        })
        .collect())
}

fn edit_ref(path: &str, i: usize, total: usize, single: &str, multi: &str) -> String {
    if total == 1 { format!("{single} in {path}") } else { format!("edits[{i}]{multi} in {path}") }
}

pub struct AppliedEditsResult {
    pub base_content: String,
    pub new_content: String,
    /// Sorted replacements of `base_content` that turn it into `new_content`.
    pub replacements: Vec<TextReplacement>,
}

/// Apply edits to LF-normalized content.
pub fn apply_edits_to_normalized_content(
    content: &str,
    edits: &[Edit],
    path: &str,
) -> anyhow::Result<AppliedEditsResult> {
    let edits: Vec<Edit> = edits
        .iter()
        .map(|e| Edit { old_text: normalize_to_lf(&e.old_text), new_text: normalize_to_lf(&e.new_text) })
        .collect();
    let total = edits.len();
    for (i, edit) in edits.iter().enumerate() {
        if edit.old_text.is_empty() {
            if total == 1 {
                bail!("oldText must not be empty in {path}.");
            }
            bail!("edits[{i}].oldText must not be empty in {path}.");
        }
    }

    let used_fuzzy = edits.iter().any(|e| matches!(fuzzy_find(content, &e.old_text), Some((_, _, true))));
    let base = if used_fuzzy { normalize_for_fuzzy_match(content) } else { content.to_string() };

    let mut matched = Vec::with_capacity(total);
    for (i, edit) in edits.iter().enumerate() {
        let Some((start, len, _)) = fuzzy_find(&base, &edit.old_text) else {
            if total == 1 {
                bail!(
                    "Could not find the exact text in {path}. The old text must match exactly including all whitespace and newlines."
                );
            }
            bail!(
                "Could not find edits[{i}] in {path}. The oldText must match exactly including all whitespace and newlines."
            );
        };
        let occurrences = count_occurrences(&base, &edit.old_text);
        if occurrences > 1 {
            let what = edit_ref(path, i, total, "the text", "");
            let rule = if total == 1 { "The text must be unique" } else { "Each oldText must be unique" };
            bail!("Found {occurrences} occurrences of {what}. {rule}. Please provide more context to make it unique.");
        }
        matched.push(Replacement { edit_index: i, start, len, new_text: edit.new_text.clone() });
    }

    matched.sort_by_key(|r| r.start);
    for pair in matched.windows(2) {
        if pair[0].start + pair[0].len > pair[1].start {
            let (a, b) = (pair[0].edit_index, pair[1].edit_index);
            bail!("edits[{a}] and edits[{b}] overlap in {path}. Merge them into one edit or target disjoint regions.");
        }
    }

    let replacements = if used_fuzzy {
        widen_replacements_to_lines(content, &base, &matched)?
    } else {
        matched
            .into_iter()
            .map(|r| TextReplacement { match_index: r.start, match_length: r.len, new_text: r.new_text })
            .collect()
    };
    let new_content = apply_text_replacements(content, &replacements);
    if new_content == content {
        if total == 1 {
            bail!(
                "No changes made to {path}. The replacement produced identical content. This might indicate an issue with special characters or the text not existing as expected."
            );
        }
        bail!("No changes made to {path}. The replacements produced identical content.");
    }
    Ok(AppliedEditsResult { base_content: content.to_string(), new_content, replacements })
}

fn apply_text_replacements(content: &str, replacements: &[TextReplacement]) -> String {
    let mut result = String::with_capacity(content.len());
    let mut position = 0;
    for replacement in replacements {
        result.push_str(&content[position..replacement.match_index]);
        result.push_str(&replacement.new_text);
        position = replacement.match_index + replacement.match_length;
    }
    result.push_str(&content[position..]);
    result
}

/// Upstream `generateEditDiff`: the display diff and patch of an edit, diffed only around its replacements.
pub fn generate_edit_diff(path: &str, base: &str, new: &str, replacements: &[TextReplacement]) -> EditDiff {
    generate_windowed_edit_diff(path, base, new, replacements, DEFAULT_CONTEXT_LINES)
}

/// Computes `generate_edit_diff` outside the caller's executor.
pub async fn spawn_edit_diff(path: String, base: String, new: String, replacements: Vec<TextReplacement>) -> EditDiff {
    spawn_diff_work(move || generate_edit_diff(&path, &base, &new, &replacements)).await
}
