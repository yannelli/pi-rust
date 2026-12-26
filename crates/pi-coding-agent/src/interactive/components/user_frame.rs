use pi_tui::utils::truncate_to_width_with;
use pi_tui::visible_width;

use crate::extension_ui::UserMessageStyle;
use crate::theme::{ThemeColor, theme};

pub(super) struct UserFrame<'a> {
    style: UserMessageStyle,
    width: usize,
    prefix: &'a str,
}

impl<'a> UserFrame<'a> {
    pub(super) fn new(style: UserMessageStyle, width: usize, prefix: &'a str) -> Self {
        let prefix =
            if prefix.is_empty() { if style == UserMessageStyle::Labeled { "User" } else { "│ " } } else { prefix };
        Self { style, width, prefix }
    }

    pub(super) fn content_width(&self) -> usize {
        let inset = match self.style {
            UserMessageStyle::Labeled if self.width >= 5 => 4,
            UserMessageStyle::Labeled => 2,
            UserMessageStyle::FramedCopyFriendly => 1,
            _ => visible_width(self.prefix),
        };
        if self.width > inset { self.width - inset } else { self.width }
    }

    pub(super) fn decorate(&self, lines: Vec<String>) -> Vec<String> {
        let width = self.width;
        let inner = self.content_width();
        let border = |s: &str| theme().fg(ThemeColor::Border, s);
        let mut rows = Vec::with_capacity(lines.len() + 4);
        if self.style == UserMessageStyle::Labeled && width > 2 {
            let label = self.prefix.trim_end();
            let title = if visible_width(label) + 5 <= width { format!("─ {label} ") } else { String::new() };
            let rule = "─".repeat(width - 2 - visible_width(&title));
            rows.push(border(&format!("╭{title}{rule}╮")));
            let pad = if width >= 5 { " " } else { "" };
            let side = border("│");
            for line in lines {
                let body = truncate_to_width_with(&line, inner, "", true);
                rows.push(format!("{side}{pad}{body}{pad}{side}"));
            }
            rows.push(border(&format!("╰{}╯", "─".repeat(width - 2))));
            return rows;
        }
        let framed = matches!(self.style, UserMessageStyle::Framed | UserMessageStyle::FramedCopyFriendly);
        let rail = match self.style {
            _ if width == inner => "",
            UserMessageStyle::FramedCopyFriendly => " ",
            _ => self.prefix,
        };
        if framed {
            rows.push(border(&"─".repeat(width)));
            rows.push(rail.trim_end().to_string());
        }
        for line in lines {
            rows.push(format!("{rail}{}", truncate_to_width_with(&line, inner, "", false)));
        }
        if framed {
            rows.push(rail.trim_end().to_string());
            rows.push(border(&"─".repeat(width)));
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use pi_tui::utils::strip_terminal_sequences;
    use pi_tui::{Component, visible_width};
    use serde_json::json;

    use super::super::{RenderOptions, UserMessageComponent};
    use crate::extension_ui::ChatStyle;

    #[test]
    fn message_styles_reflow_and_restore_the_native_rows() {
        let mut message = UserMessageComponent::new("first\nsecond", &RenderOptions::default());
        let original = message.render(30);
        for style in ["framed", "framed-copy-friendly", "compact", "labeled"] {
            let prefix = if style == "labeled" { "User" } else { "▏ " };
            message.set_chat_style(ChatStyle::from_json(&json!({"userPrefix": prefix, "userMessageStyle": style})));
            for width in [1, 2, 3, 4, 5, 9, 16, 30] {
                let rows = message.render(width);
                assert!(rows.iter().all(|row| visible_width(row) <= width), "{width}: {rows:?}");
            }
            let rows: Vec<_> = message.render(30).iter().map(|line| strip_terminal_sequences(line)).collect();
            match style {
                "framed" => assert!(rows[0].starts_with('─') && rows[3].starts_with("▏ second")),
                "framed-copy-friendly" => assert!(rows[0].starts_with('─') && rows[3].starts_with(" second")),
                "compact" => assert!(rows[0].starts_with("▏ first") && rows[1].starts_with("▏ second")),
                _ => assert!(rows[0].starts_with("╭─ User ") && rows[2].starts_with("│ second")),
            }
        }
        message.set_chat_style(ChatStyle::default());
        assert_eq!(message.render(30), original);
    }
}
