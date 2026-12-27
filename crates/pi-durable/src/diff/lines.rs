//! Line diffs of the edit tool: upstream `generateDiffString` and jsdiff `createTwoFilesPatch` with
//! `FILE_HEADERS_ONLY`.

use std::fmt::Write as _;
use std::ops::Range;

use super::line_tokens::{Lines, line_changes};
use super::{Change, ChangeKind};

/// The context lines of upstream `generateDiffString` and `generateUnifiedPatch` when the caller gives none.
pub const DEFAULT_CONTEXT_LINES: usize = 4;

/// The display diff, the first changed line of the new text, and the unified patch of one edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditDiff {
    pub diff: String,
    pub first_changed_line: Option<usize>,
    pub patch: String,
}

/// jsdiff line tokens: each line with its `\n` or `\r\n`.
pub fn split_lines(text: &str) -> Vec<&str> {
    let lines = Lines::new(text, &[0]);
    (0..lines.len()).map(|i| lines.get(i)).collect()
}

struct LineDiff<'a> {
    old: Lines<'a>,
    new: Lines<'a>,
    changes: Vec<Change>,
}

impl<'a> LineDiff<'a> {
    fn new(old: &'a str, new: &'a str) -> Self {
        let (old, new, changes) = line_changes(old, new);
        Self { old, new, changes }
    }

    /// The lines `part` of a change, counted from its first line.
    fn lines(&self, change: &Change, part: Range<usize>) -> impl Iterator<Item = &'a str> {
        let tokens = if change.kind == ChangeKind::Removed { &self.old } else { &self.new };
        part.map(move |i| tokens.get(change.start + i))
    }
}

/// One line diff with the default context for both the display diff and the patch.
pub fn generate_edit_diff(path: &str, old: &str, new: &str) -> EditDiff {
    let lines = LineDiff::new(old, new);
    let (diff, first_changed_line) = display_diff(&lines, DEFAULT_CONTEXT_LINES);
    EditDiff { diff, first_changed_line, patch: unified_patch(&lines, path, DEFAULT_CONTEXT_LINES) }
}

/// Display diff with line numbers and `context` lines around each change. Returns the diff and
/// the first changed line number in the new file.
pub fn generate_diff_string(old: &str, new: &str, context: usize) -> (String, Option<usize>) {
    display_diff(&LineDiff::new(old, new), context)
}

/// Standard unified patch with file headers and `context` lines around each change.
pub fn generate_unified_patch(path: &str, old: &str, new: &str, context: usize) -> String {
    unified_patch(&LineDiff::new(old, new), path, context)
}

/// Replacement of `match_length` bytes at `match_index` with `new_text` (upstream `TextReplacement`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextReplacement {
    pub match_index: usize,
    pub match_length: usize,
    pub new_text: String,
}

/// Unchanged lines diffed on each side of a replacement. Well above the 4 context lines shown, so the diff
/// aligns a change within its window as it would over the whole file.
const DIFF_WINDOW_MARGIN_LINES: usize = 32;

/// Upstream `generateEditDiff`: diffs an edit only around its sorted, disjoint `replacements` of `base`, so
/// time and memory follow the size of the change instead of the file. The result matches
/// `generate_diff_string` and `generate_unified_patch` over the whole contents, except that runs of
/// repeated lines may align differently within a window.
pub fn generate_windowed_edit_diff(
    path: &str,
    base: &str,
    new: &str,
    replacements: &[TextReplacement],
    context: usize,
) -> EditDiff {
    let width = count_lines(base).max(count_lines(new)).to_string().len();
    let skip_marker = format!(" {:width$} ...\n", "");
    let mut diff = String::new();
    let mut patch = format!("--- {path}\n+++ {path}\n");
    let mut first_changed_line = None;
    for window in diff_windows(base, replacements) {
        let lines = LineDiff::new(&base[window.old_start..window.old_end], &new[window.new_start..window.new_end]);
        let mut shown = String::new();
        let first = format_display_diff(&mut shown, &lines, window.old_line + 1, window.new_line + 1, width, context);
        first_changed_line = first_changed_line.or(first);
        // Both windows around a run of unchanged lines mark it as skipped; the whole-file diff shows one marker.
        let shown = match shown.strip_prefix(skip_marker.as_str()) {
            Some(rest) if ends_with_line(&diff, &skip_marker) => rest,
            _ => &shown,
        };
        diff.push_str(shown);
        push_hunks(&mut patch, &lines, context, window.old_line, window.new_line);
    }
    diff.pop();
    EditDiff { diff, first_changed_line, patch }
}

