//! Rebuilds while a plan is outstanding. The same stable block id must not accept a late answer.
use super::harness::{Options, local, start};
use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::settings::schema::TuiMode;
use serde_json::json;

const EPOCHS: &str = r#"export default function(pi) {
    let delay = false;
    pi.registerCommand("open-latest",{handler:(_, {ui})=>ui.setTranscriptBlock("last",true)});
    pi.registerCommand("pause-view",{handler:(_, {ui})=>{
        delay = true;
        ui.refreshTranscript();
    }});
    pi.on("session_before_compact",(_,ctx)=>{
        const kept = ctx.sessionManager.getBranch().findLast(e=>e.type==="message" && e.message.role==="user");
        return {compaction:{summary:"saved summary",firstKeptEntryId:kept.id,tokensBefore:900}};
    });
    pi.registerTranscriptView({async plan({turns},{ui}) {
        const paused=delay;
        delay=false;
        if (paused) {
            ui.setStatus("wait","DELAYED PLAN");
            await new Promise(resolve=>setTimeout(resolve,800));
            ui.setStatus("wait","FINISHED PLAN");
        }
        const plans={};
        for (const turn of turns) {
            const row=turn.rows.find(r=>r.kind==="assistant" && r.text);
            if (!row || turn.state!=="settled") continue;
            const label=paused?"STALE GROUP":row.entryId?"REPLAY GROUP":"LIVE GROUP";
            plans[turn.id]=[{id:"stamp:"+row.timestamp,from:row.id,to:row.id,lines:[label],openLines:[label+" OPEN"]}];
        }
        return plans;
    }});
}"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rebuilds_discard_pending_replies_and_keep_expansion_on_compaction() {
    for command in ["/clear", "/new", "/reload", "/tree", "/compact"] {
        local(async {
            let ui = start(Options {
                files: vec![(".pi/extensions/epochs.ts", EPOCHS)],
                settings: json!({"compaction":{"keepRecentTokens":6},"branchSummary":{"skipPrompt":true}}),
                tui_mode: TuiMode::Fullscreen,
                responses: vec![FauxResponse::text("first answer"), FauxResponse::text("second answer")],
                ..Options::default()
            })
            .await;
            ui.submit("first question").await;
            ui.wait_for("LIVE GROUP").await;
            ui.submit("second question").await;
            ui.wait_until("second group", |ui| ui.screen().matches("LIVE GROUP").count() == 2).await;
            ui.wait_until("idle", |ui| ui.session().is_idle()).await;
            if command == "/compact" {
                ui.submit("/open-latest").await;
                ui.wait_for("second answer").await;
            }
            let session = ui.session().session_id();
            ui.submit("/pause-view").await;
            ui.wait_for("DELAYED PLAN").await;
            ui.submit(command).await;
            match command {
                "/clear" => ui.wait_until("clear", |ui| !ui.screen().contains("first question")).await,
                "/new" => ui.wait_until("fresh session", |ui| ui.session().session_id() != session).await,
                "/tree" => {
                    ui.wait_for("Session Tree").await;
                    ui.send("\x1b[A").await;
                    ui.send("\r").await;
                    ui.wait_for("Navigated to selected point").await;
                    ui.wait_for("REPLAY GROUP").await;
                }
                "/compact" => {
                    ui.wait_for("REPLAY GROUP OPEN").await;
                    assert!(ui.screen().contains("second answer"));
                }
                "/reload" => ui.wait_for("REPLAY GROUP").await,
                _ => unreachable!(),
            }
            if matches!(command, "/clear" | "/tree" | "/compact") {
                ui.wait_for("FINISHED PLAN").await;
            }
            assert!(!ui.screen().contains("STALE GROUP"), "{command}: {}", ui.screen());
        })
        .await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_thousand_faux_deltas_do_not_replan_text() {
    local(async {
        let extension = r#"export default function(pi) {
            let requests = 0;
            pi.registerTranscriptView({plan({turns},{ui}) {
                const turn=turns.find(t=>t.rows.some(r=>r.kind==="assistant" && r.text));
                if (!turn) return;
                if (turn.rows.some(r=>r.streaming)) requests++;
                if (turn.state==="settled") ui.setStatus("calls", "PLANS " + requests);
            }});
        }"#;
        let ui = start(Options {
            files: vec![(".pi/extensions/deltas.ts", extension)],
            responses: vec![FauxResponse::text("abcdefg ".repeat(1000))],
            ..Options::default()
        })
        .await;
        ui.submit("stream").await;
        ui.wait_for("PLANS ").await;
        let screen = ui.screen();
        let requests =
            screen.split_once("PLANS ").unwrap().1.split_whitespace().next().unwrap().parse::<usize>().unwrap();
        assert!(requests <= 1, "{screen}");
    })
    .await;
}
