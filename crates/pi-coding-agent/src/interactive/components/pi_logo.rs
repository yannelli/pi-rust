//! The pi logo: half blocks drawn from the pixels and colors of `appearance.json` (default: the
//! 4-by-4 pi glyph in rust tones, matching upstream `components/pi-logo.ts`).

use pi_tui::colors::{Color, TerminalColorMode, background_ansi, foreground_ansi};
use pi_tui::is_apple_terminal_session;

use crate::appearance::{self, LogoAppearance, WordmarkAppearance};
use crate::theme::theme;

const RESET: &str = "\x1b[0m";

/// One cell with `upper` and `lower` as square pixels.
fn half_block(upper: Option<Color>, lower: Option<Color>, mode: TerminalColorMode) -> String {
    let (colors, glyph) = match (upper, lower) {
        (None, None) => return " ".into(),
        (Some(upper), Some(lower)) if upper == lower => (foreground_ansi(&upper, mode), '█'),
        (Some(upper), Some(lower)) => (foreground_ansi(&upper, mode) + &background_ansi(&lower, mode), '▀'),
        (Some(upper), None) => (foreground_ansi(&upper, mode), '▀'),
        (None, Some(lower)) => (foreground_ansi(&lower, mode), '▄'),
    };
    format!("{colors}{glyph}{RESET}")
}

fn render_logo(logo: &LogoAppearance, mode: TerminalColorMode) -> Vec<String> {
    let line = |rows: &[Vec<Option<Color>>]| {
        let lower = |column: usize| rows.get(1).and_then(|row| row[column]);
        rows[0].iter().enumerate().map(|(column, upper)| half_block(*upper, lower(column), mode)).collect()
    };
    logo.pixels.chunks(2).map(line).collect()
}

/// The logo lines at the current appearance; the last line is padded to the same width.
pub fn pi_logo_lines() -> Vec<String> {
    let appearance = appearance::current();
    render_logo(&appearance.logo, theme().get_color_mode())
}

/// Width and line count of the logo at the current appearance.
pub fn pi_logo_size() -> (usize, usize) {
    let logo = &appearance::current().logo;
    (logo.width(), logo.line_count())
}

/// Compose the startup header text for the active appearance: the logo (or wordmark) with the
/// version on the first line and the key hints on the last line.
pub fn pi_header_text(version: &str, hints: &str, pixel_logo: bool) -> String {
    let appearance = appearance::current();
    let mut lines = if appearance.header.show_logo {
        if pixel_logo { pi_logo_lines() } else { vec![pi_wordmark()] }
    } else {
        Vec::new()
    };
    if appearance.header.show_version {
        match lines.first_mut() {
            Some(first) => {
                first.push(' ');
                first.push_str(version);
            }
            None => lines.push(version.to_string()),
        }
    }
    if appearance.header.show_hints {
        if lines.len() >= 2 {
            if let Some(last) = lines.last_mut() {
                last.push(' ');
                last.push_str(hints);
            }
        } else {
            lines.push(hints.to_string());
        }
    }
    lines.join("\n")
}

/// Apple Terminal draws gaps between rows, so it gets the text wordmark instead.
pub fn supports_pi_logo() -> bool {
    !is_apple_terminal_session()
}

/// Text fallback for the logo: the configured wordmark, in its colors.
pub fn pi_wordmark() -> String {
    let appearance = appearance::current();
    let mode = theme().get_color_mode();
    let WordmarkAppearance { text, colors } = &appearance.wordmark;
    let paint = |(index, ch): (usize, char)| format!("{}{ch}{RESET}", foreground_ansi(&colors[index.min(1)], mode));
    text.chars().enumerate().map(paint).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interactive_components::test_support::plain;
    use crate::theme::tests::global_state;

    #[test]
    fn draws_the_pi_glyph_in_rust_tones() {
        let _theme = global_state();
        assert_eq!(plain(&pi_logo_lines()), ["▀▀█ ", "█▀ █"]);
        assert!(pi_logo_lines()[0].contains("\x1b[38;2;222;94;40m") || pi_logo_lines()[0].contains("\x1b[38;5;"));
        assert_eq!(pi_logo_size(), (4, 2));
    }

    #[test]
    fn header_honors_the_header_switches() {
        let _theme = global_state();
        let raw = pi_header_text("v1.2.3", "hints", true);
        assert_eq!(plain(&[raw]).join("\n"), "▀▀█  v1.2.3\n█▀ █ hints");

        let without_logo = appearance::parse_appearance(r#"{"header":{"showLogo":false}}"#).unwrap();
        appearance::set_current(without_logo);
        assert_eq!(plain(&[pi_header_text("v1.2.3", "hints", true)]).join("\n"), "v1.2.3\nhints");

        let without_hints = appearance::parse_appearance(r#"{"header":{"showHints":false}}"#).unwrap();
        appearance::set_current(without_hints);
        assert_eq!(plain(&[pi_header_text("v1.2.3", "hints", true)]).join("\n"), "▀▀█  v1.2.3\n█▀ █");

        let without_version = appearance::parse_appearance(r#"{"header":{"showVersion":false}}"#).unwrap();
        appearance::set_current(without_version);
        assert_eq!(plain(&[pi_header_text("v1.2.3", "hints", true)]).join("\n"), "▀▀█ \n█▀ █ hints");

        let without_wordmark_logo = appearance::parse_appearance(
            r##"{"wordmark":{"text":"Hi","colors":["#112233"]},"header":{"showHints":false}}"##,
        )
        .unwrap();
        appearance::set_current(without_wordmark_logo);
        let wordmark_header = pi_header_text("v1.2.3", "hints", false);
        assert!(wordmark_header.contains("H") && wordmark_header.contains("i") && wordmark_header.contains("v1.2.3"));

        let appearance =
            appearance::parse_appearance(r#"{"header":{"showLogo":false,"showVersion":false,"showHints":false}}"#)
                .unwrap();
        appearance::set_current(appearance);
        assert_eq!(pi_header_text("v1.2.3", "hints", true), "");
    }

    #[test]
    fn draws_configured_pixels_and_wordmark() {
        let _theme = global_state();
        let configured = appearance::parse_appearance(
            r##"{
                "logo": {"pixels": ["a.", ".b", "a.", ".b"], "colors": {"a": "#ff0000", "b": "#0000ff"}},
                "wordmark": {"text": "Hi", "colors": ["#112233", "#445566"]}
            }"##,
        )
        .unwrap();
        appearance::set_current(configured);
        assert_eq!(plain(&pi_logo_lines()), ["▀▄", "▀▄"]);
        assert_eq!(pi_logo_size(), (2, 2));
        let wordmark = pi_wordmark();
        assert!(wordmark.contains("\x1b[38;2;17;34;51mH") || wordmark.contains("\x1b[38;5;"));
        assert!(wordmark.contains("\x1b[38;2;68;85;102mi") || wordmark.contains("\x1b[38;5;"));
    }
}
