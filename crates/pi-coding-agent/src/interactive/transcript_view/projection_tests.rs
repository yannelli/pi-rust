mod headers;

use pi_tui::{
    Component, Container, MouseResponse, Spacer, TuiMouseButton, TuiMouseEvent, TuiMouseEventResult, TuiMouseEventType,
    component, same_component,
};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;

use super::TranscriptView;
use super::plan::Plan;
use super::projection::TranscriptRows;

#[derive(Default)]
struct Probe {
    lines: Rc<Vec<String>>,
    clicks: Vec<(i32, i32)>,
}

impl Component for Probe {
    fn render(&mut self, _: usize) -> Vec<String> {
        self.lines.as_ref().clone()
    }
    fn render_chunks(&mut self, _: usize, out: &mut pi_tui::line_chunks::LineChunks) {
        out.push(self.lines.clone());
    }
    fn handle_mouse(&mut self, event: &TuiMouseEvent) -> Option<MouseResponse> {
        self.clicks.push((event.x, event.y));
        Some(MouseResponse::Handled(TuiMouseEventResult::handled()))
    }
}

fn probe(label: &str, n: usize) -> Rc<RefCell<Probe>> {
    component(Probe { lines: Rc::new((0..n).map(|i| format!("{label}{i}")).collect()), ..Default::default() })
}

fn event(x: i32, y: i32) -> TuiMouseEvent {
    TuiMouseEvent {
        kind: TuiMouseEventType::Click,
        button: TuiMouseButton::Left,
        x,
        y,
        screen_x: x,
        screen_y: y,
        width: 20,
        height: 24,
        shift: false,
        alt: false,
        ctrl: false,
        wheel_delta: None,
        click_count: Some(1),
    }
}

fn build(rows: &TranscriptRows, blocks: Value) -> TranscriptView {
    let mut view = TranscriptView::default();
    view.model.sync(&rows.chat.borrow().children, true, false);
    let plan = Plan::parse("fixture".into(), &blocks, &view.model.rows, view.model.rows.len() as u32, false).unwrap();
    view.model.turns[0].set_plan(Some(plan), &mut view.model.plan_bytes);
    view.projection.splice(rows, &view.model, &view.open, 0, false);
    view
}

#[test]
fn mouse_hits_the_painted_projection_not_the_original_chat() {
    let a = probe("A", 3);
    let c = probe("C", 2);
    let chat = component(Container::new());
    chat.borrow_mut().children = vec![a.clone(), probe("B", 3), c.clone()];
    let rows = TranscriptRows::new(chat.clone());
    assert!(std::ptr::eq(rows.current(), &*chat));
    chat.borrow_mut().render(20);
    chat.borrow_mut().handle_mouse(&event(0, 1));
    assert_eq!(a.borrow().clicks, [(0, 1)]);
    let mut view = build(&rows, json!([{"id":"g","from":1,"to":2,"lines":["SUMMARY"]}]));
    assert_eq!(rows.current().borrow_mut().render(20), ["SUMMARY", "C0", "C1"]);
    rows.current().borrow_mut().handle_mouse(&event(0, 1));
    assert_eq!(c.borrow().clicks, [(0, 0)]);
    for kind in [TuiMouseEventType::Press, TuiMouseEventType::Move] {
        assert!(rows.current().borrow_mut().handle_mouse(&TuiMouseEvent { kind, ..event(0, 0) }).is_none());
    }
    assert!(rows.actions.borrow().is_empty());
    rows.current().borrow_mut().handle_mouse(&event(0, 0));
    let click = rows.actions.borrow_mut().pop().unwrap();
    assert_eq!(click.action, "toggle");
    view.set(&click.block.id, &json!(click.action));
    view.projection.splice(&rows, &view.model, &view.open, 0, false);
    assert_eq!(rows.current().borrow_mut().render(20).len(), 8);
    rows.current().borrow_mut().handle_mouse(&event(0, 6));
    assert_eq!(c.borrow().clicks, [(0, 0), (0, 0)]);
    assert!(chat.borrow().children.iter().zip(&rows.projected.borrow().children).all(|(a, b)| same_component(a, b)));
    rows.clear();
    assert!(rows.projected.borrow().children.is_empty());
}

