use pi_tui::Component;
use pi_tui::testing::VirtualTerminal;

use super::BrowserAction;
use super::tests_render::{browser, row};
use crate::interactive_components::test_support::{keys, render_text, setup};

fn type_text(browser: &mut super::ExtensionsBrowser, text: &str) {
    for ch in text.chars() {
        browser.handle_input(&ch.to_string());
    }
}

#[test]
fn search_filters_rows_and_escape_clears_then_closes() {
    let _keys = setup();
    let (mut browser, calls) = browser();
    type_text(&mut browser, "linter");
    let text = render_text(&mut browser, 120);
    assert!(text.contains("linter"), "{text}");
    assert!(!text.contains("git-helper"), "{text}");
    type_text(&mut browser, "zzz");
    assert!(render_text(&mut browser, 120).contains("No matching extensions"));
    browser.handle_input(keys::ESCAPE);
    assert!(render_text(&mut browser, 120).contains("git-helper"));
    assert!(calls.is_empty());
    browser.handle_input(keys::ESCAPE);
    assert_eq!(calls.take(), vec![BrowserAction::Close]);
}

#[test]
fn space_toggles_when_search_is_empty_and_types_otherwise() {
    let _keys = setup();
    let (mut browser, calls) = browser();
    browser.handle_input(keys::SPACE);
    assert_eq!(calls.take(), vec![BrowserAction::Toggle("package:user:git".to_string())]);
    browser.set_status(String::new(), false);
    type_text(&mut browser, "git x");
    assert!(calls.is_empty());
    assert!(render_text(&mut browser, 120).contains("> git x"));
}

#[test]
fn mutation_sets_busy_before_callback_and_blocks_repeats() {
    let _keys = setup();
    let (mut browser, calls) = browser();
    browser.handle_input(keys::SPACE);
    browser.handle_input(keys::SPACE);
    browser.handle_input(&keys::ctrl('u'));
    assert_eq!(calls.take(), vec![BrowserAction::Toggle("package:user:git".to_string())]);
    assert!(render_text(&mut browser, 120).contains("Disabling git-helper"));
}

#[test]
fn tab_switches_to_marketplace_and_enter_installs() {
    let _keys = setup();
    let (mut browser, calls) = browser();
    browser.set_catalog(vec![row("todo", "todo", None, false), row("git", "git-helper", Some(true), true)], None);
    browser.handle_input(keys::TAB);
    let text = render_text(&mut browser, 120);
    assert!(text.contains("[Marketplace (2)]"), "{text}");
    assert!(text.contains("install"), "{text}");
    browser.handle_input(keys::ENTER);
    assert!(render_text(&mut browser, 120).contains("→ Install"));
    browser.handle_input(keys::ENTER);
    assert_eq!(calls.take(), vec![BrowserAction::Install("todo".to_string())]);
    browser.handle_input(keys::SHIFT_TAB);
    assert!(render_text(&mut browser, 120).contains("[Installed (2)]"));
}

#[test]
fn update_and_remove_shortcuts_apply_to_package_rows_only() {
    let _keys = setup();
    let (mut browser, calls) = browser();
    browser.handle_input(keys::DOWN);
    browser.handle_input(&keys::ctrl('u'));
    browser.handle_input(&keys::ctrl('d'));
    assert!(calls.is_empty());
    assert!(!render_text(&mut browser, 120).contains("y confirm"));
    browser.handle_input(keys::UP);
    browser.handle_input(&keys::ctrl('u'));
    assert_eq!(calls.take(), vec![BrowserAction::Update("package:user:git".to_string())]);
}

#[test]
fn horizontal_actions_keep_the_filter_and_confirm_removal() {
    let _keys = setup();
    let (mut browser, calls) = browser();
    type_text(&mut browser, "git-helper");
    browser.handle_input(keys::ENTER);
    assert!(!render_text(&mut browser, 120).contains("> git-helper"));
    browser.handle_input(keys::RIGHT);
    assert!(render_text(&mut browser, 120).contains("→ Update"));
    browser.handle_input(keys::LEFT);
    assert!(render_text(&mut browser, 120).contains("→ Disable"));
    browser.handle_input(keys::LEFT);
    browser.handle_input(keys::ENTER);
    let prompt = render_text(&mut browser, 120);
    assert!(prompt.contains("Remove git-helper? y confirm") && !prompt.contains("Actions"), "{prompt}");
    browser.handle_input("n");
    assert!(calls.is_empty());
    assert!(render_text(&mut browser, 120).contains("> git-helper"));
}

