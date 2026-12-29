//! Small builders shared by the dialog components.

use std::cell::RefCell;
use std::rc::Rc;

use pi_tui::components::{Spacer, Text, TruncatedText};
use pi_tui::list_overflow::{ListRow, ListRows};
use pi_tui::{ComponentRef, component};

use super::DynamicBorder;
use crate::extensions::{ExtensionError, ExtensionRunner};
use crate::theme::{ThemeColor, theme};

/// Let a patched selector decorate the native rows without changing mouse hit targets.
#[derive(Default)]
pub(crate) struct SelectorPatch {
    runner: std::sync::Weak<ExtensionRunner>,
    kind: &'static str,
}

impl SelectorPatch {
    pub(crate) fn bind(&mut self, runner: Option<std::sync::Arc<ExtensionRunner>>, kind: &'static str) {
        if let Some(runner) = runner.filter(|runner| runner.has_selector_patch(kind)) {
            self.runner = std::sync::Arc::downgrade(&runner);
            self.kind = kind;
        }
    }

    pub(super) fn apply(&mut self, lines: Vec<String>, width: usize) -> Vec<String> {
        let Some(runner) = self.runner.upgrade().filter(|runner| !runner.is_stale()) else { return lines };
        let input = serde_json::json!({"selector": self.kind, "lines": lines});
        let error = match runner.render_patched_component(input, width) {
            Ok(Some(patched)) if patched.len() == lines.len() => return patched,
            Ok(_) => "A selector patch changed the number of rows".into(),
            Err(error) => error,
        };
        self.runner = std::sync::Weak::new();
        runner.emit_error(ExtensionError {
            extension_path: format!("{} selector", self.kind),
            event: "render".into(),
            error,
            stack: None,
        });
        lines
    }
}

/// A [`Text`] child.
pub fn text(content: &str, padding_x: usize, padding_y: usize) -> ComponentRef {
    component(Text::new(content, padding_x, padding_y))
}

/// A [`TruncatedText`] child.
pub fn truncated(content: &str, padding_x: usize, padding_y: usize) -> ComponentRef {
    component(TruncatedText::new(content, padding_x, padding_y))
}

/// Selectable rows fitted with the current list overflow setting.
pub fn list_rows(rows: Vec<ListRow>, selected: usize, max_lines: usize) -> ComponentRef {
    component(ListRows::new(rows, selected, max_lines))
}

/// A [`Spacer`] child.
pub fn spacer(lines: usize) -> ComponentRef {
    component(Spacer::new(lines))
}

/// A [`DynamicBorder`] child in the default color.
pub fn border() -> ComponentRef {
    component(DynamicBorder::new())
}

/// Text in a theme color.
pub fn fg(color: ThemeColor, content: &str) -> String {
    theme().fg(color, content)
}

/// Bold text.
pub fn bold(content: &str) -> String {
    theme().bold(content)
}

/// A callback shared between a component and the lists it rebuilds.
pub type Shared<F> = Rc<RefCell<Box<F>>>;

/// Wraps a callback for sharing.
pub fn shared<F: ?Sized>(callback: Box<F>) -> Shared<F> {
    Rc::new(RefCell::new(callback))
}

/// [`pi_tui::fuzzy::fuzzy_filter`] with computed search text.
pub fn fuzzy_filter_by<T: Clone>(items: &[T], query: &str, get_text: impl Fn(&T) -> String) -> Vec<T> {
    let pairs: Vec<(T, String)> = items.iter().map(|item| (item.clone(), get_text(item))).collect();
    pi_tui::fuzzy::fuzzy_filter(pairs, query, |(_, text): &(T, String)| text.as_str())
        .into_iter()
        .map(|(item, _)| item)
        .collect()
}

/// Approximates JavaScript `localeCompare` for identifiers: case-insensitive first, then
/// lowercase before uppercase.
pub fn locale_compare(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| b.cmp(a))
}

/// Upstream `frame` of the `/llama` and `/mcp` views: accent borders, a bold title, the body,
/// and a dim footer line.
pub fn frame(title: &str, body: Vec<pi_tui::ComponentRef>, footer: Option<&str>) -> pi_tui::Container {
    let accent_border = || component(DynamicBorder::with_color(|text| theme().fg(ThemeColor::Accent, text)));
    let mut container = pi_tui::Container::new();
    container.add_child(accent_border());
    container.add_child(self::text(&fg(ThemeColor::Accent, &bold(title)), 1, 0));
    for child in body {
        container.add_child(child);
    }
    if let Some(footer) = footer.filter(|footer| !footer.is_empty()) {
        container.add_child(spacer(1));
        container.add_child(self::text(&fg(ThemeColor::Dim, footer), 1, 0));
    }
    container.add_child(accent_border());
    container
}

/// Cuts lines wider than `width`, as the `/llama` and `/mcp` views do before returning them.
pub fn clamp_lines(lines: Vec<String>, width: usize) -> Vec<String> {
    lines
        .into_iter()
        .map(|line| {
            if pi_tui::utils::visible_width(&line) > width {
                pi_tui::utils::truncate_to_width_with(&line, width, "", false)
            } else {
                line
            }
        })
        .collect()
}
