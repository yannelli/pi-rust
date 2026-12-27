//! Shared truncation utilities for tool outputs.
//!
//! Two independent limits apply (lines and bytes); whichever is hit first wins.

use pi_codemode::js::{utf16_len, utf16_slice};
use serde::Serialize;

pub const DEFAULT_MAX_LINES: usize = 2000;
pub const DEFAULT_MAX_BYTES: usize = 50 * 1024;
/// Max chars per grep match line.
pub const GREP_MAX_LINE_LENGTH: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TruncatedBy {
    Lines,
    Bytes,
}

/// Field names match the TypeScript `TruncationResult`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TruncationResult {
    pub content: String,
    pub truncated: bool,
    pub truncated_by: Option<TruncatedBy>,
    pub total_lines: usize,
    pub total_bytes: usize,
    pub output_lines: usize,
    pub output_bytes: usize,
    pub last_line_partial: bool,
    pub first_line_exceeds_limit: bool,
    pub max_lines: usize,
    pub max_bytes: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct TruncationOptions {
    pub max_lines: usize,
    pub max_bytes: usize,
}

impl Default for TruncationOptions {
    fn default() -> Self {
        Self { max_lines: DEFAULT_MAX_LINES, max_bytes: DEFAULT_MAX_BYTES }
    }
}

impl TruncationOptions {
    /// Byte limit only, for outputs whose row count is already capped.
    pub fn bytes_only() -> Self {
        Self { max_lines: usize::MAX, ..Self::default() }
    }
}

pub(crate) fn split_lines_for_counting(content: &str) -> Vec<&str> {
    if content.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = content.split('\n').collect();
    if content.ends_with('\n') {
        lines.pop();
    }
    lines
}

/// Format bytes as a human-readable size.
pub fn format_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes}B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1}KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1}MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn dimensions(content: &str, total_lines: usize, opts: TruncationOptions) -> TruncationResult {
    TruncationResult {
        content: String::new(),
        truncated: false,
        truncated_by: None,
        total_lines,
        total_bytes: content.len(),
        output_lines: total_lines,
        output_bytes: content.len(),
        last_line_partial: false,
        first_line_exceeds_limit: false,
        max_lines: opts.max_lines,
        max_bytes: opts.max_bytes,
    }
}

/// Keep the first lines/bytes. Never returns partial lines; if the first line alone exceeds
/// the byte limit, returns empty content with `first_line_exceeds_limit` set.
pub fn truncate_head(content: &str, opts: TruncationOptions) -> TruncationResult {
    let total_lines = content.bytes().filter(|&byte| byte == b'\n').count()
        + usize::from(!content.is_empty() && !content.ends_with('\n'));
    let base = dimensions(content, total_lines, opts);
    if total_lines <= opts.max_lines && content.len() <= opts.max_bytes {
        return TruncationResult { content: content.to_owned(), ..base };
    }
    let mut bytes = 0;
    let mut kept = 0;
    let mut by = TruncatedBy::Lines;
    for line in content.split_terminator('\n') {
        let end = bytes + usize::from(kept > 0) + line.len();
        if kept > 0 && kept == opts.max_lines {
            break;
        }
        if end > opts.max_bytes {
            by = TruncatedBy::Bytes;
            break;
        }
        if opts.max_lines == 0 {
            break;
        }
        bytes = end;
        kept += 1;
    }
    TruncationResult {
        truncated: true,
        truncated_by: Some(by),
        first_line_exceeds_limit: kept == 0 && by == TruncatedBy::Bytes,
        output_lines: kept,
        output_bytes: bytes,
        content: content[..bytes].to_owned(),
        ..base
    }
}

/// Keep the last lines/bytes. Returns the end of an over-long last line, also when blank lines
/// follow it (`last_line_partial`).
pub fn truncate_tail(content: &str, opts: TruncationOptions) -> TruncationResult {
    let lines = split_lines_for_counting(content);
    let total_lines = lines.len();
    if total_lines <= opts.max_lines && content.len() <= opts.max_bytes {
        return TruncationResult { content: content.to_owned(), ..dimensions(content, total_lines, opts) };
    }

    let mut kept: Vec<&str> = Vec::new();
    let mut bytes = 0usize;
    let mut truncated_by = TruncatedBy::Lines;
    let mut last_line_partial = false;
    for line in lines.iter().rev() {
        if kept.len() >= opts.max_lines {
            break;
        }
        let line_bytes = line.len() + usize::from(!kept.is_empty());
        if bytes + line_bytes > opts.max_bytes {
            truncated_by = TruncatedBy::Bytes;
            // With only blank lines after it, the end of the line says more than the blank lines.
            let remaining = opts.max_bytes.saturating_sub(bytes + usize::from(!kept.is_empty()));
            let only_blank_lines = remaining > 0 && !line.trim().is_empty() && kept.iter().all(|l| l.trim().is_empty());
            if kept.is_empty() || only_blank_lines {
                let partial = truncate_str_to_bytes_from_end(line, remaining);
                bytes += usize::from(!kept.is_empty()) + partial.len();
                kept.push(partial);
                last_line_partial = true;
            }
            break;
        }
        kept.push(line);
        bytes += line_bytes;
    }
    if kept.len() >= opts.max_lines && bytes <= opts.max_bytes {
        truncated_by = TruncatedBy::Lines;
    }
    kept.reverse();
    let out = kept.join("\n");
    TruncationResult {
        truncated: true,
        truncated_by: Some(truncated_by),
        output_lines: kept.len(),
        output_bytes: out.len(),
        content: out,
        last_line_partial,
        ..dimensions(content, total_lines, opts)
    }
}

/// Last `max_bytes` bytes of `s`, starting at a character boundary.
pub(crate) fn truncate_str_to_bytes_from_end(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut start = s.len() - max_bytes;
    while !s.is_char_boundary(start) {
        start += 1;
    }
    &s[start..]
}

/// Truncate a single line to `max_chars` UTF-16 units, adding a `... [truncated]` suffix.
pub fn truncate_line(line: &str, max_chars: usize) -> (String, bool) {
    if utf16_len(line) <= max_chars {
        return (line.to_string(), false);
    }
    (format!("{}... [truncated]", utf16_slice(line, 0, max_chars)), true)
}
