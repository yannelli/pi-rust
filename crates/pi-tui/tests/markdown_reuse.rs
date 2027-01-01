//! Port of upstream `markdown.test.ts` "Block reuse": a render reuses the blocks and the code
//! highlighting of the last render.

use std::cell::RefCell;
use std::rc::Rc;

use crate::markdown_common;

use markdown_common::{Capabilities, GREEN, chalk_apply, default_theme, plain};
use pi_tui::Component;
use pi_tui::components::{Markdown, MarkdownOptions, MarkdownTheme};

fn counting_theme(calls: Rc<RefCell<Vec<String>>>) -> MarkdownTheme {
    MarkdownTheme {
        highlight_code: Some(Rc::new(move |code: &str, lang: Option<&str>| {
            calls.borrow_mut().push(format!("{}:{code}", lang.unwrap_or_default()));
            code.split('\n').map(|line| chalk_apply(&[GREEN], line)).collect()
        })),
        ..default_theme()
    }
}

fn markdown_with(text: &str, theme: MarkdownTheme) -> Markdown {
    Markdown::new(text, 0, 0, theme, None, MarkdownOptions::default())
}

#[test]
fn highlights_a_code_block_once_across_streamed_text_and_resizes_and_again_after_invalidate() {
    let _caps = Capabilities::plain();
    let calls = Rc::new(RefCell::new(Vec::new()));
    let mut markdown = markdown_with("```ts\nx\n```", counting_theme(calls.clone()));
    markdown.render(80);
    markdown.set_text("```ts\nx\n```\n\nafter");
    markdown.render(40);
    assert_eq!(*calls.borrow(), ["ts:x"]);
    markdown.invalidate();
    markdown.render(40);
    assert_eq!(*calls.borrow(), ["ts:x", "ts:x"]);
}

#[test]
fn renders_a_block_again_when_the_block_after_it_changes_its_spacing() {
    let _caps = Capabilities::plain();
    let mut markdown = markdown_with("# Title", default_theme());
    markdown.render(80);
    markdown.set_text("# Title\nfoo");
    let lines: Vec<String> = plain(&markdown.render(80)).iter().map(|line| line.trim().to_string()).collect();
    assert_eq!(lines, ["Title", "", "foo"]);
}

fn fresh_render(text: &str, width: usize) -> Vec<String> {
    markdown_with(text, default_theme()).render(width)
}

// Rust-only: an HTML anchor open across blocks stops bare URLs from becoming links in them.
#[test]
fn follows_an_html_anchor_that_stays_open_across_blocks() {
    let _caps = Capabilities::set(true, false);
    let url_then_close = "https://example.org\n\nend </a>";
    let mut markdown = markdown_with(url_then_close, default_theme());
    assert!(markdown.render(60).join("\n").contains("\x1b]8;;https://example.org"));
    let opened_before = format!("See <a href='x'>\n\n{url_then_close}");
    markdown.set_text(&opened_before);
    assert_eq!(markdown.render(60), fresh_render(&opened_before, 60));

    // Both URL blocks have the same source and the same next block kind; only the first links.
    let outside_then_inside = format!("{}\n\nSee <a href='x'>\n\n{url_then_close}", "https://example.org");
    let lines = markdown_with(&outside_then_inside, default_theme()).render(60);
    let url_lines: Vec<bool> = lines
        .iter()
        .filter(|line| line.contains("example.org"))
        .map(|line| line.contains("\x1b]8;;https://example.org"))
        .collect();
    assert_eq!(url_lines, [true, false]);
}

#[test]
fn follows_changed_reference_link_definitions() {
    let _caps = Capabilities::plain();
    let mut markdown = markdown_with("[a][x]\n\n[x]: https://one.example", default_theme());
    markdown.render(80);
    markdown.set_text("[a][x]\n\n[x]: https://two.example");
    assert!(plain(&markdown.render(80)).join("\n").contains("https://two.example"));
}

#[test]
fn renders_reused_blocks_like_a_new_component() {
    let _caps = Capabilities::plain();
    let calls = Rc::new(RefCell::new(Vec::new()));
    let mut streamed =
        Markdown::new("# Title\n\n```ts\nx", 2, 1, counting_theme(calls.clone()), None, MarkdownOptions::default());
    streamed.render(30);
    for text in [
        "# Title\n\n```ts\nx\n```",
        "# Title\n\n```ts\nx\n```\n\n- one\n- two",
        "# Title\n\n```ts\nx\n```\n\n- one\n- two\n\nend",
    ] {
        streamed.set_text(text);
        for width in [30, 12] {
            let fresh = Markdown::new(text, 2, 1, counting_theme(calls.clone()), None, MarkdownOptions::default())
                .render(width);
            assert_eq!(streamed.render(width), fresh, "{text:?} at {width}");
        }
    }
}

#[test]
fn padding_changes_render_the_blocks_again() {
    let _caps = Capabilities::plain();
    let mut markdown = markdown_with("one\n\ntwo", default_theme());
    assert_eq!(markdown.render(8), ["one     ", "        ", "two     "]);
    markdown.set_padding(2, 0);
    assert_eq!(markdown.render(8), ["  one   ", "        ", "  two   "]);
}
