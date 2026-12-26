//! Readline display widths from Node 22's ICU. See `scripts/gen-string-width.mjs`.

#[path = "tty_width_table.rs"]
mod table;

/// Columns one code point takes: 0, 1, or 2.
fn code_point_width(code: u32) -> u32 {
    if code < 127 {
        return u32::from(code >= 32);
    }
    let index = table::RUNS.partition_point(|run| run >> 2 <= code);
    table::RUNS[index.saturating_sub(1)] & 3
}

/// Completion labels arrive normalized as a whole rather than one scalar at a time.
pub(crate) fn string_width(text: &str) -> u32 {
    text.chars().map(|character| code_point_width(character as u32)).sum()
}

/// Node measures each scalar separately. Normalizing the whole line can change wrap points.
pub(crate) fn display_position(text: &str, columns: f64, tab_size: f64) -> (f64, f64) {
    let mut offset = 0.0_f64;
    let mut rows = 0.0;
    for ch in text.chars() {
        match ch {
            '\n' => {
                let lines = (offset / columns).ceil();
                rows += if lines == 0.0 || lines.is_nan() { 1.0 } else { lines };
                offset = 0.0;
            }
            '\t' => offset += tab_size - offset % tab_size,
            _ => {
                let width = code_point_width(ch as u32);
                if width == 2 && (offset + 1.0) % columns == 0.0 {
                    offset += 1.0;
                }
                offset += f64::from(width);
            }
        }
    }
    let cols = offset % columns;
    (cols, rows + (offset - cols) / columns)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_follow_icu() {
        assert_eq!(string_width("a"), 1);
        assert_eq!(string_width("\u{7f}"), 0);
        assert_eq!(string_width("漢字"), 4);
        assert_eq!(string_width("e\u{301}"), 1);
        assert_eq!(string_width("\u{ad}"), 1);
        assert_eq!(string_width("👍"), 2);
        assert_eq!(string_width("\u{200d}"), 0);
        assert_eq!(string_width("\u{10ffff}"), 1);
    }
}