#[test]
fn block_lines_share_one_chunk_across_screen_modes() {
    use crate::interactive::components::fullscreen_chat::{FullscreenChat, row_revision};

    let layout = super::bench_frames::layout();
    layout.chat.borrow_mut().children = vec![probe("A", 7), probe("B", 40)];
    let lines = ["summary", "\x1b[31m界🙂界\x1b[0m", "\x1b]8;;https://a\x07Link👩\u{200d}\x1b[35m💻\x1b]8;;\x07"];
    let _view = build(&layout.rows, json!([{"id":"g","from":1,"to":1,"lines":lines}]));
    let header = layout.rows.current().borrow().children[0].clone();
    let revision = || row_revision(&mut *header.borrow_mut()).unwrap();
    let before = revision();
    let mut chat = FullscreenChat::new(layout.rows.clone(), layout.transcript.clone());
    let mut out = Vec::new();
    chat.render_chunks(20, &mut out);
    assert_eq!(out[0][0], "summary");
    assert_eq!(Rc::strong_count(&out[0]), 2, "one cached copy and this frame");
    let mut regular = Vec::new();
    layout.document.borrow_mut().render_children_chunks(20, &mut regular);
    assert!(regular.iter().any(|chunk| Rc::ptr_eq(chunk, &out[0])));
    for width in [8, 40, usize::MAX] {
        let mut resized = Vec::new();
        chat.render_chunks(width, &mut resized);
        assert!(Rc::ptr_eq(&resized[0], &out[0]));
        assert_eq!(resized[0].as_slice(), lines);
    }
    assert_eq!(revision(), before);
    chat.invalidate();
    assert_ne!(revision(), before);
    let mut repainted = Vec::new();
    chat.render_chunks(20, &mut repainted);
    assert!(!Rc::ptr_eq(&repainted[0], &out[0]));
    for width in [7, 2, 0, 8] {
        let expected = lines.map(|line| pi_tui::utils::truncate_to_width_with(line, width, "", false));
        assert_eq!(header.borrow_mut().render(width), expected);
    }
    let mut narrow = Vec::new();
    chat.render_chunks(4, &mut narrow);
    assert_eq!(pi_tui::strip_terminal_sequences(&narrow[0][0]), "summ");
}

#[test]
fn nested_prefixes_adjust_local_geometry_and_reuse_chunks() {
    let chat = component(Container::new());
    let a = probe("A", 2);
    chat.borrow_mut().children = vec![component(Spacer::new(1)), a.clone(), probe("B", 1), component(Spacer::new(1))];
    let rows = TranscriptRows::new(chat);
    let mut view = build(
        &rows,
        json!([
            {"id":"outer","from":1,"to":2,"open":true,"indent":"│ ","lines":["all"],"openLines":["open"]},
            {"id":"inner","from":1,"to":1,"indent":"x","lines":["界🙂"],"regions":[{"line":0,"from":2,"to":4,"action":"copy"}]}
        ]),
    );
    assert_eq!(rows.current().borrow_mut().render(20), ["", "open", "│ 界🙂", "│ B0", ""]);
    rows.current().borrow_mut().handle_mouse(&event(5, 2));
    let click = rows.actions.borrow_mut().pop().unwrap();
    assert_eq!((click.action.as_str(), click.event.x), ("copy", 3));
    let render = |width| {
        let mut chunks = Vec::new();
        rows.current().borrow_mut().render_children_chunks(width, &mut chunks);
        chunks
    };
    let first = render(20);
    assert!(Rc::ptr_eq(&first[2], &render(20)[2]));
    assert!(!Rc::ptr_eq(&first[2], &render(10)[2]));
    let next = render(20);
    rows.current().borrow_mut().invalidate();
    assert!(!Rc::ptr_eq(&next[2], &render(20)[2]));
    view.set("all", &json!(true));
    view.projection.splice(&rows, &view.model, &view.open, 0, false);
    assert_eq!(rows.current().borrow_mut().render(20)[2], "│ xA0");
    assert!(rows.current().borrow_mut().handle_mouse(&event(2, 2)).is_none());
    rows.current().borrow_mut().handle_mouse(&event(5, 3));
    assert_eq!(a.borrow().clicks, [(2, 1)]);
    view.set("last", &json!("toggle"));
    view.projection.splice(&rows, &view.model, &view.open, 0, false);
    assert_eq!(rows.current().borrow_mut().render(20), ["", "all", ""]);
    view.set("outer", &Value::Null);
    view.set("all", &Value::Null);
    view.projection.splice(&rows, &view.model, &view.open, 0, false);
    assert_eq!(rows.current().borrow_mut().render(20)[2], "│ 界🙂");
}

#[test]
fn growth_stops_at_text_and_cannot_skip_a_nonmember() {
    use crate::interactive::components::{AssistantMessageComponent, RenderOptions};
    use pi_ai::{AssistantMessage, ContentBlock};

    let chat = component(Container::new());
    chat.borrow_mut().add_child(probe("A", 1));
    let rows = TranscriptRows::new(chat.clone());
    let mut view = TranscriptView::default();
    view.model.sync(&chat.borrow().children, true, true);
    let blocks = json!([{"id":"g","from":1,"to":1,"lines":["group"],"grow":["assistant"]}]);
    let plan = Plan::parse("view".into(), &blocks, &view.model.rows, 1, true).unwrap();
    view.model.turns[0].set_plan(Some(plan), &mut view.model.plan_bytes);
    let assistant = component(AssistantMessageComponent::new(None, false, "thinking", RenderOptions::default()));
    let thinking = ContentBlock::Thinking { thinking: "draft".into(), thinking_signature: None, redacted: false };
    let mut msg = AssistantMessage { content: vec![thinking.clone(), thinking], ..Default::default() };
    assistant.borrow_mut().update_content(&msg, true);
    chat.borrow_mut().add_child(assistant.clone());
    chat.borrow_mut().add_child(probe("break", 1));
    let after = component(AssistantMessageComponent::new(Some(&msg), false, "thinking", RenderOptions::default()));
    chat.borrow_mut().add_child(after.clone());
    view.model.sync(&chat.borrow().children, true, true);
    let facts = view.model.turns[0].request("1.0", &view.model.rows);
    assert_eq!(facts["rows"][1]["thinking"], 1);
    assert_eq!(facts["rows"][1]["text"], false);
    view.projection.splice(&rows, &view.model, &view.open, 0, false);
    assert_eq!(rows.projected.borrow().children.len(), 3);
    assert!(same_component(&rows.projected.borrow().children[2], &(after as pi_tui::ComponentRef)));
    msg.content.push(ContentBlock::text("answer"));
    assistant.borrow_mut().update_content(&msg, true);
    assert_eq!(view.model.sync(&chat.borrow().children, false, true), Some(0));
    view.projection.splice(&rows, &view.model, &view.open, 0, false);
    assert_eq!(rows.projected.borrow().children.len(), 4);
    assert!(same_component(&rows.projected.borrow().children[1], &(assistant as pi_tui::ComponentRef)));
}

