use super::harness::{Options, local, start};
use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::settings::schema::TuiMode;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn region_gestures_are_bound_to_painted_lines() {
    local(async {
        let fixture = r#"export default function(pi) {
            let next = false, hits = 0;
            pi.registerCommand("replace-block", {handler(_, {ui}) {
                next = true;
                ui.refreshTranscript();
            }});
            pi.registerTranscriptView({
                async plan({turns}, {ui}) {
                    const plans={};
                    const replace=next;
                    if (replace) {
                        ui.setStatus("gesture","REPLACING");
                        await new Promise(resolve=>setTimeout(resolve,450));
                        ui.setStatus("gesture","REPLACED");
                    }
                    for (const {id,rows} of turns) {
                        const row=rows.find(r=>r.kind==="assistant" && r.text);
                        if (row) plans[id]=[{id:"item",from:row.id,to:row.id,lines:[replace?"SECOND LINK":"FIRST LINK"],
                            regions:[{line:0,from:0,to:10,action:replace?"new":"old"}]}];
                    }
                    return plans;
                },
                onAction(e,{ui}) {ui.notify([++hits,e.action,e.button,e.ctrl,e.alt,e.shift].join("/"));}
            });
        }"#;
        let ui = start(Options {
            files: vec![(".pi/extensions/regions.ts", fixture)],
            tui_mode: TuiMode::Fullscreen,
            responses: vec![FauxResponse::text("original")],
            ..Options::default()
        })
        .await;
        ui.submit("region").await;
        ui.wait_for("FIRST LINK").await;
        let (x, y) = ui.cell("FIRST LINK", 2);
        let sgr = |button: u8, x: usize, seq: &str| format!("\x1b[<{button};{};{}{seq}", x + 1, y + 1);
        ui.send(&sgr(2, x, "M")).await;
        ui.send(&sgr(34, x + 3, "M")).await;
        ui.send(&sgr(2, x + 3, "m")).await;
        ui.send(&sgr(1, x, "M")).await;
        ui.send(&sgr(1, x + 1, "m")).await;
        ui.send(&sgr(30, x, "M")).await;
        ui.send(&sgr(30, x, "m")).await;
        ui.wait_for("1/old/right/true/true/true").await;
        ui.send(&sgr(1, x, "M")).await;
        ui.send(&sgr(1, x, "m")).await;
        ui.wait_for("2/old/middle/false/false/false").await;
        ui.submit("/replace-block").await;
        ui.wait_for("REPLACING").await;
        ui.send(&sgr(0, x, "M")).await;
        ui.wait_for("REPLACED").await;
        assert!(ui.screen().contains("FIRST LINK"));
        ui.send(&sgr(0, x, "m")).await;
        ui.wait_for("3/old/left/false/false/false").await;
        ui.wait_for("SECOND LINK").await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn view_chain_routes_actions_and_refreshes_only_selected_turns() {
    use pi_tui::{OverlayAnchor, OverlayOptions, Text, component};
    local(async {
        let first = r#"export default function(pi) {
            let id,inspect=false;
            pi.registerCommand("first-only",{handler:(_, {ui})=>{inspect=true;ui.refreshTranscript([id]);}});
            pi.registerCommand("set-block",{handler:(args,{ui})=>{
                const [target,value]=args.split(" ");
                ui.setTranscriptBlock(target,JSON.parse(value));
            }});
            pi.registerTranscriptView({
                plan({turns},{ui}) {
                    if (inspect) {
                        inspect=false;
                        ui.setStatus("scope",turns.length===1 && turns[0].id===id?"FIRST ONLY":"WRONG TURNS");
                    }
                    for (const turn of turns) {
                        const row=turn.rows.find(r=>r.kind==="assistant" && r.text);
                        if (!row || turn.state!=="settled") continue;
                        id??=turn.id;
                        if (turn.id===id) return {[id]:[{id:"first",from:row.id,to:row.id,lines:["FIRST VIEW"],
                            regions:[{line:0,from:0,to:5,action:"inspect"}]}]};
                    }
                },
                onAction(e,{ui}){ui.setStatus("first","FIRST ACTION "+e.action);}
            });
        }"#;
        let second = r#"export default function(pi) {
            pi.registerTranscriptView({
                plan({turns}) {
                    const plans={};
                    for(const turn of turns) {
                        const row=turn.rows.find(r=>r.kind==="assistant" && r.text);
                        if(row && turn.state==="settled") plans[turn.id]=[{id:"second:"+turn.id,from:row.id,to:row.id,
                            lines:["SECOND VIEW"],regions:[{line:0,from:0,to:6,action:"inspect"}]}];
                    }
                    return plans;
                },
                onAction(e,{ui}){ui.setStatus("second","SECOND ACTION "+e.action);}
            });
        }"#;
        let ui = start(Options {
            files: vec![(".pi/extensions/a.ts", first), (".pi/extensions/b.ts", second)],
            tui_mode: TuiMode::Fullscreen,
            responses: vec![FauxResponse::text("answer one"), FauxResponse::text("answer two")],
            ..Options::default()
        })
        .await;
        ui.submit("first").await;
        ui.wait_for("FIRST VIEW").await;
        ui.submit("second").await;
        ui.wait_for("SECOND VIEW").await;
        ui.submit("/first-only").await;
        ui.wait_for("FIRST ONLY").await;
        let y = ui.cell("FIRST VIEW", 1).1;
        ui.mode.tui().show_overlay(
            component(Text::new("COVERED", 0, 0)),
            OverlayOptions {
                anchor: Some(OverlayAnchor::TopLeft),
                offset_y: Some(y as i32),
                non_capturing: true,
                ..Default::default()
            },
        );
        ui.wait_for("COVERED").await;
        ui.click("COVERED", 1).await;
        assert!(!ui.screen().contains("FIRST ACTION"));
        ui.mode.tui().hide_overlay();
        ui.wait_for("FIRST VIEW").await;
        ui.click("FIRST VIEW", 1).await;
        ui.wait_for("FIRST ACTION inspect").await;
        assert!(!ui.screen().contains("SECOND ACTION"));
        ui.click("SECOND VIEW", 1).await;
        ui.wait_for("SECOND ACTION inspect").await;
        ui.submit("/set-block all true").await;
        ui.wait_until("all open", |ui| ui.screen().contains("answer one") && ui.screen().contains("answer two")).await;
        ui.submit("/set-block first false").await;
        ui.wait_until("manual close", |ui| ui.screen().contains("FIRST VIEW") && ui.screen().contains("answer two"))
            .await;
        ui.submit("/set-block first null").await;
        ui.wait_until("back to override", |ui| ui.screen().contains("answer one")).await;
        ui.submit("/set-block all null").await;
        ui.wait_until("defaults", |ui| ui.screen().contains("FIRST VIEW") && ui.screen().contains("SECOND VIEW")).await;
    })
    .await;
}
