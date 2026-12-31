//! Rendering for [`ExtensionsBrowser`]: tabs, search, rows or details, status, and key hints.

use pi_tui::Component;
use pi_tui::list_overflow::ListRow;
use pi_tui::utils::{replace_control_characters, truncate_to_width, wrap_text_with_ansi};

use super::input::space_toggles;
use super::{BrowserTab, ExtensionRow, ExtensionsBrowser, Mode, details};
use crate::interactive_components::{key_hint, raw_key_hint};
use crate::theme::{ThemeColor, theme};

const MAX_VISIBLE: usize = 10;

pub(super) fn render(browser: &mut ExtensionsBrowser, width: usize) -> Vec<String> {
    let t = theme();
    let mut lines = if browser.mode == Mode::List {
        let mut lines = vec![t.fg(ThemeColor::Border, &"─".repeat(width))];
        lines.push(format!(" {}", t.fg(ThemeColor::Accent, &t.bold("Extensions"))));
        lines.push(tabs_line(browser));
        lines.extend(browser.search.render(width));
        lines.push(String::new());
        lines.extend(list_lines(browser, width));
        lines.push(String::new());
        lines.extend(status_lines(browser, width.saturating_sub(2).max(1)).into_iter().map(|line| format!(" {line}")));
        let hints = hints(browser).join(&t.fg(ThemeColor::Dim, " · "));
        lines.extend(wrap_text_with_ansi(&format!(" {hints}"), width.max(1)));
        lines
    } else {
        details::render(browser, width, status_lines(browser, width.saturating_sub(4).max(1)))
    };
    lines.push(t.fg(ThemeColor::Border, &"─".repeat(width)));
    lines.into_iter().map(|line| truncate_to_width(&line, width)).collect()
}

fn status_lines(browser: &ExtensionsBrowser, width: usize) -> Vec<String> {
    let t = theme();
    let mut lines = Vec::new();
    if browser.reload_offered {
        let saved = if browser.status.is_some() {
            ""
        } else if width < 43 {
            "✓ Saved. "
        } else {
            "✓ Extension change saved. "
        };
        let reload = t.fg(ThemeColor::Warning, "Ctrl+R to reload.");
        lines.extend(wrap_text_with_ansi(&format!("{}{reload}", t.fg(ThemeColor::Success, saved)), width));
    }
    if let Some(status) = &browser.status {
        let color = if browser.busy { ThemeColor::Accent } else { ThemeColor::Muted };
        let prefix = if browser.busy { "⋯ " } else { "" };
        lines.extend(wrap_text_with_ansi(&t.fg(color, &format!("{prefix}{}", plain_lines(status))), width));
    }
    lines
}

/// Status and error text can carry npm or loader output: each line loses its control characters,
/// and the line breaks stay so a multi-line error still reads as one.
fn plain_lines(text: &str) -> String {
    text.split('\n').map(replace_control_characters).collect::<Vec<_>>().join("\n")
}

fn tabs_line(browser: &ExtensionsBrowser) -> String {
    let t = theme();
    let catalog_count = if browser.catalog_loaded { format!(" ({})", browser.catalog.len()) } else { String::new() };
    let tab = |label: String, active: bool| {
        if active { t.fg(ThemeColor::Accent, &t.bold(&format!("[{label}]"))) } else { t.fg(ThemeColor::Muted, &label) }
    };
    format!(
        " {}  {}",
        tab(format!("Installed ({})", browser.installed.len()), browser.tab == BrowserTab::Installed),
        tab(format!("Marketplace{catalog_count}"), browser.tab == BrowserTab::Marketplace),
    )
}

fn list_lines(browser: &ExtensionsBrowser, width: usize) -> Vec<String> {
    let t = theme();
    if browser.tab == BrowserTab::Marketplace {
        if let Some(error) = &browser.catalog_error {
            let mut lines = wrap_text_with_ansi(
                &t.fg(ThemeColor::Warning, &format!(" Marketplace unavailable: {}", plain_lines(error))),
                width,
            );
            lines.push(t.fg(ThemeColor::Muted, " Installed extensions still work. Tab to return."));
            if browser.catalog.is_empty() {
                return lines;
            }
            lines.push(String::new());
            lines.extend(row_lines(browser, width));
            return lines;
        }
        if !browser.catalog_loaded {
            return vec![t.fg(ThemeColor::Muted, " Loading marketplace…")];
        }
    }
    if browser.rows().is_empty() {
        let empty = match browser.tab {
            BrowserTab::Installed => " No extensions installed",
            BrowserTab::Marketplace => " No marketplace extensions",
        };
        return vec![t.fg(ThemeColor::Muted, empty)];
    }
    row_lines(browser, width)
}

