use pi_tui::Component;
use pi_tui::testing::VirtualTerminal;

use super::{AboutField, BrowserAction, BrowserTab, ExtensionRow, ExtensionsBrowser, Parity};
use crate::interactive_components::test_support::{Calls, keys, plain, render_text, setup};
use crate::theme::{ThemeColor, theme};

pub(super) fn row(id: &str, name: &str, enabled: Option<bool>, update: bool) -> ExtensionRow {
    ExtensionRow {
        id: id.to_string(),
        name: name.to_string(),
        description: format!("{name} description"),
        about: Vec::new(),
        source: format!("npm:{}", id.rsplit(':').next().unwrap_or(id)),
        version: "1.2.0".to_string(),
        path: format!("/home/user/.pi/extensions/{name}"),
        tags: vec!["tools".to_string()],
        enabled,
        installed: enabled.is_some(),
        update_available: update,
        details: vec![("Commands", format!("/{name}"))],
    }
}

pub(super) fn installed() -> Vec<ExtensionRow> {
    vec![
        row("package:user:git", "git-helper", Some(true), false),
        row("extension:user:lint", "linter", Some(false), true),
    ]
}

pub(super) fn browser() -> (ExtensionsBrowser, Calls<BrowserAction>) {
    let calls = Calls::new();
    (ExtensionsBrowser::new(VirtualTerminal::shared(120, 60), installed(), calls.recorder()), calls)
}

#[test]
fn renders_installed_rows_with_markers_and_hints() {
    let _keys = setup();
    let (mut browser, _calls) = browser();
    let text = render_text(&mut browser, 120);
    assert!(text.contains("[Installed (2)]"), "{text}");
    assert!(text.contains("Marketplace"), "{text}");
    assert!(text.contains("→ ● git-helper v1.2.0 [npm:git]"), "{text}");
    assert!(text.contains("○ linter v1.2.0 [npm:lint] disabled update available"), "{text}");
    assert!(text.contains("linter description"), "{text}");
    assert!(text.contains("toggle"), "{text}");
    assert!(text.contains("remove"), "{text}");
    assert!(!text.contains("reload"), "{text}");
}

#[test]
fn renders_details_with_path_tags_details_and_actions() {
    let _keys = setup();
    let (mut browser, _calls) = browser();
    browser.handle_input(keys::DOWN);
    browser.handle_input(keys::ENTER);
    let text = render_text(&mut browser, 120);
    assert!(text.contains("Path: /home/user/.pi/extensions/linter"), "{text}");
    assert!(text.contains("#tools"), "{text}");
    assert!(text.contains("○ installed, disabled"), "{text}");
    assert!(text.contains("Commands: /linter"), "{text}");
    assert!(text.contains("→ Enable"), "{text}");
    assert!(!text.contains("Remove"), "{text}");
}

fn marketplace_details(about: Vec<AboutField>) -> ExtensionsBrowser {
    let (mut browser, _calls) = browser();
    let entry = ExtensionRow {
        about,
        source: "marketplace:telnyx".into(),
        description: "A description".into(),
        path: String::new(),
        details: vec![("Release", "v1.2.0".into())],
        ..row("marketplace:telnyx", "Telnyx (telnyx)", None, false)
    };
    browser.set_catalog(vec![entry], None);
    browser.handle_input(keys::TAB);
    browser.handle_input(keys::ENTER);
    browser
}

#[test]
fn marketplace_details_link_the_author_repository_and_website() {
    let _keys = setup();
    let field = |label, text: &str, url: Option<&str>| AboutField {
        label,
        text: text.into(),
        url: url.map(Into::into),
        parity: None,
    };
    let repository = "https://github.com/acme/telnyx/tree/v1.0.0/extensions/telnyx";
    let mut browser = marketplace_details(vec![
        field("Author", "Ada Lovelace (@ada)", Some("https://github.com/ada")),
        field("Repository", repository, Some(repository)),
        field("Website", "https://ada.dev", Some("file:///etc/passwd")),
    ]);
    let raw = browser.render(120).join("\n");
    assert!(raw.contains("\x1b]8;;https://github.com/ada\x1b\\Ada Lovelace (@ada)"), "{raw:?}");
    assert!(!raw.contains("file:"), "only web pages open: {raw:?}");
    let text = render_text(&mut browser, 120);
    let position = |needle: &str| text.find(needle).unwrap_or_else(|| panic!("no {needle:?} in {text}"));
    let order = ["description", "Author: Ada Lovelace (@ada)", "ID:", "Repository: https", "Website: https://ada.dev"];
    assert!(order.map(position).is_sorted(), "{text}");

    let narrow = render_text(&mut browser, 40);
    let joined: String = narrow.split_whitespace().collect();
    assert!(joined.contains(repository), "a long URL wraps in full: {narrow}");
    for line in browser.render(40) {
        assert!(pi_tui::utils::visible_width(&line) <= 40, "{line:?}");
    }
}

