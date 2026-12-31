//! The reload notice owns focus until the new extensions finish `session_start`.

use pi_tui::keybindings::ids;
use pi_tui::keys::decode_printable_key;
use pi_tui::{Component, Container, Spacer, component, get_keybindings};

use crate::interactive::components::ThemedText;
use crate::interactive_components::DynamicBorder;
use crate::theme::{ThemeColor, theme};

pub(super) const RELOAD: &str = "/reload";

#[derive(Clone, Copy)]
pub(super) enum ReloadInput {
    Prefix(&'static str),
    Other,
    Submitted,
}

pub(super) struct ReloadPanel {
    root: Container,
    pub(super) input: ReloadInput,
}

impl ReloadPanel {
    pub(super) fn new() -> Self {
        let mut root = Container::new();
        let border = || component(DynamicBorder::with_color(|text: &str| theme().fg(ThemeColor::Border, text)));
        let message = "Reloading keybindings, extensions, skills, prompts, themes, and context files...";
        root.add_child(border());
        root.add_child(component(Spacer::new(1)));
        root.add_child(component(ThemedText::new(move || theme().fg(ThemeColor::Muted, message), 1, 0)));
        root.add_child(component(Spacer::new(1)));
        root.add_child(border());
        Self { root, input: ReloadInput::Prefix("") }
    }
}

impl Component for ReloadPanel {
    fn render(&mut self, width: usize) -> Vec<String> {
        self.root.render(width)
    }

    fn invalidate(&mut self) {
        self.root.invalidate();
    }

    fn handles_input(&self) -> bool {
        true
    }

    fn handle_input(&mut self, data: &str) {
        use ReloadInput::{Other, Prefix, Submitted};

        // Keep only one exact command. Never buffer or replay arbitrary terminal events.
        if matches!(self.input, Submitted) {
            return;
        }
        if get_keybindings().matches(data, ids::INPUT_SUBMIT) {
            self.input = if matches!(self.input, Prefix(RELOAD)) { Submitted } else { Prefix("") };
        } else if let Prefix(prefix) = self.input {
            let decoded = decode_printable_key(data);
            let text = decoded.as_deref().unwrap_or(data);
            self.input = if RELOAD[prefix.len()..].starts_with(text) {
                Prefix(&RELOAD[..prefix.len() + text.len()])
            } else {
                Other
            };
        }
    }
}
