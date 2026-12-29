use super::*;

#[test]
fn shared_text_keeps_distinct_click_targets_and_releases_the_last_frame() {
    let chat = component(Container::new());
    chat.borrow_mut().children = vec![probe("A", 1), probe("B", 1), probe("C", 1)];
    let rows = TranscriptRows::new(chat);
    let view = build(
        &rows,
        json!([
            {"id":"left", "from":1, "to":1, "lines":["same"],
             "regions":[{"line":0, "from":0, "to":2, "action":"copy"}]},
            {"id":"other", "from":2, "to":2, "lines":["different"]},
            {"id":"right", "from":3, "to":3, "lines":["same"],
             "regions":[{"line":0, "from":2, "to":4, "action":"inspect"}]}
        ]),
    );
    let paint = |width| {
        let mut chunks = Vec::new();
        rows.current().borrow_mut().render_children_flat(width, &mut chunks);
        chunks
    };
    let previous = paint(20);
    assert!(Rc::ptr_eq(&previous[0], &previous[2]));
    assert!(!Rc::ptr_eq(&previous[0], &previous[1]));
    assert_eq!(previous[1].as_slice(), ["different"]);
    assert_eq!(Rc::strong_count(&previous[0]), 3, "one shared source and two painted rows");
    assert_eq!(Rc::strong_count(&previous[1]), 2, "the unique label has no extra copy");
    for (x, y, id, action) in [(1, 0, "left", "copy"), (3, 2, "right", "inspect"), (1, 2, "right", "toggle")] {
        rows.current().borrow_mut().handle_mouse(&event(x, y));
        let click = rows.actions.borrow_mut().pop().unwrap();
        assert_eq!((click.block.id.as_str(), click.action.as_str()), (id, action));
    }

    let narrow = paint(2);
    assert_eq!(pi_tui::strip_terminal_sequences(&narrow[1][0]), "di");
    assert!(Rc::ptr_eq(&narrow[0], &paint(2)[0]));
    rows.current().borrow_mut().invalidate();
    let next = paint(20);
    assert_eq!(previous, next);
    assert!(!Rc::ptr_eq(&previous[0], &next[0]));
    assert!(Rc::ptr_eq(&next[0], &next[2]));
    let retained = Rc::downgrade(&next[0]);
    drop(view);
    rows.clear();
    drop(next);
    assert!(retained.upgrade().is_none());
}

#[test]
fn adjacent_headers_reuse_chunks_and_route_painted_clicks() {
    use crate::interactive::components::fullscreen_chat::FullscreenChat;

    let layout = super::super::bench_frames::layout();
    let middle = probe("B", 3);
    layout.chat.borrow_mut().children = vec![probe("A", 1), middle.clone(), probe("C", 1)];
    let rows = &layout.rows;
    let mut view = build(
        rows,
        json!([
            {"id":"a","from":1,"to":1,"lines":["first"]},
            {"id":"b","from":2,"to":2,"lines":["second","inspect"],
             "regions":[{"line":1,"from":1,"to":4,"action":"details"}]},
            {"id":"c","from":3,"to":3,"lines":["last"]}
        ]),
    );
    let regular = |width| {
        let mut out = Vec::new();
        rows.render_regular(width, &mut out);
        out
    };
    let mut fullscreen = FullscreenChat::new(rows.clone(), layout.transcript.clone());
    let previous = regular(20);
    assert_eq!(Rc::strong_count(&previous[1]), 3, "plan, run and frame share one chunk");
    let mut warm = Vec::new();
    fullscreen.render_chunks(20, &mut warm);
    assert_eq!(warm.len(), 3);
    assert!(previous.iter().zip(&warm).all(|(old, new)| Rc::ptr_eq(old, new)));
    assert_eq!(warm[1].as_slice(), ["second", "inspect"]);
    let press = TuiMouseEvent { kind: TuiMouseEventType::Press, button: TuiMouseButton::Middle, ..event(2, 2) };
    assert!(fullscreen.handle_mouse(&press).is_some());
    assert!(rows.actions.borrow().is_empty());
    fullscreen.handle_mouse(&TuiMouseEvent { kind: TuiMouseEventType::Click, ..press });
    let click = rows.actions.borrow_mut().pop().unwrap();
    assert_eq!(
        (click.block.id.as_str(), click.action.as_str(), click.event.y, click.event.height),
        ("b", "details", 1, 2)
    );
    drop(click);

    for width in [0, 3, 20, usize::MAX] {
        let clipped = regular(width);
        assert_eq!(clipped[1][1], pi_tui::utils::truncate_to_width_with("inspect", width, "", false));
        assert!(Rc::ptr_eq(&clipped[1], &regular(width)[1]));
    }
    fullscreen.invalidate();
    let next = regular(20);
    assert_eq!(previous, next);
    assert!(!Rc::ptr_eq(&previous[1], &next[1]));
    let retained = Rc::downgrade(&next[1]);
    drop(next);
    view.set("b", &json!(true));
    view.projection.splice(rows, &view.model, &view.open, 0, false);
    fullscreen.handle_mouse(&event(2, 2));
    assert_eq!(rows.actions.borrow_mut().pop().unwrap().action, "details");
    assert!(middle.borrow().clicks.is_empty());
    assert_eq!(fullscreen.render(20), ["first", "B0", "B1", "B2", "last"]);
    fullscreen.handle_mouse(&event(2, 2));
    assert_eq!(middle.borrow().clicks, [(2, 1)]);
    drop(view);
    rows.clear();
    assert!(retained.upgrade().is_none());
}

