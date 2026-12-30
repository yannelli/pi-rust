//! The completion list follows every edit and cursor move, and lists the arguments after a completed command.

use crate::editor_common;

use std::cell::RefCell;
use std::rc::Rc;

use editor_common::{TestEditor, editor, flush, plain_lines, type_text};
use pi_tui::autocomplete::{AutocompleteItem, AutocompleteProvider, CombinedAutocompleteProvider, SlashCommand};

const TAB: &str = "\t";
const ENTER: &str = "\r";
const ESCAPE: &str = "\x1b";
const DOWN: &str = "\x1b[B";
const UP: &str = "\x1b[A";
const CTRL_A: &str = "\x01";
const CTRL_U: &str = "\x15";
const CTRL_W: &str = "\x17";
const CTRL_Y: &str = "\x19";
const CTRL_UNDERSCORE: &str = "\x1f";

/// `/router <action>`, where `use ` takes an account. `/help` takes no arguments.
fn router() -> Rc<dyn AutocompleteProvider> {
    let router = SlashCommand::new("router", None).with_argument_completions(|prefix| {
        let values: &[&str] = if prefix.starts_with("use ") {
            &["use claude", "use codex"]
        } else {
            &["status", "refresh", "reset", "use "]
        };
        let matching = values.iter().filter(|value| value.starts_with(prefix));
        Some(matching.map(|value| AutocompleteItem::new(*value, value.trim())).collect())
    });
    let commands = vec![router.into(), SlashCommand::new("help", None).into()];
    Rc::new(CombinedAutocompleteProvider::new(commands, "/nonexistent", None))
}

fn router_editor() -> (TestEditor, Rc<RefCell<Vec<String>>>) {
    let editor = editor();
    editor.set_autocomplete_provider(router());
    let submitted = Rc::new(RefCell::new(Vec::new()));
    let sink = submitted.clone();
    editor.on_submit(move |text| sink.borrow_mut().push(text.to_string()));
    (editor, submitted)
}

fn press(editor: &TestEditor, keys: &[&str]) {
    for key in keys {
        editor.handle_input(key);
        flush();
    }
}

fn typed(editor: &TestEditor, text: &str) {
    type_text(editor, text);
    flush();
}

/// The rows of the list, with the arrow of the chosen one.
fn rows(editor: &TestEditor) -> Vec<String> {
    if !editor.is_showing_autocomplete() {
        return Vec::new();
    }
    let lines = plain_lines(&editor.render(80));
    lines[3..].iter().map(|line| line.trim_end().to_string()).collect()
}

const ACTIONS: [&str; 4] = ["  status", "  refresh", "  reset", "  use"];

#[test]
fn tab_on_a_command_name_lists_its_arguments() {
    let (editor, submitted) = router_editor();
    typed(&editor, "/rou");
    press(&editor, &[TAB]);
    assert_eq!(editor.get_text(), "/router ");
    assert_eq!(rows(&editor), ACTIONS);
    press(&editor, &[ENTER]);
    assert_eq!(*submitted.borrow(), ["/router"], "Enter runs the command until a row is chosen");
    assert!(!editor.is_showing_autocomplete());

    typed(&editor, "/hel");
    press(&editor, &[TAB]);
    assert_eq!((editor.get_text().as_str(), editor.is_showing_autocomplete()), ("/help ", false));
}

#[test]
fn a_chosen_argument_is_completed() {
    for (key, expected) in [(TAB, "/router status"), (DOWN, "/router status"), (UP, "/router use ")] {
        let (editor, submitted) = router_editor();
        typed(&editor, "/router ");
        press(&editor, &[key]);
        if key != TAB {
            press(&editor, &[ENTER]);
        }
        assert_eq!(editor.get_text(), expected);
        assert!(submitted.borrow().is_empty());
    }
}

#[test]
fn an_argument_that_ends_in_a_space_lists_the_next_ones() {
    let (editor, submitted) = router_editor();
    typed(&editor, "/router u");
    press(&editor, &[TAB]);
    assert_eq!(editor.get_text(), "/router use ");
    assert_eq!(rows(&editor), ["  use claude", "  use codex"]);
    press(&editor, &[DOWN, TAB]);
    assert_eq!((editor.get_text().as_str(), editor.is_showing_autocomplete()), ("/router use claude", false));
    press(&editor, &[ENTER]);
    assert_eq!(*submitted.borrow(), ["/router use claude"]);
}