#[test]
fn paging_keeps_actions_in_view_and_resets_on_resize_and_reentry() {
    let _keys = setup();
    let terminal = VirtualTerminal::shared(42, 20);
    let mut package = row("package:user:git", "git-helper", Some(true), false);
    package.details = (1..=18).map(|i| ("Command", format!("/command-{i}"))).collect();
    let mut browser = super::ExtensionsBrowser::new(terminal.clone(), vec![package], |_| {});
    browser.handle_input(keys::ENTER);
    let first = render_text(&mut browser, 42);
    assert!(first.contains("git-helper description") && first.contains("scroll"), "{first}");
    assert!(!first.contains("/command-18"));
    let last_page = |browser: &mut super::ExtensionsBrowser| {
        for _ in 1..browser.detail_pages {
            browser.handle_input(keys::PAGE_DOWN);
        }
        let last = render_text(browser, 42);
        assert!(last.contains("/command-18") && last.contains("→ Disable"), "{last}");
        assert!(last.lines().count() <= 17, "{last}");
    };
    last_page(&mut browser);
    browser.handle_input(keys::PAGE_UP);
    assert!(!render_text(&mut browser, 42).contains("/command-18"));
    browser.handle_input(keys::ESCAPE);
    browser.handle_input(keys::ENTER);
    assert_eq!(render_text(&mut browser, 42), first);
    last_page(&mut browser);
    terminal.borrow_mut().resize(120, 60);
    let full = render_text(&mut browser, 120);
    assert!(
        full.contains("git-helper description") && full.contains("/command-18") && !full.contains("scroll"),
        "{full}"
    );
}

#[test]
fn remove_waits_for_confirmation() {
    let _keys = setup();
    let (mut browser, calls) = browser();
    browser.handle_input(&keys::ctrl('d'));
    assert!(render_text(&mut browser, 120).contains("Remove git-helper? y confirm"));
    browser.handle_input("n");
    assert!(calls.is_empty());
    assert!(!render_text(&mut browser, 120).contains("y confirm"));
    browser.handle_input(&keys::ctrl('d'));
    browser.handle_input("y");
    assert_eq!(calls.take(), vec![BrowserAction::Remove("package:user:git".to_string())]);
}

#[test]
fn busy_blocks_mutations_and_close_but_not_navigation() {
    let _keys = setup();
    let (mut browser, calls) = browser();
    browser.handle_input(&keys::ctrl('d'));
    browser.set_status("Working".to_string(), true);
    browser.handle_input("y");
    browser.handle_input(keys::ESCAPE);
    browser.handle_input(keys::SPACE);
    browser.handle_input(keys::ESCAPE);
    browser.offer_reload();
    browser.handle_input(&keys::ctrl('r'));
    assert!(calls.is_empty());
    browser.handle_input(keys::DOWN);
    browser.handle_input(keys::ENTER);
    assert!(render_text(&mut browser, 120).contains("Path: /home/user/.pi/extensions/linter"));
}

#[test]
fn offline_catalog_keeps_installed_actions_working() {
    let _keys = setup();
    let (mut browser, calls) = browser();
    browser.handle_input(keys::TAB);
    browser.set_catalog(Vec::new(), Some("offline".to_string()));
    browser.handle_input(keys::TAB);
    browser.handle_input(keys::SPACE);
    assert_eq!(calls.take(), vec![BrowserAction::Toggle("package:user:git".to_string())]);
}

#[test]
fn reload_requires_offer() {
    let _keys = setup();
    let (mut browser, calls) = browser();
    browser.handle_input(&keys::ctrl('r'));
    assert!(calls.is_empty());
    browser.offer_reload();
    browser.handle_input(&keys::ctrl('r'));
    assert_eq!(calls.take(), vec![BrowserAction::Reload]);
    assert!(!render_text(&mut browser, 120).contains("Ctrl+R to reload"));
}