#[test]
fn warm_header_runs_paint_without_borrowing_the_rows() {
    use crate::interactive::components::fullscreen_chat::FullscreenChat;

    let layout = super::super::bench_frames::layout();
    layout.chat.borrow_mut().children = vec![probe("A", 1), probe("B", 1), probe("C", 1)];
    let rows = &layout.rows;
    let _view = build(
        rows,
        json!([
            {"id":"a","from":1,"to":1,"lines":["one","two"]},
            {"id":"b","from":2,"to":2,"lines":["three","four","five"]},
            {"id":"c","from":3,"to":3,"lines":["six"]}
        ]),
    );
    let mut fullscreen = FullscreenChat::new(rows.clone(), layout.transcript.clone());
    let headers = rows.current().borrow().children.clone();
    for width in [0, 3, usize::MAX, 20] {
        let mut initial = Vec::new();
        rows.render_regular(width, &mut initial);
        let _held: Vec<_> = headers.iter().map(|row| row.borrow_mut()).collect();
        let mut regular = Vec::new();
        rows.render_regular(width, &mut regular);
        let mut full = Vec::new();
        fullscreen.render_chunks(width, &mut full);
        for frame in [&regular, &full] {
            assert_eq!(frame.len(), 3);
            assert!(frame.iter().zip(&initial).all(|(chunk, source)| Rc::ptr_eq(chunk, source)));
        }
    }
    fullscreen.handle_mouse(&event(0, 5));
    let click = rows.actions.borrow_mut().pop().unwrap();
    assert_eq!((click.block.id.as_str(), click.event.height), ("c", 1));
}

#[test]
fn replacing_a_tail_plan_only_discards_its_header_run() {
    use crate::interactive::components::{RenderOptions, UserMessageComponent};

    let chat = component(Container::new());
    chat.borrow_mut().children = vec![
        probe("A", 1),
        probe("B", 1),
        component(UserMessageComponent::new("next", &RenderOptions::default())),
        probe("C", 1),
        probe("D", 1),
    ];
    let rows = TranscriptRows::new(chat);
    let mut view = build(
        &rows,
        json!([
            {"id":"a","from":1,"to":1,"lines":["first"]},
            {"id":"b","from":2,"to":2,"lines":["second"]}
        ]),
    );
    let mut replace = |label: &str| {
        let blocks = json!([
            {"id":"c","from":4,"to":4,"lines":["third"]},
            {"id":"d","from":5,"to":5,"lines":[label]}
        ]);
        let plan = Plan::parse("fixture".into(), &blocks, &view.model.rows[2..], 5, false).unwrap();
        view.model.turns[1].set_plan(Some(plan), &mut view.model.plan_bytes);
        view.projection.splice(&rows, &view.model, &view.open, 1, false);
    };
    replace("before");
    let mut before = Vec::new();
    rows.render_regular(40, &mut before);
    let old = Rc::downgrade(before.last().unwrap());
    assert_eq!(before.last().unwrap().as_slice(), ["before"]);
    replace("after");
    assert_eq!(Rc::strong_count(&before[0]), 3, "prefix run is still cached");
    let mut after = Vec::new();
    rows.render_regular(40, &mut after);
    assert!(Rc::ptr_eq(&before[0], &after[0]));
    assert_eq!(after.last().unwrap().as_slice(), ["after"]);
    drop(before);
    assert!(old.upgrade().is_none());
}

#[test]
fn splitting_and_rejoining_headers_preserves_the_visible_line() {
    use pi_tui::ScrollViewScrollToOptions;
    use pi_tui::layout::{get_scroll_view_box, render_layout_frame};

    let layout = super::super::bench_frames::layout();
    layout.chat.borrow_mut().children =
        vec![probe("A", 6), probe("B", 1), probe("C", 1), probe("D", 1), probe("tail", 40)];
    let mut view = build(
        &layout.rows,
        json!([
            {"id":"a","from":1,"to":1,"lines":["first"]},
            {"id":"b","from":2,"to":2,"lines":["second","more"]},
            {"id":"c","from":3,"to":3,"lines":["third","keep","here"]},
            {"id":"d","from":4,"to":4,"lines":["last"]}
        ]),
    );
    let render = || {
        let frame = render_layout_frame(&layout.root, 80, 10, Rc::new(|| {}));
        let lines = get_scroll_view_box(&frame, &layout.transcript).unwrap().scroll_content_lines.clone().unwrap();
        lines[layout.transcript.scroll_top()].clone()
    };
    render();
    layout.transcript.scroll_to(4, ScrollViewScrollToOptions { disable_follow: true });
    assert_eq!(render(), "keep");
    assert_eq!(layout.rows.first_visible.get(), Some((2, 1)));
    for (open, top) in [(true, 9), (false, 4)] {
        view.set("a", &json!(open));
        view.projection.splice(&layout.rows, &view.model, &view.open, 0, true);
        assert_eq!(render(), "keep");
        assert_eq!(layout.transcript.scroll_top(), top);
        assert_eq!(render(), "keep");
        assert_eq!(layout.rows.first_visible.get(), Some((2, 1)));
        assert!(!layout.transcript.is_following_end());
    }
}
