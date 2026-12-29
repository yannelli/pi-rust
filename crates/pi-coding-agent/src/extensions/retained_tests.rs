use pi_tui::Component;
use serde_json::{Value, json};

use super::session_entries_tests::start_with;
use super::{ExtensionRunner, ToolRenderRequest};

async fn counts(runner: &ExtensionRunner) -> Value {
    runner.call_json("retainedCounts", vec![]).await.unwrap()
}

async fn release_and_assert_empty(runner: &ExtensionRunner, keys: &[impl serde::Serialize]) {
    let release = runner.release_tool_renders(keys).expect("release batch scheduled");
    release.await.expect("release task completed").expect("JavaScript released the batch");
    assert_eq!(counts(runner).await["toolRenderStates"], 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn renderer_state_is_per_row_and_released_in_batches() {
    let root = tempfile::tempdir().unwrap();
    let source = r#"export default function(pi) {
        pi.registerToolRenderer(() => ({
            renderCall(_, theme, ctx) {
                if ("renderKey" in ctx) throw Error("internal render key");
                ctx.state.n = (ctx.state.n ?? 0) + 1;
                return { render: () => [String(ctx.state.n)] };
            }
        }));
    }"#;
    let (runner, _session) = start_with(root.path(), "faux-render-keys", source).await;
    let draw = |render_key| {
        let request = ToolRenderRequest { render_key, tool_call_id: "same".into(), ..Default::default() };
        runner.render_tool_call("read", &request).unwrap().render(80)
    };
    let keys = (1..=200).collect::<Vec<_>>();
    for key in &keys {
        assert_eq!(draw(*key), ["1"]);
    }
    assert_eq!(draw(1), ["2"]);
    assert_eq!(counts(&runner).await["toolRenderStates"], 200);
    release_and_assert_empty(&runner, &keys).await;

    assert_eq!(draw(0), ["1"]);
    assert_eq!(draw(0), ["2"]);
    assert_eq!(counts(&runner).await["toolRenderStates"], 1);
    release_and_assert_empty(&runner, &["same"]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replaced_factories_and_rejected_callbacks_are_released() {
    let root = tempfile::tempdir().unwrap();
    let source = r#"export default function(pi) {
        pi.registerCommand("replace", {handler: async (_, {ui}) => {
            for (let i=0; i<1000; i++) ui.setWidget("slot", () => ({render:()=>[String(i)]}));
            ui.setWidget("slot", undefined);
            try {
                await ui.custom(() => ({}), {onHandle(){}, overlayOptions(){throw Error("test");}});
            } catch {}
        }});
    }"#;
    let (runner, session) = start_with(root.path(), "faux-replaced", source).await;
    let before = counts(&runner).await;
    session.prompt("/replace", vec![]).await.unwrap();
    assert_eq!(counts(&runner).await, before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_component_skips_repeated_paints_but_recovers_after_resize() {
    let root = tempfile::tempdir().unwrap();
    let source = r#"export default function(pi) {
        pi.registerToolRenderer(()=>({
            renderCall() {
                let calls=0;
                return {render(){
                    calls++;
                    if (calls===1) return new Promise(resolve=>setTimeout(()=>resolve(["late"]),500));
                    if (calls===3) throw Error("temporary");
                    return [String(calls)];
                }};
            }
        }));
    }"#;
    let (runner, _session) = start_with(root.path(), "faux-slow-paint", source).await;
    let mut row = runner.render_tool_call("read", &ToolRenderRequest::default()).unwrap();
    assert!(row.render_within(80, std::time::Duration::from_millis(25)).is_empty());
    for _ in 0..10 {
        assert!(row.render(80).is_empty());
    }
    assert_eq!(row.render(70), ["2"]);
    assert!(row.render(70).is_empty());
    assert_eq!(row.render(70), ["4"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn handled_input_and_clicks_repaint_after_a_slow_paint() {
    let root = tempfile::tempdir().unwrap();
    let source = r#"export default function(pi) {
        pi.registerToolRenderer(()=>({
            renderCall() {
                let slow=true, log="idle";
                return {
                    render(){
                        if (!slow) return [log];
                        slow=false;
                        return new Promise(resolve=>setTimeout(()=>resolve(["late"]),500));
                    },
                    handleInput(data){ log=data; },
                    handleMouse(event){ log=event.type; return {handled:true}; },
                };
            }
        }));
    }"#;
    let (runner, _session) = start_with(root.path(), "faux-slow-events", source).await;
    let slow_row = || {
        let mut row = runner.render_tool_call("read", &ToolRenderRequest::default()).unwrap();
        assert!(row.render_within(80, std::time::Duration::from_millis(25)).is_empty());
        assert!(row.render(80).is_empty());
        row
    };
    let mut typed = slow_row();
    typed.handle_input("a");
    assert_eq!(typed.render(80), ["a"]);

    let mut clicked = slow_row();
    let click = pi_tui::TuiMouseEvent {
        kind: pi_tui::TuiMouseEventType::Click,
        button: pi_tui::TuiMouseButton::Left,
        x: 0,
        y: 0,
        screen_x: 0,
        screen_y: 0,
        width: 80,
        height: 1,
        shift: false,
        alt: false,
        ctrl: false,
        wheel_delta: None,
        click_count: Some(1),
    };
    assert!(clicked.handle_mouse(&click).is_some());
    assert_eq!(clicked.render(80), ["click"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn transcript_views_plan_from_separate_requests() {
    let root = tempfile::tempdir().unwrap();
    let source = r#"export default function(pi) {
        pi.registerTranscriptView({plan(request) {
            const turn = request.turns.pop();
            turn.rows.reverse();
            return {[turn.id]: []};
        }});
        pi.registerTranscriptView({plan({turns: [turn]}) {
            const row = turn.rows[0].id;
            return {[turn.id]: [{id: "rows", from: row, to: row, lines: [String(turn.rows.length)]}]};
        }});
    }"#;
    let (runner, _session) = start_with(root.path(), "faux-view-requests", source).await;
    let rows = json!([{"id": 1, "kind": "user"}, {"id": 2, "kind": "other"}]);
    let request =
        json!({"width": 80, "thinkingHidden": false, "turns": [{"id": "1.0", "state": "settled", "rows": rows}]});
    let reply = runner.call_json("planTranscript", vec![request, json!([])]).await.unwrap();
    let answers = reply["answers"].as_array().unwrap();
    assert_eq!(answers[0]["plans"], json!({"1.0": []}), "{reply}");
    let block = &answers[1]["plans"]["1.0"][0];
    assert_eq!((&block["from"], &block["lines"]), (&json!(1), &json!(["2"])), "{reply}");
}