/// Whether the last line of `text` is `line`, both with their line feed.
fn ends_with_line(text: &str, line: &str) -> bool {
    text.strip_suffix(line).is_some_and(|before| before.is_empty() || before.ends_with('\n'))
}

/// Number of lines as `text.split('\n').count()` counts them.
fn count_lines(text: &str) -> usize {
    count_line_feeds(text.as_bytes()) + 1
}

fn count_line_feeds(bytes: &[u8]) -> usize {
    bytes.iter().filter(|&&byte| byte == b'\n').count()
}

/// Matching ranges of the old and new contents around one or more replacements: offsets and 0-based first lines.
struct DiffWindow {
    old_start: usize,
    old_end: usize,
    old_line: usize,
    new_start: usize,
    new_end: usize,
    new_line: usize,
}

/// Start of the line that contains `offset`.
fn line_start_before(text: &[u8], offset: usize) -> usize {
    text[..offset].iter().rposition(|&byte| byte == b'\n').map_or(0, |line_feed| line_feed + 1)
}

/// Whole-line windows with margin around the replacements, which are sorted and disjoint; overlapping windows merge.
fn diff_windows(base: &str, replacements: &[TextReplacement]) -> Vec<DiffWindow> {
    let bytes = base.as_bytes();
    let mut windows: Vec<DiffWindow> = Vec::new();
    // Offset and line deltas of the replacements before the current one, and a line-counting cursor.
    let (mut offset_delta, mut line_delta) = (0isize, 0isize);
    let (mut cursor_offset, mut cursor_line) = (0, 0);
    for replacement in replacements {
        let match_end = replacement.match_index + replacement.match_length;
        let mut start = line_start_before(bytes, replacement.match_index);
        for _ in 0..DIFF_WINDOW_MARGIN_LINES {
            if start == 0 {
                break;
            }
            start = line_start_before(bytes, start - 1);
        }
        let mut end = match_end;
        for i in 0..=DIFF_WINDOW_MARGIN_LINES {
            if end >= bytes.len() {
                break;
            }
            let from = if i == 0 { match_end.saturating_sub(1).max(replacement.match_index) } else { end };
            end = bytes[from..]
                .iter()
                .position(|&byte| byte == b'\n')
                .map_or(bytes.len(), |line_feed| from + line_feed + 1);
        }
        let replacement_offset_delta = replacement.new_text.len() as isize - replacement.match_length as isize;
        let replacement_line_delta = count_line_feeds(replacement.new_text.as_bytes()) as isize
            - count_line_feeds(&bytes[replacement.match_index..match_end]) as isize;
        match windows.last_mut() {
            Some(previous) if start <= previous.old_end => {
                previous.old_end = previous.old_end.max(end);
                previous.new_end = previous.old_end.wrapping_add_signed(offset_delta + replacement_offset_delta);
            }
            _ => {
                cursor_line += count_line_feeds(&bytes[cursor_offset..start]);
                cursor_offset = start;
                windows.push(DiffWindow {
                    old_start: start,
                    old_end: end,
                    old_line: cursor_line,
                    new_start: start.wrapping_add_signed(offset_delta),
                    new_end: end.wrapping_add_signed(offset_delta + replacement_offset_delta),
                    new_line: cursor_line.wrapping_add_signed(line_delta),
                });
            }
        }
        offset_delta += replacement_offset_delta;
        line_delta += replacement_line_delta;
    }
    windows
}

/// Adds `{sign}{number:>width$} {line}` and a line break, with the line without its `\n`.
fn push_numbered(out: &mut String, sign: char, number: usize, width: usize, line: &str) {
    let mut digits = [b' '; 20];
    let mut first = digits.len();
    let mut rest = number;
    while first == digits.len() || rest > 0 {
        first -= 1;
        digits[first] = b'0' + (rest % 10) as u8;
        rest /= 10;
    }
    out.push(sign);
    out.extend(digits[first.min(digits.len().saturating_sub(width))..].iter().map(|&digit| char::from(digit)));
    out.push(' ');
    out.push_str(line.strip_suffix('\n').unwrap_or(line));
    out.push('\n');
}

fn display_diff(lines: &LineDiff, context: usize) -> (String, Option<usize>) {
    let width = lines.old.count().max(lines.new.count()).to_string().len();
    let mut out = String::new();
    let first_changed = format_display_diff(&mut out, lines, 1, 1, width, context);
    out.pop();
    (out, first_changed)
}

