//! Extension details keep the name and actions visible while paging through metadata.

use pi_tui::utils::{replace_control_characters, visible_width, wrap_text_with_ansi};

use super::{BrowserTab, ExtensionRow, ExtensionsBrowser, Mode, RowAction, metadata};
use crate::interactive_components::{key_hint, key_text, raw_key_hint};
use crate::theme::{ThemeBg, ThemeColor, theme};

pub(super) fn render(browser: &mut ExtensionsBrowser, width: usize, status: Vec<String>) -> Vec<String> {
    let mut lines = vec![breadcrumb(browser.tab, width)];
    let (id, action) = match &browser.mode {
        Mode::Details { id, action } => (id, Some(*action)),
        Mode::ConfirmRemove { id, .. } => (id, None),
        Mode::List => unreachable!(),
    };
    let Some(row) = browser.row_by_id(id) else { return lines };
    let inner = width.saturating_sub(4).max(1);
    let actions = browser.row_actions(row);
    let header = header(row, &actions, action, browser.busy, inner);
    lines.extend(header.into_iter().map(|line| format!("  {line}")));
    let mut body = description(row, inner);
    body.extend(metadata::render(row, browser.tab, inner));
    let mut footer = status;
    if action.is_some() {
        footer.extend(hints(browser.busy, actions.len(), inner));
    }

    // Leave room for pi's footer, the closing border and the two blank lines.
    let available = browser.terminal.borrow().rows().saturating_sub(lines.len() + footer.len() + 6);
    lines.push(String::new());
    lines.extend(page(browser, body, available).into_iter().map(|line| format!("  {line}")));
    lines.push(String::new());
    lines.extend(footer.into_iter().map(|line| format!("  {line}")));
    lines
}

fn page(browser: &mut ExtensionsBrowser, body: Vec<String>, available: usize) -> Vec<String> {
    let size = if body.len() > available { available.saturating_sub(1) } else { available }.max(1);
    browser.detail_pages = body.len().div_ceil(size).max(1);
    browser.detail_page = browser.detail_page.min(browser.detail_pages - 1);
    if browser.detail_pages == 1 {
        return body;
    }
    let mut lines: Vec<_> = body.into_iter().skip(browser.detail_page * size).take(size).collect();
    let keys = format!("{}/{}", key_text("tui.select.pageUp"), key_text("tui.select.pageDown"));
    let page = format!("{}/{}  {}", browser.detail_page + 1, browser.detail_pages, raw_key_hint(&keys, "scroll"));
    lines.push(theme().fg(ThemeColor::Muted, &page));
    lines
}

fn description(row: &ExtensionRow, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    if !row.description.is_empty() {
        lines.extend(wrap_text_with_ansi(&replace_control_characters(&row.description), width.min(96)));
    }
    if !row.tags.is_empty() {
        let tags =
            row.tags.iter().map(|tag| format!("#{}", replace_control_characters(tag))).collect::<Vec<_>>().join("  ");
        lines.extend(wrap_text_with_ansi(&theme().fg(ThemeColor::Muted, &tags), width));
    }
    if !lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn breadcrumb(tab: BrowserTab, width: usize) -> String {
    let t = theme();
    let tab = match tab {
        BrowserTab::Installed => "Installed",
        BrowserTab::Marketplace => "Marketplace",
    };
    let title = format!("{} {} {}", t.fg(ThemeColor::Muted, "Extensions"), t.fg(ThemeColor::Dim, "›"), t.bold(tab));
    let rule = "─".repeat(width.saturating_sub(visible_width(&title) + 4));
    format!("{} {title} {}", t.fg(ThemeColor::Border, "──"), t.fg(ThemeColor::Border, &rule))
}

fn header(row: &ExtensionRow, actions: &[RowAction], selected: Option<usize>, busy: bool, width: usize) -> Vec<String> {
    let t = theme();
    let name = row
        .id
        .strip_prefix("marketplace:")
        .and_then(|slug| row.name.strip_suffix(&format!(" ({slug})")))
        .unwrap_or(&row.name);
    let mut title = t.fg(ThemeColor::Accent, &t.bold(&replace_control_characters(name.trim())));
    if !row.version.is_empty() {
        let version = replace_control_characters(row.version.trim_start_matches('v'));
        title.push_str(&t.fg(ThemeColor::Muted, &format!("  v{version}")));
    }
    let (color, state) = match (row.installed, row.enabled) {
        (_, Some(true)) => (ThemeColor::Success, "● installed, enabled"),
        (_, Some(false)) => (ThemeColor::Muted, "○ installed, disabled"),
        (true, None) => (ThemeColor::Success, "● installed"),
        (false, None) => (ThemeColor::Muted, "○ not installed"),
    };
    let mut lines = wrap_text_with_ansi(&title, width);
    push_group(&mut lines, t.fg(color, state), "   ", width);
    if row.update_available {
        push_group(&mut lines, t.fg(ThemeColor::Warning, "↑ update available"), "   ", width);
    }
    if let Some(selected) = selected {
        let buttons = buttons(actions, selected, busy, width);
        if let ([title], [bar]) = (lines.as_mut_slice(), buttons.as_slice())
            && let Some(space @ 4..) = width.checked_sub(visible_width(title) + visible_width(bar))
        {
            title.push_str(&" ".repeat(space));
            title.push_str(bar);
        } else {
            lines.extend(buttons);
        }
    } else {
        let prompt = format!("Remove {}? y confirm · n cancel", replace_control_characters(row.name.trim()));
        lines.extend(wrap_text_with_ansi(&t.fg(ThemeColor::Warning, &prompt), width));
    }
    lines
}

fn push_group(lines: &mut Vec<String>, group: String, separator: &str, width: usize) {
    if let Some(last) = lines.last_mut()
        && visible_width(last) + visible_width(separator) + visible_width(&group) <= width
    {
        last.push_str(separator);
        last.push_str(&group);
    } else {
        lines.extend(wrap_text_with_ansi(&group, width));
    }
}

fn buttons(actions: &[RowAction], selected: usize, busy: bool, width: usize) -> Vec<String> {
    let t = theme();
    let mut lines = Vec::new();
    for (i, action) in actions.iter().enumerate() {
        let label = action.label();
        let button = if busy {
            t.fg(ThemeColor::Dim, &format!("   {label} "))
        } else if i == selected {
            let color = if *action == RowAction::Remove { ThemeColor::Error } else { ThemeColor::Accent };
            let active = t.fg(color, &t.bold(&format!(" → {label} ")));
            t.bg(ThemeBg::SelectedBg, &active)
        } else {
            format!("   {label} ")
        };
        push_group(&mut lines, button, "  ", width);
    }
    if let [bar] = lines.as_mut_slice()
        && visible_width(bar) + 9 <= width
    {
        bar.insert_str(0, &t.fg(ThemeColor::Muted, "Actions  "));
    }
    lines
}

fn hints(busy: bool, count: usize, width: usize) -> Vec<String> {
    let t = theme();
    let mut lines = Vec::new();
    let separator = t.fg(ThemeColor::Dim, " · ");
    if busy {
        lines.push(t.fg(ThemeColor::Warning, "busy: changes disabled"));
    } else {
        if count > 1 {
            lines.push(raw_key_hint("←→", "choose"));
        }
        if count > 0 {
            push_group(&mut lines, key_hint("tui.select.confirm", "run"), &separator, width);
        }
    }
    let back = if width < 48 && key_text("tui.select.cancel") == "escape/ctrl+c" {
        raw_key_hint("esc", "back")
    } else {
        key_hint("tui.select.cancel", "back")
    };
    push_group(&mut lines, back, &separator, width);
    lines
}