#[test]
fn closed_tool_drops_kitty_placements_in_both_screens() {
    use crate::interactive::components::{ToolDisplay, ToolExecutionComponent, ToolExecutionOptions};
    use crate::interactive::renderers::ToolResultView;
    use crate::interactive_components::test_support::Harness;
    use pi_tui::layout::{get_scroll_view_box, render_layout_frame};
    use pi_tui::terminal_image::{ImageProtocol, TerminalCapabilities, get_capabilities, set_capabilities};

    struct Restore(TerminalCapabilities);
    impl Drop for Restore {
        fn drop(&mut self) {
            set_capabilities(self.0);
        }
    }
    let _lock = pi_tui::env::global_state_lock();
    let _restore = Restore(get_capabilities());
    set_capabilities(TerminalCapabilities { images: Some(ImageProtocol::Kitty), true_color: true, hyperlinks: true });
    let layout = super::bench_frames::layout();
    let harness = Harness::new_shared(80, 24, |tui| {
        let mut tool = ToolExecutionComponent::new(
            "read",
            "image-1",
            json!({"path":"one.png"}),
            ToolExecutionOptions::default(),
            ToolDisplay::Generic,
            tui,
            ".".into(),
        );
        tool.set_args_complete();
        tool.update_result(
            ToolResultView {
                content: vec![pi_ai::ContentBlock::Image {
                    data:
                        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aJ6QAAAAASUVORK5CYII="
                            .into(),
                    mime_type: "image/png".into(),
                }],
                duration_ms: Some(21),
                ..Default::default()
            },
            false,
        );
        layout.chat.borrow_mut().add_child(component(tool));
        layout.document.clone()
    });
    let image_in_frame = || {
        let frame = render_layout_frame(&layout.root, 80, 24, Rc::new(|| {}));
        let lines = get_scroll_view_box(&frame, &layout.transcript).unwrap().scroll_content_lines.clone().unwrap();
        lines.iter().any(|line| line.contains("\x1b_G"))
    };
    assert!(harness.terminal.borrow().writes().contains("\x1b_Ga=T"));
    assert!(image_in_frame());
    harness.terminal.borrow_mut().clear_writes();
    let view = build(&layout.rows, json!([{"id":"image","from":1,"to":1,"lines":["one image"]}]));
    let facts = view.model.turns[0].request("1.0", &view.model.rows);
    assert_eq!(facts["rows"][0]["images"], 1);
    assert_eq!(facts["rows"][0]["durationMs"], 21);
    assert_eq!(facts["rows"][0]["status"], "done");
    assert_eq!(facts["rows"][0]["outputLines"], 0);
    harness.tui.request_render(false);
    harness.settle();
    assert!(harness.terminal.borrow().writes().contains("\x1b_Ga=d,d=I,i="));
    assert!(!image_in_frame());
}

#[test]
fn folding_above_the_viewport_keeps_the_same_visible_line() {
    use pi_tui::ScrollViewScrollToOptions;
    use pi_tui::layout::{get_scroll_view_box, render_layout_frame};
    let layout = super::bench_frames::layout();
    layout.chat.borrow_mut().children = vec![probe("A", 7), probe("B", 6), probe("C", 40)];
    let mut view = build(&layout.rows, json!([{"id":"group","from":1,"to":2,"open":true,"lines":["summary"]}]));
    let render = || {
        let frame = render_layout_frame(&layout.root, 80, 10, Rc::new(|| {}));
        let lines = get_scroll_view_box(&frame, &layout.transcript).unwrap().scroll_content_lines.clone().unwrap();
        lines[layout.transcript.scroll_top()].clone()
    };
    render();
    layout.transcript.scroll_to(17, ScrollViewScrollToOptions { disable_follow: true });
    assert_eq!(render(), "C4");
    view.set("group", &json!(false));
    view.projection.splice(&layout.rows, &view.model, &view.open, 0, true);
    assert_eq!(render(), "C4");
    assert_eq!(render(), "C4");
    assert!(!layout.transcript.is_following_end());
}
