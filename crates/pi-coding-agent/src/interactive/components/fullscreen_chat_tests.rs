use std::cell::Cell;

use pi_ai::{AssistantMessage, ContentBlock};
use pi_tui::layout::{get_scroll_view_box, render_layout_frame};
use pi_tui::line_chunks::ChunkedLines;
use pi_tui::{Spacer, component};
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
    layout.chat.borrow_mut().clear();
    assert!(frame(&layout, 60).is_empty());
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
