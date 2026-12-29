use super::harness::{Options, local, start};
use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::settings::schema::TuiMode;

const HEALTHY: &str = r#"export default function(pi) {
    pi.registerTranscriptView({
        plan({turns}) {
            const plans = {};
            for (const turn of turns) {
                const row = turn.rows.find(r=>r.kind === "assistant" && r.text);
                if (!row || turn.state !== "settled") continue;
                plans[turn.id] = [{id:"good", from:row.id, to:row.id, lines:["HEALTHY VIEW"],
                    regions:[{line:0,from:0,to:7,action:"inspect"}]}];
            }
            return plans;
        },
        onAction({action},{ui}) { ui.setStatus("owner", "HEALTHY " + action); }
    });
}"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_planner_does_not_block_typing_or_hide_another_answer() {
    local(async {
        let slow = r#"export default function(pi) {
            let waited = false;
            pi.registerTranscriptView({
                async plan({turns},{ui}) {
                    const turn = turns.find(t=>t.state === "settled" && t.rows.some(r=>r.kind === "assistant"));
                    if (!turn || waited) return;
                    waited = true;
                    ui.setStatus("wait","PLANNER STARTED");
                    await new Promise(resolve=>setTimeout(resolve,3000));
                    ui.setStatus("wait","PLANNER ENDED");
                    const row = turn.rows.find(r=>r.kind === "assistant");
                    return {[turn.id]:[{id:"late",from:row.id,to:row.id,lines:["LATE VIEW"]}]};
                }
            });
        }"#;
        let ui = start(Options {
            files: vec![(".pi/extensions/a.ts", HEALTHY), (".pi/extensions/b.ts", slow)],
            tui_mode: TuiMode::Fullscreen,
            responses: vec![FauxResponse::text("original row")],
            ..Options::default()
        })
        .await;
        ui.submit("first").await;
        ui.wait_for("PLANNER STARTED").await;
        ui.send("typed during planning").await;
        ui.wait_until("editor", |ui| ui.screen().contains("typed during planning")).await;
        assert!(ui.screen().contains("original row") && !ui.screen().contains("HEALTHY VIEW"), "{}", ui.screen());
        ui.wait_for("HEALTHY VIEW").await;
        ui.wait_for("PLANNER ENDED").await;
        assert!(!ui.history().contains("LATE VIEW"));
        ui.click("HEALTHY VIEW", 1).await;
        ui.wait_for("HEALTHY inspect").await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn three_bad_plans_disable_only_the_failing_view() {
    local(async {
        let failing = r#"export default function(pi) {
            let target, attempts = 0;
            pi.registerCommand("again", {handler:(_, {ui})=>ui.refreshTranscript([target])});
            pi.registerTranscriptView({
                plan({turns},{ui}) {
                    const turn = turns.find(t=>t.state === "settled" && t.rows.some(r=>r.kind === "assistant"));
                    if (!turn) return;
                    target=turn.id;
                    ui.setStatus("attempt" + ++attempts, "ATTEMPT " + attempts);
                    if (attempts===1) throw new Error("fail-first");
                    if (attempts===2) return { [target]:[{from:"x"}] };
                    return 0;
                }
            });
        }"#;
        let ui = start(Options {
            files: vec![(".pi/extensions/a.ts", failing), (".pi/extensions/b.ts", HEALTHY)],
            tui_mode: TuiMode::Fullscreen,
            responses: vec![FauxResponse::text("native row")],
            ..Options::default()
        })
        .await;
        ui.submit("first").await;
        ui.wait_for("fail-first").await;
        // The error row changes the turn and starts the second plan. A refresh before its
        // reply would make that failure stale, so only the third plan is requested.
        ui.wait_for("ATTEMPT 2").await;
        ui.submit("/again").await;
        ui.wait_for("ATTEMPT 3").await;
        let warning = format!(
            "Transcript view of {} turned off after 3 failed plans",
            ui.cwd().join(".pi").join("extensions").join("a.ts").display()
        );
        ui.wait_until("disabled planner warning", |ui| {
            ui.screen().split_whitespace().collect::<Vec<_>>().join(" ").contains(&warning)
        })
        .await;
        assert_eq!(ui.screen().matches("fail-first").count(), 1);
        assert_eq!(ui.screen().matches("Transcript view of").count(), 1);
        ui.wait_for("HEALTHY VIEW").await;
        ui.submit("/again").await;
        ui.settle(80).await;
        assert!(!ui.history().contains("ATTEMPT 4"));
        ui.click("HEALTHY VIEW", 1).await;
        ui.wait_for("HEALTHY inspect").await;
    })
    .await;
}
