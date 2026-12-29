use super::facts::Facts;
use super::plan::Plan;
use super::requests::{MAX_BYTES, Requests};
use super::turns::Model;
use crate::interactive::components::{RenderOptions, UserMessageComponent};
use pi_tui::{ComponentRef, Container, Spacer, component};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn rows(n: usize) -> Vec<ComponentRef> {
    (0..n).map(|_| component(Container::new()) as ComponentRef).collect()
}

#[test]
fn segment_guards_and_epochs() {
    let mut children = rows(1);
    children.push(component(Spacer::new(1)));
    children.push(component(UserMessageComponent::new("prompt", &RenderOptions::default())));
    children.extend(rows(3));
    let mut model = Model::default();
    assert_eq!(model.sync(&children, true, true), Some(0));
    assert_eq!(model.turns.len(), 2);
    assert_eq!(model.turns[1].rows, 1..5);
    assert_eq!(model.start(1), 1);
    assert_eq!(model.sync(&children, false, true), None);
    assert_eq!(model.sync(&children, false, false), Some(1));
    let epoch = model.epoch;
    let user = json!([{"id":"bad","from":2,"to":3,"lines":["x"]}]);
    assert!(Plan::parse("v".into(), &user, &model.rows, 5, false).is_err());
    model.sync(&rows(6), false, false);
    assert_ne!(model.epoch, epoch);
    assert_eq!(model.turns.len(), 1);
}

#[test]
fn headers_share_a_target_until_the_plan_owner_changes() {
    use super::projection::{OpenState, Projection, TranscriptRows};
    use pi_tui::same_component;
    use std::rc::Rc;

    let chat = component(Container::new());
    chat.borrow_mut().children = rows(2);
    let rows = TranscriptRows::new(chat);
    let mut model = Model::default();
    model.sync(&rows.chat.borrow().children, true, false);
    let mut projection = Projection::default();
    let blocks = json!([
        {"id":"a", "from":1, "to":1, "lines":["A"]},
        {"id":"b", "from":2, "to":2, "lines":["B"]}
    ]);
    let mut apply = |owner: &str, blocks: &Value| {
        let plan = Plan::parse(owner.into(), blocks, &model.rows, 2, false).unwrap();
        model.turns[0].set_plan(Some(plan), &mut model.plan_bytes);
        projection.splice(&rows, &model, &OpenState::default(), 0, false);
    };
    apply("first", &json!([]));
    assert_eq!(Rc::strong_count(&rows.actions), 1);
    apply("first", &blocks);
    assert_eq!(Rc::strong_count(&rows.actions), 2, "one shared queue reference for both headers");
    let first = rows.current().borrow().children[0].clone();
    apply("first", &blocks);
    assert!(same_component(&first, &rows.current().borrow().children[0]));
    apply("second", &blocks);
    assert!(!same_component(&first, &rows.current().borrow().children[0]));
    drop(first);
    assert_eq!(Rc::strong_count(&rows.actions), 2);
    apply("second", &json!([]));
    assert_eq!(Rc::strong_count(&rows.actions), 1);
}

#[test]
fn limits_reject_bad_turn_plans() {
    let mut model = Model::default();
    let children = rows(5);
    model.sync(&children, true, false);
    let parse = |value: &Value| Plan::parse("v".into(), value, &model.rows, 5, false);
    let block = json!({"id":"g","from":1,"to":3,"lines":["g"]});
    for (key, value) in [
        ("id", json!("all")),
        ("id", json!("g".repeat(65))),
        ("lines", json!([])),
        ("lines", json!(["\u{1b}[0m"])),
        ("lines", json!(vec!["x"; 17])),
        ("lines", json!(["x".repeat(1025)])),
        ("indent", json!("123456789")),
        ("openLines", json!(vec!["x"; 17])),
        ("grow", json!(["tool"])),
        ("grow", json!(["other"])),
        ("regions", json!([{"line":1,"from":0,"to":1,"action":"a"}])),
        ("regions", json!([{"line":0,"from":1,"to":1025,"action":"a"}])),
        ("regions", json!(vec![json!({"line":0,"from":1,"to":2,"action":"x"}); 33])),
        ("from", json!(4)),
        ("to", json!(6)),
        ("from", json!("x")),
    ] {
        let mut bad = block.clone();
        bad[key] = value;
        assert!(parse(&json!([bad])).is_err(), "{key}");
    }
    assert!(parse(&json!([block, block])).is_err());
    assert!(parse(&json!(vec![block.clone(); 257])).is_err());
    assert!(parse(&json!([block,{"id":"h","from":3,"to":4,"lines":["x"]}])).is_err());
    let long: Vec<_> =
        (0..5).map(|id| json!({"id":id.to_string(),"from":1,"to":3,"lines":vec!["a".repeat(1024);16]})).collect();
    assert!(parse(&json!(long)).is_err());
}

