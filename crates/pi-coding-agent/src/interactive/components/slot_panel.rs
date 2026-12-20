//! [`SlotPanel`]: a container an extension fills through a layout slot, drawn at a bounded width.
//!
//! The fullscreen layout gives a stack entry the width its content measures to. An extension
//! component that fills the width it is given (`"=".repeat(width)`) would then measure to the whole
//! row and leave the transcript one column. `SlotPanel` renders its children at the width of the
//! slot instead, and measures to exactly that width.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use pi_tui::utils::{truncate_to_width, visible_width};
use pi_tui::{Component, ComponentRef, Container, MouseResponse, TuiMouseEvent};

/// Share of the terminal width that a side panel takes when the extension asks for no width.
pub(crate) const DEFAULT_SIDE_PANEL_PERCENT: usize = 30;

/// The width an extension asked a slot to take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SlotWidth {
    /// A share of the terminal width, in percent.
    Share(usize),
    /// A fixed number of columns.
    Columns(usize),
}

impl Default for SlotWidth {
    fn default() -> Self {
        Self::Share(DEFAULT_SIDE_PANEL_PERCENT)
    }
}

impl SlotWidth {
    /// The slot width in columns on a terminal that is `columns` wide.
    pub(crate) fn resolve(self, columns: usize) -> usize {
        match self {
            Self::Share(percent) => columns.saturating_mul(percent) / 100,
            Self::Columns(width) => width,
        }
    }
}

/// A slot container that renders its children at the slot's width, and never at the whole row.
pub(crate) struct SlotPanel {
    container: Rc<RefCell<Container>>,
    width: Cell<usize>,
}

impl SlotPanel {
    pub(crate) fn new(container: Rc<RefCell<Container>>) -> Self {
        Self { container, width: Cell::new(0) }
    }

    /// Sets the width in columns; `0` keeps the slot empty.
    pub(crate) fn set_width(&self, width: usize) {
        self.width.set(width);
    }

    /// The slot width, limited so the sibling transcript keeps at least one column.
    fn target_width(&self, available: usize) -> usize {
        let width = self.width.get();
        if width > available { available.saturating_sub(1) } else { width }
    }
}

/// `line` at exactly `width` columns: truncated when longer, padded with spaces when shorter.
fn fit_to_width(mut line: String, width: usize) -> String {
    let visible = visible_width(&line);
    if visible > width {
        return truncate_to_width(&line, width);
    }
    line.push_str(&" ".repeat(width - visible));
    line
}

impl Component for SlotPanel {
    fn render(&mut self, width: usize) -> Vec<String> {
        let target = self.target_width(width.max(1));
        if target == 0 {
            return Vec::new();
        }
        self.container.borrow_mut().render_children(target).into_iter().map(|line| fit_to_width(line, target)).collect()
    }

    fn handle_mouse(&mut self, event: &TuiMouseEvent) -> Option<MouseResponse> {
        self.container.borrow_mut().handle_children_mouse(event)
    }

    fn invalidate(&mut self) {
        self.container.borrow_mut().invalidate_children();
    }

    fn container_children(&self) -> Option<Vec<ComponentRef>> {
        Some(self.container.borrow().children.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pi_tui::{component, components::Text};

    fn panel(width: usize, content: &str) -> SlotPanel {
        let container = Rc::new(RefCell::new(Container::new()));
        container.borrow_mut().add_child(component(Text::new(content, 0, 0)));
        let panel = SlotPanel::new(container);
        panel.set_width(width);
        panel
    }

    #[test]
    fn renders_at_the_slot_width_even_when_the_row_is_wider() {
        let mut narrow = panel(10, "panel");
        assert_eq!(narrow.render(80), vec!["panel     "]);
    }

    #[test]
    fn keeps_wrapped_lines_at_the_slot_width() {
        let mut wrapped = panel(6, "0123456789");
        assert_eq!(wrapped.render(80), vec!["012345", "6789  "]);
    }

    #[test]
    fn keeps_one_column_for_the_row_even_when_the_slot_asks_for_all_of_it() {
        let mut wide = panel(80, "panel");
        assert_eq!(wide.render(40), vec!["panel".to_string() + &" ".repeat(34)]);
    }

    #[test]
    fn keeps_the_slot_width_when_rendered_at_it() {
        let mut exact = panel(20, "panel");
        assert_eq!(exact.render(20), vec!["panel".to_string() + &" ".repeat(15)]);
    }

    #[test]
    fn renders_nothing_for_an_empty_slot() {
        let mut hidden = panel(0, "panel");
        assert!(hidden.render(80).is_empty());
    }

    #[test]
    fn resolves_shares_of_the_terminal_width() {
        assert_eq!(SlotWidth::Share(30).resolve(100), 30);
        assert_eq!(SlotWidth::Share(30).resolve(101), 30);
        assert_eq!(SlotWidth::Columns(42).resolve(100), 42);
        assert_eq!(SlotWidth::default(), SlotWidth::Share(30));
    }
}
