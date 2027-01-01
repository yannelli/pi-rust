//! `CodeHighlighter` (upstream `code-highlighter.test.ts`). Upstream also checks that loading the
//! deferred grammars highlights again; here the grammars are built in and cannot change.

use super::*;
use crate::highlight::highlight_calls;

#[test]
fn reuses_its_last_result_until_the_code_or_the_theme_changes() {
    let _state = global_state();
    let code = "const page = html`<div class=\"x\">ok</div>`;";
    let mut highlighter = CodeHighlighter::default();
    let (first, again, other, calls) = with_stable_theme(|| {
        let first = highlighter.highlight(code, Some("javascript")).to_vec();
        let calls = highlight_calls();
        let again = highlighter.highlight(code, Some("javascript")).to_vec();
        let other = highlighter.highlight("const a = 1;", Some("javascript")).to_vec();
        (first, again, other, highlight_calls() - calls)
    });
    assert_eq!(again, first);
    assert_ne!(other, first);
    assert_eq!(calls, 1);

    highlighter.highlight(code, Some("javascript"));
    init_theme(Some("light"), false);
    let calls = highlight_calls();
    let light = highlighter.highlight(code, Some("javascript")).to_vec();
    assert_eq!(highlight_calls() - calls, 1);
    assert_eq!(light, highlight_code(code, Some("javascript")));
    assert_ne!(light, first);
}

#[test]
fn styles_unsupported_languages_in_the_code_block_color() {
    let _state = global_state();
    let lines = highlight_code("a\nb", Some("no-such-language"));
    let color = |line: &str| theme().fg(ThemeColor::MdCodeBlock, line);
    assert_eq!(lines, [color("a"), color("b")]);
}
