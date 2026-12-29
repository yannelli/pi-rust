use std::cell::{Cell, RefCell};

use pi_ai::{AssistantMessage, ContentBlock};
use pi_tui::layout::{get_scroll_view_box, render_layout_frame};
use pi_tui::line_chunks::ChunkedLines;
use pi_tui::{Container, Spacer, component};
use serde_json::json;

use super::*;
use crate::interactive::components::{RenderOptions, ToolDisplay, ToolExecutionOptions};
use crate::interactive::layout::Layout;
use crate::interactive::renderers::{ToolRenderContext, ToolRenderer, ToolResultView};
use crate::interactive_components::test_support::Harness;
use crate::settings::SettingsManager;

fn layout() -> Layout {
    Layout::new(component(Container::new()), &SettingsManager::in_memory(json!({})))
}

fn frame(layout: &Layout, width: usize) -> Rc<ChunkedLines> {
    let frame = render_layout_frame(&layout.root, width, 10, Rc::new(|| {}));
    get_scroll_view_box(&frame, &layout.transcript).unwrap().scroll_content_lines.clone().unwrap()
}

#[derive(Default)]
struct Probe {
    renders: Rc<Cell<usize>>,
    invalidate: RefCell<Option<Rc<dyn Fn()>>>,
}

struct CountedRow(Rc<Cell<usize>>);

impl Component for CountedRow {
    fn render(&mut self, width: usize) -> Vec<String> {
        self.0.set(self.0.get() + 1);
        vec![format!("render {} at {width}", self.0.get())]
    }
}

impl ToolRenderer for Probe {
    fn self_shell(&self) -> bool {
        true
    }

    fn render_call(&self, context: &mut ToolRenderContext<'_>) -> ComponentRef {
        self.invalidate.replace(Some(context.invalidate.clone()));
        component(CountedRow(self.renders.clone()))
    }

    fn render_result(&self, _: &ToolResultView, _: &mut ToolRenderContext<'_>) -> Option<ComponentRef> {
        None
    }
}

#[test]
fn cached_chunks_keep_identity_and_reuse_the_fallback_buffer() {
    let chunks: LineChunks = vec![
        Rc::new(vec![String::new()]),
        Rc::new(vec!["a".into(), "b".into()]),
        Rc::new(Vec::new()),
        Rc::new(vec!["c".into()]),
    ];
    let mut row = RowCache::default();
    assert!(std::mem::size_of_val(&row.chunks) <= size_of::<LineChunks>() + size_of::<usize>());
    let mut storage = None;
    for len in [0, 1, 2, 4, 3, 0, 4, 2, 1, 0] {
        if len == 0 {
            row.clear();
        } else {
            row.chunks.replace(&chunks[..len]);
        }
        match (&row.chunks, len) {
            (CachedChunks::One(_), 1) | (CachedChunks::Pair(_), 2) => storage = None,
            (CachedChunks::Other(buffer), 0) => assert_eq!(buffer.capacity() > 0, storage.is_some()),
            (CachedChunks::Other(buffer), 3..) => {
                assert_eq!(buffer.as_ptr(), *storage.get_or_insert(buffer.as_ptr()));
            }
            _ => panic!("unexpected cache storage for {len} chunks"),
        }
        let mut painted = LineChunks::new();
        row.chunks.append_to(&mut painted);
        assert_eq!(painted.len(), len);
        assert!(painted.iter().zip(&chunks).all(|(actual, expected)| Rc::ptr_eq(actual, expected)));
        drop(painted);
        for (index, chunk) in chunks.iter().enumerate() {
            assert_eq!(Rc::strong_count(chunk), if index < len { 2 } else { 1 });
        }
    }
}

#[test]
fn offscreen_tool_chunks_survive_projection_and_refresh_after_rebinding() {
    let harness = Harness::new(80, 10, |_| Spacer::new(0));
    let layout = layout();
    let tool = component(ToolExecutionComponent::new(
        "read",
        "id",
        json!({"path": "notes.txt"}),
        ToolExecutionOptions::default(),
        ToolDisplay::Generic,
        &harness.tui,
        ".".into(),
    ));
    tool.borrow_mut().update_result(ToolResultView::default(), false);
    for rows in [layout.chat.as_ref(), &layout.rows.projected] {
        let mut rows = rows.borrow_mut();
        rows.add_child(tool.clone());
        rows.add_child(component(Spacer::new(100)));
    }
    let ordinary = frame(&layout, 80);
    {
        let mut tool = tool.borrow_mut();
        let row = tool.row_cache().unwrap();
        assert!(matches!(&row.chunks, CachedChunks::Pair(_)));
        assert_eq!(row.height, chunks_len(&ordinary.chunks()[..2]));
    }
    layout.rows.active.set(true);
    let projected = frame(&layout, 80);
    assert_eq!(ordinary, projected);
    assert!(ordinary.chunks()[..2].iter().zip(projected.chunks()).all(|(a, b)| Rc::ptr_eq(a, b)));

    let probe = Rc::new(Probe::default());
    tool.borrow_mut().refresh_display(|_| ToolDisplay::Renderer(probe.clone()));
    let rebound = frame(&layout, 80);
    assert!(rebound[1].contains("render 1"));
    layout.rows.active.set(false);
    assert!(Rc::ptr_eq(&rebound.chunks()[1], &frame(&layout, 80).chunks()[1]));
    assert_eq!(probe.renders.get(), 1);
    probe.invalidate.borrow().as_ref().unwrap()();
    let updated = frame(&layout, 80);
    assert!(updated[1].contains("render 2"));
    layout.rows.active.set(true);
    assert!(Rc::ptr_eq(&updated.chunks()[1], &frame(&layout, 80).chunks()[1]));
    assert_eq!(probe.renders.get(), 2);
}

