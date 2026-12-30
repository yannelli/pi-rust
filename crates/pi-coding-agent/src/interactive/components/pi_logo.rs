//! The pi logo: half blocks drawn from the pixels and colors of `appearance.json` (default: the
//! 4-by-4 pi glyph in rust tones, matching upstream `components/pi-logo.ts`).

use pi_tui::colors::{Color, TerminalColorMode, background_ansi, foreground_ansi, rgb_color};
use pi_tui::is_apple_terminal_session;

use crate::appearance::{self, LogoAppearance};
use crate::theme::theme;

const RESET: &str = "\x1b[0m";

/// The default logo's top bar (rust orange), left leg (oxide), and right leg (copper).
pub const PI_LOGO_COLORS: [[f64; 3]; 3] = [[222.0, 94.0, 40.0], [163.0, 59.0, 26.0], [230.0, 152.0, 79.0]];

/// Default width of the logo in cells.
pub const PI_LOGO_WIDTH: usize = 4;
/// Default height of the logo in lines.
pub const PI_LOGO_HEIGHT: usize = 2;

fn default_color(index: usize) -> Color {
    let [r, g, b] = PI_LOGO_COLORS[index];
    rgb_color(r, g, b).unwrap_or(Color::Indexed(7))
}

fn render_logo(logo: &LogoAppearance, mode: TerminalColorMode) -> Vec<String> {
    let width = logo.width();
    (0..logo.line_count())
        .map(|line| {
            let (upper_row, lower_row) = (line * 2, line * 2 + 1);
            let mut rendered = String::new();
            for column in 0..width {
                match (logo.pixel(column, upper_row), logo.pixel(column, lower_row)) {
                    (None, None) => rendered.push(' '),
                    (Some(upper), None) => {
                        rendered.push_str(&foreground_ansi(&upper, mode));
                        rendered.push('▀');
                        rendered.push_str(RESET);
                    }
                    (None, Some(lower)) => {
                        rendered.push_str(&foreground_ansi(&lower, mode));
                        rendered.push('▄');
                        rendered.push_str(RESET);
                    }
                    (Some(upper), Some(lower)) if upper == lower => {
                        rendered.push_str(&foreground_ansi(&upper, mode));
                        rendered.push('█');
                        rendered.push_str(RESET);
                    }
                    (Some(upper), Some(lower)) => {
                        rendered.push_str(&foreground_ansi(&upper, mode));
                        rendered.push_str(&background_ansi(&lower, mode));
                        rendered.push('▀');
                        rendered.push_str(RESET);
                    }
                }
            }
            rendered
        })
        .collect()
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
    let wordmark = &appearance.wordmark;
    let first = wordmark.colors.first().copied().unwrap_or_else(|| default_color(0));
    let rest = wordmark.colors.get(1).copied().unwrap_or(first);
    let mut rendered = String::new();
    for (index, ch) in wordmark.text.chars().enumerate() {
        let color = if index == 0 { first } else { rest };
        rendered.push_str(&foreground_ansi(&color, mode));
        rendered.push(ch);
        rendered.push_str(RESET);
    }
    rendered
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
        assert_eq!(pi_logo_size(), (PI_LOGO_WIDTH, PI_LOGO_HEIGHT));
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
