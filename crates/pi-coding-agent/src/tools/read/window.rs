//! Count the full file and selected range, retaining only what head truncation can return.

use std::io::{self, Read};
use std::ops::Range;

use super::{DEFAULT_MAX_BYTES, ReadArgs, as_count};
use crate::tools::truncate::{TruncationOptions, TruncationResult, truncate_head};

#[derive(Default)]
pub(super) struct TextWindow {
    pub start: usize,
    pub limit: Option<usize>,
    pub total: usize,
    pub first_line_bytes: usize,
    prefix: String,
    bytes: usize,
    ends_in_newline: bool,
}

impl TextWindow {
    pub fn new(args: &ReadArgs) -> Self {
        Self {
            start: (as_count(args.offset).unwrap_or(1).max(1) - 1) as usize,
            limit: as_count(args.limit).map(|n| n.max(0) as usize),
            // Unlike truncation, read offsets count the empty line after a trailing newline.
            total: 1,
            ..Self::default()
        }
    }

    fn range(&self) -> Range<usize> {
        self.start..self.start.saturating_add(self.limit.unwrap_or(usize::MAX))
    }

    pub fn scan(mut self, mut reader: impl Read) -> io::Result<Self> {
        let mut buf = [0; 64 * 1024];
        let mut carried = 0;
        loop {
            let len = match reader.read(&mut buf[carried..]) {
                Ok(0) => {
                    self.push(&String::from_utf8_lossy(&buf[..carried]));
                    return Ok(self);
                }
                Ok(n) => carried + n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            let end = complete_prefix(&buf[..len]);
            match std::str::from_utf8(&buf[..end]) {
                Ok(valid) => self.push(valid),
                Err(_) => self.push(&String::from_utf8_lossy(&buf[..end])),
            }
            buf.copy_within(end..len, 0);
            carried = len - end;
        }
    }

    pub fn push(&mut self, chunk: &str) {
        let range = self.range();
        let before = self.total - 1;
        self.total += chunk.bytes().filter(|&b| b == b'\n').count();
        let after = self.total - 1;
        if after < range.start || before >= range.end || range.is_empty() {
            return;
        }
        // The separator just before the next unselected line isn't part of the selection.
        let separator = |line: usize| chunk.match_indices('\n').nth(line - before - 1).unwrap().0;
        let start = if before < range.start { separator(range.start) + 1 } else { 0 };
        let end = if after >= range.end { separator(range.end) } else { chunk.len() };
        let selected = &chunk[start..end];
        if selected.is_empty() {
            return;
        }
        if before <= range.start {
            self.first_line_bytes += selected.find('\n').unwrap_or(selected.len());
        }
        self.bytes += selected.len();
        self.ends_in_newline = selected.ends_with('\n');
        // Look past a newline exactly at the byte boundary: another line (even an
        // empty one) can change which truncation limit was reached first.
        let remaining = (DEFAULT_MAX_BYTES + 2).saturating_sub(self.prefix.len());
        let mut keep = remaining.min(selected.len());
        while !selected.is_char_boundary(keep) {
            keep += 1;
        }
        self.prefix.push_str(&selected[..keep]);
    }

    pub fn truncate(&self) -> TruncationResult {
        let mut result = truncate_head(&self.prefix, TruncationOptions::default());
        if self.bytes > self.prefix.len() {
            result.total_bytes = self.bytes;
            result.total_lines = self.total.min(self.range().end) - self.start - usize::from(self.ends_in_newline);
        }
        result
    }
}

/// Only an incomplete UTF-8 scalar at the end must wait for more bytes. Invalid
/// sequences elsewhere are replaced exactly as in `String::from_utf8_lossy`.
fn complete_prefix(bytes: &[u8]) -> usize {
    for index in (bytes.len().saturating_sub(3)..bytes.len()).rev() {
        if bytes[index] & 0xc0 == 0x80 {
            continue;
        }
        if std::str::from_utf8(&bytes[index..]).is_err_and(|e| e.error_len().is_none()) {
            return index;
        }
        break;
    }
    bytes.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compare the bounded scan against selecting lines from the complete decoded file.
    fn check(bytes: &[u8], reader: impl Read, offset: usize, limit: Option<usize>) {
        let args = ReadArgs { path: String::new(), offset: Some(offset as f64), limit: limit.map(|n| n as f64) };
        let window = TextWindow::new(&args).scan(reader).unwrap();
        let text = String::from_utf8_lossy(bytes);
        let lines: Vec<_> = text.split('\n').collect();
        let selected =
            lines.iter().skip(offset - 1).take(limit.unwrap_or(usize::MAX)).copied().collect::<Vec<_>>().join("\n");
        assert_eq!(window.total, lines.len());
        assert_eq!(window.first_line_bytes, selected.split('\n').next().unwrap().len());
        assert!(window.prefix.len() <= DEFAULT_MAX_BYTES + 5);
        assert_eq!(window.truncate(), truncate_head(&selected, TruncationOptions::default()));
    }

    #[test]
    fn ranges_and_lossy_decoding_agree_at_every_split() {
        let mut bytes = "a\r\n🦀\n\nπ".as_bytes().to_vec();
        bytes.extend_from_slice(b"\xf0\x9f\x80\n\x80\xc0\x80\n\xe2\x82");
        for at in 0..=bytes.len() {
            for offset in 1..=7 {
                for limit in [None, Some(0), Some(1), Some(2), Some(8)] {
                    check(&bytes, bytes[..at].chain(&bytes[at..]), offset, limit);
                }
            }
        }
    }

    #[test]
    fn bounded_prefix_preserves_exact_limits_and_oversized_line_metadata() {
        for n in [DEFAULT_MAX_BYTES - 1, DEFAULT_MAX_BYTES, DEFAULT_MAX_BYTES + 1, 65535, 256 * 1024] {
            for suffix in ["\n", "\n\n", "🦀\ntail\n", "x\n\nmore"] {
                let text = format!("head\n{}{suffix}", "a".repeat(n));
                for limit in [None, Some(1), Some(2)] {
                    check(text.as_bytes(), text.as_bytes(), 2, limit);
                }
            }
        }
        let text = "line\r\n".repeat(32000);
        for (offset, limit) in [(1, None), (12000, Some(9000)), (32001, None)] {
            check(text.as_bytes(), text.as_bytes(), offset, limit);
        }
    }
}
