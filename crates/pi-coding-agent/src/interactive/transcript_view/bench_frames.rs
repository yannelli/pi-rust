//! Identical layout workload for the base revision and the transcript projection.
use std::hint::black_box;
use std::rc::Rc;
use std::time::Instant;

use pi_tui::layout::render_layout_frame;
use pi_tui::line_chunks::{LineChunks, chunks_len};
use pi_tui::{
    Component, ComponentRef, Container, Spacer, Tui, TuiMouseButton, TuiMouseEvent, TuiMouseEventType, component,
};
use serde_json::json;

use crate::interactive::components::{
    RenderOptions, ToolDisplay, ToolExecutionComponent, ToolExecutionOptions, UserMessageComponent,
};
use crate::interactive::layout::Layout;
use crate::interactive::renderers::ToolResultView;
use crate::interactive_components::test_support::Harness;
use crate::settings::SettingsManager;

struct Fixed(Rc<Vec<String>>);
impl Component for Fixed {
    fn render(&mut self, _: usize) -> Vec<String> {
        self.0.as_ref().clone()
    }
    fn render_chunks(&mut self, _: usize, out: &mut LineChunks) {
        out.push(self.0.clone());
    }
}

pub(super) fn layout() -> Layout {
    Layout::new(component(Container::new()), &SettingsManager::in_memory(json!({})))
}

fn history(tui: &Tui, n: usize, batch: usize) -> Layout {
    let layout = layout();
    let options = RenderOptions::default();
    for i in 0..n {
        let row: ComponentRef = if i % 201 == 0 {
            component(UserMessageComponent::new("Review the latest build log and list changed files", &options))
        } else if n == 5000 {
            let mut tool = ToolExecutionComponent::new(
                "read",
                &format!("call-{i}"),
                json!({"path":format!("src/file-{i}.rs")}),
                ToolExecutionOptions::default(),
                ToolDisplay::Generic,
                tui,
                ".".into(),
            );
            tool.set_args_complete();
            tool.update_result(
                ToolResultView {
                    content: vec![pi_ai::ContentBlock::text("fn main() {\n    run();\n}")],
                    duration_ms: Some(15),
                    ..Default::default()
                },
                false,
            );
            component(tool)
        } else {
            let call = (i - 1) % 201;
            component(Fixed(Rc::new(vec![
                String::new(),
                format!("read src/{}/file-{i}.rs", call / batch),
                "fn main() { run(); }".into(),
            ])))
        };
        layout.chat.borrow_mut().add_child(row);
    }
    layout
}

fn frame(layout: &Layout, fullscreen: bool, width: usize, height: usize) {
    if fullscreen {
        black_box(render_layout_frame(&layout.root, width, height, Rc::new(|| {})));
    } else {
        let mut chunks = LineChunks::new();
        layout.document.borrow_mut().render_children_chunks(width, &mut chunks);
        black_box(chunks_len(&chunks).saturating_sub(height));
    }
}

pub(super) fn mouse(chat: &mut Container, width: i32) {
    let click = TuiMouseEvent {
        kind: TuiMouseEventType::Click,
        button: TuiMouseButton::Left,
        x: 1,
        y: 1,
        screen_x: 1,
        screen_y: 1,
        width,
        height: 24,
        shift: false,
        alt: false,
        ctrl: false,
        wheel_delta: None,
        click_count: Some(1),
    };
    black_box(chat.handle_mouse(&click));
}

pub(super) fn sample(mut run: impl FnMut()) -> u128 {
    let start = Instant::now();
    run();
    start.elapsed().as_nanos()
}

pub(super) fn report(name: &str, n: usize, batch: usize, mode: &str, w: usize, h: usize, mut times: [u128; 5]) {
    times.sort_unstable();
    println!("BENCH,{name},{n},{batch},{mode},{w},{h},{},{}", times[2], times[4]);
}

pub(super) fn matrix(mut variants: impl FnMut(&Layout, usize, usize) -> Vec<(&'static str, Layout)>) {
    let harness = Harness::new(80, 24, |_| Spacer::new(0));
    for n in [1000, 5000, 10000, 100000] {
        for batch in [1, 2, 20, 200] {
            let base = history(&harness.tui, n, batch);
            let mut layouts = variants(&base, n, batch);
            layouts.insert(0, ("off", base));
            for fullscreen in [false, true] {
                let mode = if fullscreen { "fullscreen" } else { "regular" };
                for w in [44, 80, 160] {
                    for h in [24, 50] {
                        for (_, layout) in &layouts {
                            frame(layout, fullscreen, w, h);
                        }
                        let mut times = vec![vec![0u128; layouts.len()]; 5];
                        for (run, samples) in times.iter_mut().enumerate() {
                            for step in 0..layouts.len() {
                                let i = (step + run) % layouts.len();
                                samples[i] = sample(|| frame(&layouts[i].1, fullscreen, w, h));
                            }
                        }
                        for (index, (name, _)) in layouts.iter().enumerate() {
                            report(name, n, batch, mode, w, h, std::array::from_fn(|run| times[run][index]));
                        }
                    }
                }
            }
            let mut chat = layouts[0].1.chat.borrow_mut();
            report("mouse-off", n, batch, "input", 160, 50, std::array::from_fn(|_| sample(|| mouse(&mut chat, 160))));
        }
    }
}
