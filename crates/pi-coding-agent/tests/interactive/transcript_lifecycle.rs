use super::harness::{Options, local, resume, start};
use pi_ai::ContentBlock;
use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::settings::schema::TuiMode;
use serde_json::json;

const GROUPS: &str = include_str!("../../../../docs/extensions/examples/tool-groups.js");

fn steps(tui_mode: TuiMode) -> Options {
    let mut responses = Vec::new();
    for name in ["a.txt", "b.txt", "c.txt"] {
        let mut response = FauxResponse::tool_call(name, "read", json!({"path":name}));
        if let FauxResponse::Message { content, .. } = &mut response {
            content.insert(
                0,
                ContentBlock::Thinking {
                    thinking: format!("inspect {name}"),
                    thinking_signature: None,
                    redacted: false,
                },
            );
        }
        responses.push(response);
    }
    responses.push(FauxResponse::text("final response"));
    Options {
        files: vec![(".pi/extensions/groups.js", GROUPS), ("a.txt", "alpha"), ("b.txt", "bravo"), ("c.txt", "charlie")],
        tui_mode,
        responses,
        ..Options::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nested_tool_groups_keep_the_answer_and_switch_modes() {
    local(async {
        let ui = start(steps(TuiMode::Fullscreen)).await;
        ui.terminal.borrow_mut().resize(100, 55);
        ui.submit("read three").await;
        ui.wait_for("▸ 3 steps · 3 tools").await;
        assert!(ui.screen().contains("final response"));
        ui.click("▸ 3 steps", 0).await;
        ui.wait_for("▸ 3 calls").await;
        ui.click("▸ 3 calls", 0).await;
        ui.wait_for("▾ 3 calls").await;
        let screen = ui.screen();
        let locations = ["read a.txt", "read b.txt", "read c.txt"]
            .map(|name| screen.find(name).unwrap_or_else(|| panic!("{screen}")));
        assert!(locations[0] < locations[1] && locations[1] < locations[2]);
        assert!(screen.lines().any(|line| line.contains('│') && line.contains("read b.txt")));
        ui.click("▾ 3 calls", 0).await;
        ui.wait_until("closed", |ui| ui.screen().contains("▸ 3 calls") && !ui.screen().contains("read b.txt")).await;
        ui.switch_screen().await;
        ui.wait_until("regular state", |ui| ui.screen().contains("▾ 3 steps") && ui.screen().contains("▸ 3 calls"))
            .await;
        ui.switch_screen().await;
        ui.wait_until("fullscreen state", |ui| ui.screen().contains("▾ 3 steps") && ui.screen().contains("▸ 3 calls"))
            .await;
        ui.click("▾ 3 steps", 0).await;
        ui.wait_until("folded", |ui| !ui.screen().contains("3 calls") && ui.screen().contains("final response")).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settled_groups_and_durations_survive_resume() {
    local(async {
        let facts = r#"export default function(pi) {
            pi.registerTranscriptView({plan({turns},{ui}) {
                for(const turn of turns) {
                    const tools=turn.rows.filter(row=>row.kind==="tool");
                    if (turn.state!=="settled" || tools.length!==3) continue;
                    const ids=tools.every(row=>row.entryId)?"REPLAY":tools.every(row=>!row.entryId)?"LIVE":"MIXED";
                    const times=tools.map(row=>row.durationMs??"missing").join("/");
                    ui.setStatus("facts",ids+" MS "+times);
                }
            }});
        }"#;
        let mut options = steps(TuiMode::Regular);
        options.files.push((".pi/extensions/facts.ts", facts));
        let ui = start(options).await;
        ui.terminal.borrow_mut().clear_writes();
        ui.submit("read three").await;
        ui.wait_for("▸ 3 steps · 3 tools").await;
        ui.wait_for("LIVE MS ").await;
        let screen = ui.screen();
        let times = screen.split_once("LIVE MS ").unwrap().1.split_whitespace().next().unwrap();
        assert!(!times.contains("missing"), "{screen}");
        let header = screen.lines().find(|line| line.contains("▸ 3 steps")).unwrap().trim();
        assert!(!ui.writes().contains("\x1b[?1002h"));
        assert!(ui.writes().matches("\x1b[3J").count() <= 1);
        let file = ui.session().session_file().unwrap();
        ui.send("\x04").await;
        ui.wait_until("quit", |ui| ui.mode.is_exited()).await;
        let mut options = steps(TuiMode::Regular);
        options.files.push((".pi/extensions/facts.ts", facts));
        let resumed = resume(options, &file).await;
        resumed.wait_for(header).await;
        resumed.wait_for(&format!("REPLAY MS {times}")).await;
        assert!(resumed.writes().matches("\x1b[3J").count() <= 1);
        resumed.send("\x0f").await;
        resumed.wait_for("bravo").await;
        resumed.send("\x0f").await;
        resumed.wait_until("defaults", |ui| ui.screen().contains(header)).await;
        resumed.send("\x1b[103;6u").await;
        resumed.wait_until("shortcut", |ui| ui.screen().contains("▸ 3 calls")).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn editor_bridge_forwards_projected_rows_to_their_native_index() {
    local(async {
        let extension = r#"import { CustomEditor } from "@earendil-works/pi-coding-agent";
        export default function(pi){
            pi.on("session_start",(_,ctx)=>ctx.ui.setEditorComponent((tui,...args)=>{
                const chat=tui.children[0].children[2];
                const render=chat.render.bind(chat);
                chat.render=width=>[...render(width),"DECORATED"];
                return new CustomEditor(tui,...args);
            }));
            pi.registerTranscriptView({plan({turns}){
                const plans={};
                for (const turn of turns) {
                    const row=turn.rows.find(row=>row.kind==="assistant" && row.text);
                    if (row) plans[turn.id]=[{id:"fold",from:row.id,to:row.id,lines:["REVEAL"]}];
                }
                return plans;
            }});
        }"#;
        let ui = start(Options {
            files: vec![(".pi/extensions/decorate.ts", extension)],
            tui_mode: TuiMode::Fullscreen,
            responses: vec![FauxResponse::text("visible after toggle")],
            ..Options::default()
        })
        .await;
        ui.submit("editor").await;
        ui.wait_for("REVEAL").await;
        assert!(ui.screen().contains("DECORATED"));
        ui.click("REVEAL", 0).await;
        ui.wait_until("original", |ui| {
            ui.screen().contains("visible after toggle") && ui.screen().contains("DECORATED")
        })
        .await;
    })
    .await;
}