fn row_lines(browser: &ExtensionsBrowser, width: usize) -> Vec<String> {
    let t = theme();
    let visible = browser.visible();
    if visible.is_empty() {
        return vec![t.fg(ThemeColor::Muted, " No matching extensions")];
    }
    let selected = browser.selected.min(visible.len() - 1);
    let rows: Vec<ListRow> = visible
        .iter()
        .enumerate()
        .map(|(position, &index)| row_line(&browser.rows()[index], position == selected))
        .collect();
    let rendered = browser.overflow.borrow_mut().render(&rows, selected, MAX_VISIBLE, width);
    let (start, end) = (rendered.range.start, rendered.range.end);
    let mut lines = rendered.lines;
    if start > 0 || end < visible.len() {
        lines.push(t.fg(ThemeColor::Muted, &format!("  ({}/{})", selected + 1, visible.len())));
    }
    lines
}

fn row_line(row: &ExtensionRow, selected: bool) -> ListRow {
    let t = theme();
    let prefix = if selected { t.fg(ThemeColor::Accent, "→ ") } else { "  ".to_string() };
    let state = match row.enabled {
        Some(true) => t.fg(ThemeColor::Success, "● "),
        Some(false) => t.fg(ThemeColor::Muted, "○ "),
        None if row.installed => t.fg(ThemeColor::Success, "✓ "),
        None => "  ".to_string(),
    };
    let name = replace_control_characters(&row.name);
    let name = if selected { t.fg(ThemeColor::Accent, &name) } else { name };
    let mut line = format!("{name}{}", markers(row));
    if !row.description.is_empty() {
        line.push_str(&t.fg(ThemeColor::Dim, &format!("  {}", replace_control_characters(&row.description))));
    }
    ListRow::new(format!(" {prefix}{state}"), line)
}

fn markers(row: &ExtensionRow) -> String {
    let t = theme();
    let mut out = String::new();
    if !row.version.is_empty() {
        let version = replace_control_characters(row.version.trim_start_matches('v'));
        out.push_str(&t.fg(ThemeColor::Muted, &format!(" v{version}")));
    }
    if !row.source.is_empty() {
        out.push_str(&t.fg(ThemeColor::Dim, &format!(" [{}]", replace_control_characters(&row.source))));
    }
    if row.enabled == Some(false) {
        out.push_str(&t.fg(ThemeColor::Muted, " disabled"));
    }
    if row.update_available {
        out.push_str(&t.fg(ThemeColor::Warning, " update available"));
    }
    out
}

fn hints(browser: &ExtensionsBrowser) -> Vec<String> {
    let t = theme();
    let mut hints = Vec::new();
    if browser.busy {
        hints.push(t.fg(ThemeColor::Warning, "busy: changes disabled"));
    }
    hints.push(raw_key_hint("↑↓", "select"));
    hints.push(key_hint("tui.select.confirm", "details and actions"));
    match browser.tab {
        BrowserTab::Installed => {
            if space_toggles(browser) {
                hints.push(raw_key_hint("space", "toggle"));
            }
            hints.push(raw_key_hint("ctrl+u", "update"));
            hints.push(raw_key_hint("ctrl+d", "remove"));
            hints.push(raw_key_hint("tab", "marketplace"));
        }
        BrowserTab::Marketplace => {
            hints.push(raw_key_hint("ctrl+i", "install (Kitty keyboard)"));
            hints.push(raw_key_hint("ctrl+u", "update"));
            hints.push(raw_key_hint("ctrl+d", "remove"));
            hints.push(raw_key_hint("tab", "installed"));
        }
    }
    if browser.reload_offered {
        hints.push(raw_key_hint("ctrl+r", "reload"));
    }
    let close = if browser.search.get_value().is_empty() { "close" } else { "clear search" };
    hints.push(key_hint("tui.select.cancel", close));
    hints
}