/// Adds the display diff lines of `lines`, each with its line feed, numbering from the given 1-based old and
/// new lines. Returns the first changed line number in the new file.
fn format_display_diff(
    out: &mut String,
    lines: &LineDiff,
    old_start_line: usize,
    new_start_line: usize,
    width: usize,
    context: usize,
) -> Option<usize> {
    let (mut old_num, mut new_num) = (old_start_line, new_start_line);
    let mut last_was_change = false;
    let mut first_changed = None;
    let skip = |out: &mut String| {
        let _ = writeln!(out, " {:width$} ...", "");
    };

    for (i, change) in lines.changes.iter().enumerate() {
        let n = change.len;
        if change.kind != ChangeKind::Equal {
            first_changed.get_or_insert(new_num);
            for line in lines.lines(change, 0..n) {
                if change.kind == ChangeKind::Added {
                    push_numbered(out, '+', new_num, width, line);
                    new_num += 1;
                } else {
                    push_numbered(out, '-', old_num, width, line);
                    old_num += 1;
                }
            }
            last_was_change = true;
            continue;
        }
        let next_is_change = lines.changes.get(i + 1).is_some_and(|next| next.kind != ChangeKind::Equal);
        let shown: &[(usize, usize)] = match (last_was_change, next_is_change) {
            (true, true) if n <= context.saturating_mul(2) => &[(0, n)],
            (true, true) => &[(0, context), (n - context, n)],
            (true, false) => &[(0, context.min(n))],
            (false, true) => &[(n.saturating_sub(context), n)],
            (false, false) => &[],
        };
        let mut cursor = 0;
        for &(start, end) in shown {
            if start > cursor {
                skip(out);
                old_num += start - cursor;
                new_num += start - cursor;
            }
            for line in lines.lines(change, start..end) {
                push_numbered(out, ' ', old_num, width, line);
                old_num += 1;
                new_num += 1;
            }
            cursor = end;
        }
        if cursor < n {
            if last_was_change || next_is_change {
                skip(out);
            }
            old_num += n - cursor;
            new_num += n - cursor;
        }
        last_was_change = false;
    }
    first_changed
}

/// jsdiff `structuredPatch` and `formatPatch`. The loop runs once past the last change, as jsdiff
/// does with its empty sentinel, to close the last hunk.
fn unified_patch(lines: &LineDiff, path: &str, context: usize) -> String {
    let mut out = format!("--- {path}\n+++ {path}\n");
    push_hunks(&mut out, lines, context, 0, 0);
    out
}

/// Adds the hunks of `lines` with their line numbers moved down by `old_offset` and `new_offset`.
fn push_hunks(out: &mut String, lines: &LineDiff, context: usize, old_offset: usize, new_offset: usize) {
    let changes = &lines.changes;
    let mut hunk: Vec<(char, &str)> = Vec::new();
    let (mut old_range_start, mut new_range_start) = (0, 0);
    let (mut old_line, mut new_line) = (1, 1);
    for i in 0..=changes.len() {
        let change = changes.get(i).copied().unwrap_or(Change { kind: ChangeKind::Equal, start: 0, len: 0 });
        let (kind, n) = (change.kind, change.len);
        if kind != ChangeKind::Equal {
            if old_range_start == 0 {
                old_range_start = old_line;
                new_range_start = new_line;
                if let Some(prev) = i.checked_sub(1).map(|prev| &changes[prev]) {
                    let shown = prev.len.min(context);
                    hunk.extend(lines.lines(prev, prev.len - shown..prev.len).map(|line| (' ', line)));
                    old_range_start -= shown;
                    new_range_start -= shown;
                }
            }
            let sign = if kind == ChangeKind::Added { '+' } else { '-' };
            hunk.extend(lines.lines(&change, 0..n).map(|line| (sign, line)));
            if kind == ChangeKind::Added {
                new_line += n;
            } else {
                old_line += n;
            }
            continue;
        }
        if old_range_start != 0 {
            if n <= context.saturating_mul(2) && i + 1 < changes.len() {
                hunk.extend(lines.lines(&change, 0..n).map(|line| (' ', line)));
            } else {
                let shown = n.min(context);
                hunk.extend(lines.lines(&change, 0..shown).map(|line| (' ', line)));
                let old_lines = old_line - old_range_start + shown;
                let new_lines = new_line - new_range_start + shown;
                // An empty range starts at the line before it.
                let old_start = old_range_start + old_offset - usize::from(old_lines == 0);
                let new_start = new_range_start + new_offset - usize::from(new_lines == 0);
                let _ = writeln!(out, "@@ -{old_start},{old_lines} +{new_start},{new_lines} @@");
                for (sign, line) in hunk.drain(..) {
                    out.push(sign);
                    out.push_str(line);
                    if !line.ends_with('\n') {
                        out.push_str("\n\\ No newline at end of file\n");
                    }
                }
                old_range_start = 0;
                new_range_start = 0;
            }
        }
        old_line += n;
        new_line += n;
    }
}