#[test]
fn replay_prioritizes_visible_turns_and_caps_history() {
    let now = Instant::now();
    let user = component(UserMessageComponent::new("prompt", &RenderOptions::default()));
    let mut model = Model::default();
    model.sync(&vec![user as ComponentRef; 600], true, false);
    let mut requests = Requests::default();
    requests.reset(&model, false, now);
    requests.changed(&model, 0);
    requests.viewport(&mut model, 80, None, now);
    let mut count = 0;
    while let Some((batch, request)) = requests.request(&mut model, 1, false, now) {
        assert!(batch.turns.len() <= 64);
        assert!(serde_json::to_vec(&request).unwrap().len() <= MAX_BYTES);
        assert_eq!(batch.turns[0].index, 599 - count);
        assert!(requests.request(&mut model, 1, false, now).is_none());
        count += batch.turns.len();
        requests.in_flight = false;
    }
    assert_eq!(count, 512);
    requests.viewport(&mut model, 80, Some((2, 5)), now);
    let batch = requests.request(&mut model, 1, false, now).unwrap().0;
    assert_eq!(batch.turns.iter().map(|t| t.index).collect::<Vec<_>>(), [5, 4, 3, 2]);
}

#[test]
fn running_requests_are_throttled_and_clean_deltas_are_free() {
    for (n, delay) in [(1, 100), (501, 500)] {
        let now = Instant::now();
        let mut model = Model::default();
        let children = rows(n);
        model.sync(&children, true, true);
        let mut requests = Requests::default();
        requests.changed(&model, 0);
        requests.viewport(&mut model, 80, None, now);
        assert!(requests.request(&mut model, 1, false, now).is_some());
        requests.in_flight = false;
        for _ in 0..1000 {
            assert_eq!(model.sync(&children, false, true), None);
            assert!(requests.request(&mut model, 1, false, now).is_none());
        }
        model.turns[0].changed();
        requests.changed(&model, 0);
        assert!(requests.request(&mut model, 1, false, now + Duration::from_millis(delay - 1)).is_none());
        assert!(requests.request(&mut model, 1, false, now + Duration::from_millis(delay)).is_some());
        assert!(matches!(model.rows[0].facts, Facts::Other));
    }
}

#[test]
fn retained_plan_bytes_follow_replacement_eviction_and_removal() {
    let children: Vec<ComponentRef> = (0..3)
        .flat_map(|_| {
            [
                component(UserMessageComponent::new("prompt", &RenderOptions::default())) as ComponentRef,
                component(Container::new()) as ComponentRef,
            ]
        })
        .collect();
    let mut model = Model::default();
    model.sync(&children, true, false);
    for turn in &mut model.turns {
        let id = model.rows[turn.rows.end - 1].id;
        let block = json!([{"id":"g","from":id,"to":id,"lines":["one"]}]);
        let parse = || Plan::parse("v".into(), &block, &model.rows, id, false).unwrap();
        assert!(turn.set_plan(Some(parse()), &mut model.plan_bytes));
        assert!(!turn.set_plan(Some(parse()), &mut model.plan_bytes));
    }
    assert_eq!(model.plan_bytes, 12);
    assert_eq!(model.trim_plans(8), Some(0));
    assert!(model.turns[0].stale && model.turns[0].plan.is_none());
    assert_eq!(model.plan_bytes, 8);
    model.sync(&children[..5], false, false);
    assert_eq!(model.plan_bytes, 4);
    model.sync(&children[..2], false, false);
    assert_eq!(model.plan_bytes, 0);
}