#[test]
fn tab_that_completes_the_only_match_lists_the_next_arguments() {
    let (editor, _) = router_editor();
    typed(&editor, "/router u");
    press(&editor, &[ESCAPE, TAB]);
    assert_eq!(editor.get_text(), "/router use ");
    assert_eq!(rows(&editor), ["  use claude", "  use codex"]);
}

#[test]
fn enter_runs_an_argument_typed_without_its_value() {
    let (editor, submitted) = router_editor();
    typed(&editor, "/router use");
    assert_eq!(rows(&editor), ["→ use"]);
    press(&editor, &[ENTER]);
    assert_eq!(*submitted.borrow(), ["/router use"]);
}

#[test]
fn a_space_lists_arguments_after_the_list_closed() {
    let (editor, _) = router_editor();
    typed(&editor, "/router");
    press(&editor, &[ESCAPE, " "]);
    assert_eq!(rows(&editor), ACTIONS);
}

#[test]
fn deleting_words_and_lines_refreshes_the_list() {
    let (editor, _) = router_editor();
    typed(&editor, "/router re");
    assert_eq!(rows(&editor), ["→ refresh", "  reset"]);
    press(&editor, &[CTRL_W]);
    assert_eq!(rows(&editor), ACTIONS, "an open list follows the text");

    typed(&editor, "zz");
    assert!(!editor.is_showing_autocomplete());
    press(&editor, &[CTRL_W]);
    assert_eq!(rows(&editor), ACTIONS, "a closed list has matches again");
}

#[test]
fn yanking_a_command_lists_its_arguments() {
    let (editor, _) = router_editor();
    typed(&editor, "/router re");
    press(&editor, &[CTRL_U]);
    assert_eq!((editor.get_text().as_str(), editor.is_showing_autocomplete()), ("", false));
    press(&editor, &[CTRL_Y]);
    assert_eq!(rows(&editor), ["→ refresh", "  reset"]);
}

#[test]
fn a_list_opened_with_tab_closes_on_empty_text() {
    let (editor, _) = router_editor();
    typed(&editor, "/router ");
    press(&editor, &[ESCAPE, TAB]);
    assert_eq!(rows(&editor), ["→ status", "  refresh", "  reset", "  use"]);
    press(&editor, &[CTRL_U]);
    assert!(!editor.is_showing_autocomplete());
}

#[test]
fn undoing_a_completion_lists_the_matches_again() {
    let (editor, _) = router_editor();
    typed(&editor, "/router re");
    press(&editor, &[TAB]);
    assert_eq!((editor.get_text().as_str(), editor.is_showing_autocomplete()), ("/router refresh", false));
    press(&editor, &[CTRL_UNDERSCORE]);
    assert_eq!(editor.get_text(), "/router re");
    assert_eq!(rows(&editor), ["→ refresh", "  reset"]);
}

#[test]
fn line_and_word_moves_refresh_an_open_list() {
    let (editor, _) = router_editor();
    typed(&editor, "/router re");
    press(&editor, &["\x1bb"]);
    assert_eq!(rows(&editor), ACTIONS);
    press(&editor, &[CTRL_A]);
    assert!(!editor.is_showing_autocomplete());
}

#[test]
fn text_without_matches_is_asked_of_a_new_provider() {
    let editor = editor();
    editor.set_autocomplete_provider(Rc::new(CombinedAutocompleteProvider::new(Vec::new(), "/nonexistent", None)));
    typed(&editor, "/router re");
    assert!(!editor.is_showing_autocomplete());
    editor.set_autocomplete_provider(router());
    flush();
    assert_eq!(rows(&editor), ["→ refresh", "  reset"]);

    press(&editor, &[ESCAPE]);
    editor.set_autocomplete_provider(router());
    flush();
    assert!(!editor.is_showing_autocomplete(), "a list the user closed stays closed");
}
