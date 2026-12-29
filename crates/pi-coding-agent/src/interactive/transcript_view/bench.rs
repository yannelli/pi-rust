use pi_tui::{ComponentRef, Container, component};
use serde_json::json;
use std::rc::Rc;
use std::time::Instant;

use super::TranscriptView;
use super::bench_frames::{layout, matrix, mouse, report, sample};
use super::plan::Plan;
use super::requests::Requests;
use crate::interactive::layout::Layout;

fn projected(source: &Layout, n: usize, batch: usize, dense: bool) -> Layout {
    let layout = layout();
    layout.chat.borrow_mut().children.clone_from(&source.chat.borrow().children);
    let mut view = TranscriptView::default();
    view.model.sync(&layout.chat.borrow().children, true, false);
    if dense {
        for turn in &mut view.model.turns {
            let rows = &view.model.rows[turn.rows.clone()];
            let blocks = rows[1..]
                .chunks(batch)
                .map(|group| {
                    json!({
                        "id":format!("block:{}",group[0].id),
                        "from":group[0].id,"to":group.last().unwrap().id,
                        "lines":[format!("▸ {} calls",group.len())]
                    })
                })
                .collect::<Vec<_>>();
            let plan = Plan::parse("bench".into(), &json!(blocks), rows, rows.last().unwrap().id, false).unwrap();
            turn.set_plan(Some(plan), &mut view.model.plan_bytes);
        }
    }
    let splice =
        |view: &mut TranscriptView, from| view.projection.splice(&layout.rows, &view.model, &view.open, from, false);
    splice(&mut view, 0);
    if dense {
        let tail = view.model.turns.len() - 1;
        for (label, from) in [("splice", tail), ("rebuild", 0)] {
            report(label, n, batch, "structural", 80, 24, std::array::from_fn(|_| sample(|| splice(&mut view, from))));
        }
        layout.rows.current().borrow_mut().render_children_chunks(80, &mut vec![]);
        report(
            "mouse-on",
            n,
            batch,
            "input",
            80,
            24,
            std::array::from_fn(|_| sample(|| mouse(&mut layout.rows.current().borrow_mut(), 80))),
        );
        let mut builds = [0; 5];
        let mut total = 0;
        let mut calls = 0;
        for time in &mut builds {
            let now = Instant::now();
            let mut queue = Requests::default();
            queue.reset(&view.model, false, now);
            queue.viewport(&mut view.model, 80, None, now);
            queue.refresh(&mut view.model, None, false, now);
            total = 0;
            calls = 0;
            loop {
                let start = Instant::now();
                let Some((_, request)) = queue.request(&mut view.model, 1, false, now) else { break };
                if calls == 0 {
                    *time = start.elapsed().as_nanos();
                }
                total += serde_json::to_vec(&request).unwrap().len();
                calls += 1;
                queue.in_flight = false;
            }
        }
        report("batch", n, batch, "requests", 80, 24, builds);
        let retained = Rc::strong_count(&layout.chat.borrow().children[1]);
        println!("COUNTS,{n},{batch},{calls},{total},{retained}");
        let mut appended = [0; 5];
        for time in &mut appended {
            layout.chat.borrow_mut().add_child(component(Container::new()));
            *time = sample(|| {
                view.model.sync(&layout.chat.borrow().children, true, false);
            });
        }
        layout.chat.borrow_mut().children.truncate(n);
        report("append", n, batch, "structural", 80, 24, appended);
    }
    layout
}

#[test]
#[ignore = "release benchmark"]
fn transcript_view_bench() {
    matrix(|source, n, batch| {
        vec![("empty", projected(source, n, batch, false)), ("dense", projected(source, n, batch, true))]
    });
}

#[test]
fn fifty_rebuilds_release_every_row() {
    let layout = layout();
    let mut view = TranscriptView::default();
    let mut handles = Vec::new();
    for _ in 0..50 {
        let row: ComponentRef = component(Container::new());
        handles.push(Rc::downgrade(&row));
        layout.chat.borrow_mut().children = vec![row; 100];
        view.model.sync(&layout.chat.borrow().children, true, false);
        view.projection.splice(&layout.rows, &view.model, &view.open, 0, false);
        layout.rows.current().borrow_mut().render_children_chunks(80, &mut vec![]);
        layout.chat.borrow_mut().clear();
        layout.rows.clear();
        assert!(handles.iter().all(|weak| weak.strong_count() == 0));
    }
}
