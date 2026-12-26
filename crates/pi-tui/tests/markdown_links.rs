//! Port of the upstream `markdown.test.ts` cases for links a terminal cannot open, the
//! `resolveLink` hook, and `showLinkUrls`.

use crate::markdown_common;

use std::rc::Rc;

use markdown_common::{Capabilities, default_theme, strip_ansi};
use pi_tui::Component;
use pi_tui::components::{Markdown, MarkdownOptions, MarkdownTheme, default_link_url};

fn rendered(text: &str, theme: MarkdownTheme) -> String {
    Markdown::new(text, 0, 0, theme, None, MarkdownOptions::default()).render(80).join("")
}

fn without_osc8(text: &str) -> String {
    let osc = regex::Regex::new(r"\x1b\]8;;[^\x1b]*\x1b\\").expect("regex");
    strip_ansi(&osc.replace_all(text, "")).trim_end().to_string()
}

#[test]
fn renders_links_without_an_openable_target_as_plain_text_with_the_target() {
    let _caps = Capabilities::set(true, false);
    let theme = MarkdownTheme { link: Rc::new(|text: &str| format!("<{text}>")), ..default_theme() };
    let output = rendered("[notes](_trash/notes.md) and [\u{2026}](\u{2026})", theme);
    assert!(!output.contains("\x1b]8;;"), "no hyperlink: {output:?}");
    assert!(!output.contains('<'), "no link style: {output:?}");
    assert_eq!(strip_ansi(&output).trim_end(), "notes (_trash/notes.md) and \u{2026}");
}

#[test]
fn hyperlinks_the_url_returned_by_resolve_link() {
    let _caps = Capabilities::set(true, false);
    let resolve = Rc::new(|href: &str| Some(format!("file:///repo/{href}")));
    let theme = MarkdownTheme { resolve_link: Some(resolve), ..default_theme() };
    let output = rendered("[notes](notes.md)", theme);
    assert!(output.contains("\x1b]8;;file:///repo/notes.md\x1b\\"), "{output:?}");
    assert_eq!(without_osc8(&output), "notes");
}

#[test]
fn prints_link_targets_next_to_clickable_links_when_show_link_urls_is_set() {
    let _caps = Capabilities::set(true, false);
    let theme = MarkdownTheme { show_link_urls: true, ..default_theme() };
    let output = rendered("[Pi](https://pi.dev/) https://example.com", theme);
    assert!(output.contains("\x1b]8;;https://pi.dev/\x1b\\"), "{output:?}");
    assert_eq!(without_osc8(&output), "Pi (https://pi.dev/) https://example.com");
}

#[test]
fn keeps_only_hrefs_a_terminal_can_open_by_default() {
    for href in ["https://pi.dev/", "HTTP://pi.dev/", "mailto:a@b.c", "file:///tmp/a.md"] {
        assert_eq!(default_link_url(href).as_deref(), Some(href));
    }
    for href in ["notes.md", "#section", "vscode://file/x", "\u{2026}", ""] {
        assert_eq!(default_link_url(href), None, "{href:?}");
    }
}