#[test]
fn marketplace_details_show_an_oversized_link_as_plain_text() {
    let _keys = setup();
    let website = format!("https://example.com/{}", "a".repeat(2048));
    let repository = format!("https://github.com/acme/telnyx/tree/{}", "b".repeat(400));
    let field = |label, url: &str| AboutField { label, text: url.into(), url: Some(url.into()), parity: None };
    let entry = ExtensionRow {
        about: vec![field("Repository", &repository), field("Website", &website)],
        ..row("marketplace:telnyx", "Telnyx", None, false)
    };
    let lines = super::metadata::render(&entry, BrowserTab::Marketplace, 40);
    let raw = lines.join("\n");
    assert!(raw.contains(&format!("\x1b]8;;{repository}\x1b\\")), "a normal link stays linked");
    assert!(!raw.contains("\x1b]8;;https://example.com"), "the oversized website is plain text");
    let text: String = plain(&lines).concat().split_whitespace().collect();
    assert!(text.contains(&website), "the website keeps its text");
    assert!(raw.len() < 8 * (website.len() + repository.len()), "{} bytes", raw.len());
}

#[test]
fn marketplace_details_print_no_control_characters() {
    let _keys = setup();
    let hostile = "Ada\x1b]8;;https://evil.test\x07\nLovelace\x1b[2J";
    let field = |url: Option<&str>| AboutField {
        label: "Author",
        text: hostile.into(),
        url: url.map(Into::into),
        parity: None,
    };
    let mut browser = marketplace_details(vec![field(None), field(Some("https://github.com/ada"))]);
    let raw = browser.render(120).join("\n");
    assert!(!raw.contains("evil.test\x07") && !raw.contains("\x1b[2J"), "{raw:?}");
    assert_eq!(render_text(&mut browser, 120).matches("Ada ]8;;https://evil.test Lovelace [2J").count(), 2);
}

#[test]
fn marketplace_details_color_the_parity_of_a_port() {
    let _keys = setup();
    let field = |version: &str, parity| AboutField {
        label: "Ported from",
        text: format!("pi-telnyx {version}"),
        url: None,
        parity: Some(parity),
    };
    let mut browser = marketplace_details(vec![field("0.2.1", Parity::Full), field("0.3.0", Parity::Partial)]);
    let raw = browser.render(120).join("\n");
    let t = theme();
    assert!(raw.contains(&t.fg(ThemeColor::Success, " (full parity)")), "{raw:?}");
    assert!(raw.contains(&t.fg(ThemeColor::Warning, " (partial parity)")), "{raw:?}");
    let text = render_text(&mut browser, 120);
    assert!(text.contains("Ported from: pi-telnyx 0.2.1 (full parity)"), "{text}");
    assert_eq!(text.matches("Ported from:").count(), 1);
    assert!(text.contains("pi-telnyx 0.3.0 (partial parity)"), "{text}");
}

#[test]
fn marketplace_details_stack_columns_and_group_credits() {
    let _keys = setup();
    let author = |name: &str| AboutField { label: "Author", text: name.into(), url: None, parity: None };
    let mut browser = marketplace_details(vec![author("Alex"), author("李明")]);
    let wide = render_text(&mut browser, 120);
    assert!(wide.lines().any(|line| line.contains("Credits") && line.contains("Package")), "{wide}");
    assert_eq!(wide.matches("marketplace:telnyx").count(), 1);
    assert!(!wide.contains("Telnyx (telnyx)"));
    for width in [32, 42, 80] {
        let text = render_text(&mut browser, width);
        assert!(text.lines().any(|line| line.contains("Credits") && !line.contains("Package")), "{text}");
        assert_eq!(text.matches("Author:").count(), 1);
        assert!(text.contains("Alex") && text.contains("李明"), "{text}");
        assert!(text.contains("○ not installed"), "{text}");
        assert!(text.lines().all(|line| pi_tui::utils::visible_width(line) <= width));
    }
}