#[test]
fn offscreen_tools_keep_their_lines_until_visible_or_invalidated() {
    let harness = Harness::new(80, 10, |_| Spacer::new(0));
    let layout = layout();
    let probe = Rc::new(Probe::default());
    let tool = component(ToolExecutionComponent::new(
        "probe",
        "id",
        json!({}),
        ToolExecutionOptions::default(),
        ToolDisplay::Renderer(probe.clone()),
        &harness.tui,
        ".".into(),
    ));
    layout.chat.borrow_mut().add_child(tool.clone());
    layout.chat.borrow_mut().add_child(component(Spacer::new(100)));
    frame(&layout, 80);
    frame(&layout, 80);
    assert_eq!(probe.renders.get(), 2, "pending tools stay live");
    tool.borrow_mut().update_result(ToolResultView::default(), false);
    let settled = frame(&layout, 80);
    assert_eq!(frame(&layout, 80), settled);
    assert_eq!(probe.renders.get(), 3);
    probe.invalidate.borrow().as_ref().unwrap()();
    assert!(frame(&layout, 80)[1].contains("render 4"));
    assert!(frame(&layout, 60)[1].contains("render 5"));
    layout.transcript.scroll_to_start();
    assert!(frame(&layout, 60)[1].contains("render 6"));
    layout.transcript.scroll_to_end();
    assert!(frame(&layout, 60)[1].contains("render 6"));
    tool.borrow_mut().update_args(json!({"path": "changed"}));
    assert!(tool.borrow_mut().row_cache().is_none());
    let updated = frame(&layout, 60);
    assert!(updated[1].contains("render 7"));
    assert_eq!(frame(&layout, 60), updated, "the refreshed offscreen row is cached again");
    layout.chat.borrow_mut().clear();
    assert!(frame(&layout, 60).is_empty());
}

#[test]
fn projected_viewport_keeps_line_offsets_and_offscreen_anchors() {
    let layout = layout();
    let rows = &layout.rows;
    rows.active.set(true);
    for height in [0, 3, 0, 2, 0, 5, 0, 2, 0, 5] {
        rows.projected.borrow_mut().add_child(component(Spacer::new(height)));
    }
    let mut chat = FullscreenChat::new(rows.clone(), layout.transcript.clone());
    let mut paint = || {
        let mut chunks = vec![Rc::new(vec!["header".into()]), Rc::new(vec!["resources".into()])];
        chat.render_chunks(80, &mut chunks);
        assert_eq!(chunks_len(&chunks), 19);
    };

    // Before the first layout, the prefix extends beyond the zero-height viewport.
    paint();
    assert_eq!(rows.first_visible.get(), Some((1, 0)));
    assert_eq!(rows.near.get(), None);

    layout.transcript.update_layout(19, 3, Rc::new(|| {}));
    layout.transcript.scroll_to(8, ScrollViewScrollToOptions { disable_follow: true });
    rows.anchor.set(Some((1, 9)));
    paint();
    assert_eq!(rows.first_visible.get(), Some((5, 1)));
    assert_eq!(rows.near.get(), Some((3, 7)), "only rows overlapping [5, 14)");
    assert_eq!(layout.transcript.scroll_top(), 4, "clamp the offset in a row above the range");

    rows.anchor.set(Some((8, 3)));
    paint();
    assert_eq!(layout.transcript.scroll_top(), 14, "a zero-height anchor still has a position");
    layout.transcript.scroll_to_end();
    rows.anchor.set(Some((1, 0)));
    paint();
    assert_eq!(layout.transcript.scroll_top(), 16);
    assert!(layout.transcript.is_following_end());
}

#[test]
fn changing_renderers_does_not_retain_cleared_rows_for_mouse_events() {
    let layout = layout();
    for fullscreen_first in [true, false] {
        let row = component(Spacer::new(1));
        let weak = Rc::downgrade(&row);
        layout.chat.borrow_mut().add_child(row);
        for fullscreen in [fullscreen_first, !fullscreen_first] {
            if fullscreen {
                frame(&layout, 80);
            } else {
                layout.document.borrow_mut().render(80);
            }
            layout.chat.borrow_mut().clear();
        }
        assert!(weak.upgrade().is_none());
    }
}

#[test]
fn offscreen_message_edits_and_reflow_match_the_uncached_document() {
    let layout = layout();
    let options = RenderOptions::default();
    let user = component(UserMessageComponent::new("a question that wraps at narrow widths", &options));
    let message = AssistantMessage { content: vec![ContentBlock::text("answer")], ..Default::default() };
    let reply = component(AssistantMessageComponent::new(Some(&message), false, "thinking", options));
    layout.chat.borrow_mut().add_child(user.clone());
    layout.chat.borrow_mut().add_child(reply.clone());
    layout.chat.borrow_mut().add_child(component(Spacer::new(100)));
    let check = |width| assert_eq!(frame(&layout, width).to_vec(), layout.document.borrow_mut().render(width));
    check(80);
    check(80);
    reply.borrow_mut().set_display_text(Some("replacement".into()));
    user.borrow_mut()
        .set_chat_style(crate::extension_ui::ChatStyle { user_prefix: Some("> ".into()), ..Default::default() });
    check(80);
    check(20);
}
