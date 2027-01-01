//! Aligned extension fields. Keep URLs and paths out of side-by-side columns for copying.

use pi_tui::terminal_image::hyperlink;
use pi_tui::utils::{replace_control_characters, visible_width, wrap_text_with_ansi};

use super::{AboutField, BrowserTab, ExtensionRow, Parity};
use crate::interactive_components::links::web_url;
use crate::theme::{ThemeColor, theme};

/// Each wrapped line reopens the link, so a long target grows the output with its square.
const MAX_LINK_TARGET: usize = 512;

struct Field {
    label: &'static str,
    value: String,
}

impl Field {
    fn plain(label: &'static str, value: &str) -> Self {
        Self { label, value: replace_control_characters(value) }
    }

    fn about(field: &AboutField) -> Self {
        let t = theme();
        let mut shown = Self::plain(field.label, &field.text);
        if let Some(url) = &field.url {
            let target = web_url(url).filter(|target| target.len() <= MAX_LINK_TARGET);
            let text = target.map_or_else(|| shown.value.clone(), |target| hyperlink(&shown.value, &target));
            shown.value = t.fg(ThemeColor::MdLink, &text);
        }
        match field.parity {
            Some(Parity::Full) => shown.value.push_str(&t.fg(ThemeColor::Success, " (full parity)")),
            Some(Parity::Partial) => shown.value.push_str(&t.fg(ThemeColor::Warning, " (partial parity)")),
            None => {}
        }
        shown
    }
}

pub(super) fn render(row: &ExtensionRow, tab: BrowserTab, width: usize) -> Vec<String> {
    let (mut links, credits): (Vec<_>, Vec<_>) =
        row.about.iter().map(Field::about).partition(|field| matches!(field.label, "Repository" | "Website"));
    if !row.path.is_empty() {
        links.push(Field::plain("Path", &row.path));
    }
    let mut package = vec![Field::plain("ID", &row.id)];
    if !row.source.is_empty() && row.source != row.id {
        package.push(Field::plain("Source", &row.source));
    }
    let details =
        row.details.iter().filter(|(_, value)| !value.is_empty()).map(|(label, value)| Field::plain(label, value));
    let mut lines = match tab {
        BrowserTab::Marketplace => {
            package.extend(details);
            sections(("Credits", credits), ("Package", package), width)
        }
        BrowserTab::Installed => sections(("Package", package), ("Provides", details.collect()), width),
    };
    if !links.is_empty() {
        lines.push(String::new());
        lines.extend(fields(&links, width));
    }
    lines
}

fn sections(left: (&str, Vec<Field>), right: (&str, Vec<Field>), width: usize) -> Vec<String> {
    if left.1.is_empty() {
        return section(right, width);
    }
    if right.1.is_empty() {
        return section(left, width);
    }
    const GAP: usize = 4;
    if width < 100 {
        let mut lines = section(left, width);
        lines.push(String::new());
        lines.extend(section(right, width));
        return lines;
    }
    let left_width = (width - GAP) / 2;
    let mut lines = section(left, left_width);
    let other = section(right, width - left_width - GAP);
    lines.resize_with(lines.len().max(other.len()), String::new);
    for (line, second) in lines.iter_mut().zip(other) {
        let space = (left_width + GAP).saturating_sub(visible_width(line));
        line.push_str(&" ".repeat(space));
        line.push_str(&second);
    }
    lines
}

fn section((title, items): (&str, Vec<Field>), width: usize) -> Vec<String> {
    let t = theme();
    let rule = "─".repeat(width.saturating_sub(title.len() + 2));
    let mut lines =
        vec![format!("{}  {}", t.fg(ThemeColor::Accent, &t.bold(title)), t.fg(ThemeColor::BorderMuted, &rule))];
    lines.extend(fields(&items, width));
    lines
}

fn fields(items: &[Field], width: usize) -> Vec<String> {
    let t = theme();
    let label_width = items.iter().map(|item| item.label.len()).max().unwrap_or(0);
    let mut lines = Vec::new();
    for group in items.chunk_by(|a, b| a.label == b.label) {
        let label = group[0].label;
        let stacked = width < 48 && group.iter().any(|field| label_width + 2 + visible_width(&field.value) > width);
        let indent = if stacked { 2 } else { label_width + 2 };
        let padding = " ".repeat(indent);
        let label_text = t.fg(ThemeColor::Muted, &format!("{label:>label_width$}: "));
        let mut prefix = if stacked {
            lines.push(t.fg(ThemeColor::Muted, &format!("{label}:")));
            padding.as_str()
        } else {
            &label_text
        };
        for field in group {
            for value in wrap_text_with_ansi(&field.value, width.saturating_sub(indent).max(1)) {
                lines.push(format!("{prefix}{value}"));
                prefix = &padding;
            }
        }
    }
    lines
}