#[test]
fn marketplace_details_leave_out_what_the_index_lacks() {
    let _keys = setup();
    let text = render_text(&mut marketplace_details(Vec::new()), 120);
    for label in ["Author:", "Repository:", "Website:"] {
        assert!(!text.contains(label), "{text}");
    }
}

#[test]
fn package_details_offer_toggle_update_and_remove() {
    let _keys = setup();
    let (mut browser, _calls) = browser();
    browser.handle_input(keys::ENTER);
    let text = render_text(&mut browser, 120);
    assert!(text.contains("→ Disable"), "{text}");
    assert!(
        text.lines().any(|line| line.contains("→ Disable") && line.contains("Update") && line.contains("Remove")),
        "{text}"
    );
}

#[test]
fn renders_marketplace_loading_then_error_inline() {
    let _keys = setup();
    let (mut browser, _calls) = browser();
    browser.handle_input(keys::TAB);
    assert!(render_text(&mut browser, 120).contains("Loading marketplace"));
    browser.set_catalog(Vec::new(), Some("network down".to_string()));
    let text = render_text(&mut browser, 120);
    assert!(text.contains("[Marketplace (0)]"), "{text}");
    assert!(text.contains("Marketplace unavailable: network down"), "{text}");
    assert!(text.contains("Installed extensions still work"), "{text}");
}

#[test]
fn renders_busy_status_and_reload_offer() {
    let _keys = setup();
    let (mut browser, _calls) = browser();
    browser.set_status("Installing todo".to_string(), true);
    browser.offer_reload();
    let text = render_text(&mut browser, 120);
    assert!(text.contains("⋯ Installing todo"), "{text}");
    assert!(text.contains("busy: changes disabled"), "{text}");
    assert!(text.contains("Ctrl+R to reload"), "{text}");
    browser.set_status("Installed todo".to_string(), false);
    let text = render_text(&mut browser, 120);
    assert!(text.contains("Installed todo"), "{text}");
    assert!(!text.contains("busy"), "{text}");
}

#[test]
fn render_fits_narrow_width() {
    let _keys = setup();
    let (mut browser, _calls) = browser();
    for line in browser.render(30) {
        assert!(pi_tui::utils::visible_width(&line) <= 30, "{line:?}");
    }
}

#[test]
fn long_errors_wrap_without_losing_the_reason() {
    let _keys = setup();
    let (mut browser, _) = browser();
    browser.set_status(format!("{} SHA-256 mismatch", "download failed ".repeat(8)), false);
    assert!(
        render_text(&mut browser, 40).split_whitespace().collect::<Vec<_>>().join(" ").contains("SHA-256 mismatch")
    );
    browser.set_status(String::new(), false);
    browser.set_catalog(Vec::new(), Some(format!("{} invalid signature", "index rejected ".repeat(8))));
    browser.handle_input(keys::TAB);
    assert!(
        render_text(&mut browser, 40).split_whitespace().collect::<Vec<_>>().join(" ").contains("invalid signature")
    );
}

#[test]
fn package_text_prints_no_control_characters() {
    let _keys = setup();
    let hostile = "Lint\x1b]8;;https://evil.test\x07now\x1b[2J";
    let package = ExtensionRow {
        name: format!("npm:lint{hostile}"),
        description: hostile.into(),
        version: format!("1.0.0{hostile}"),
        details: vec![("Tool", format!("lint {hostile}"))],
        ..row("package:user:lint", "linter", Some(true), false)
    };
    let mut browser = ExtensionsBrowser::new(VirtualTerminal::shared(200, 60), vec![package], |_| {});
    let assert_inert = |browser: &mut ExtensionsBrowser| {
        let raw = browser.render(200).join("\n");
        assert!(!raw.contains("evil.test\x07") && !raw.contains("\x1b[2J"), "{raw:?}");
    };
    assert_inert(&mut browser);
    assert!(render_text(&mut browser, 200).contains("Lint ]8;;https://evil.test now [2J"));
    browser.handle_input(keys::ENTER);
    assert_inert(&mut browser);
    assert!(render_text(&mut browser, 200).contains("Tool: lint Lint ]8;;https://evil.test now [2J"));
    browser.set_status(format!("Extension change failed: npm ERR!{hostile}\nsecond line"), false);
    assert_inert(&mut browser);
    browser.handle_input(keys::ESCAPE);
    browser.set_catalog(Vec::new(), Some(format!("index rejected{hostile}")));
    browser.handle_input(keys::TAB);
    assert_inert(&mut browser);
}
