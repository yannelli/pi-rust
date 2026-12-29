//! Real terminal input against a folded pair followed by an independent tool row.
use super::harness::{Options, local, start};
use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::settings::schema::TuiMode;
use serde_json::json;

const GROUP: &str = r#"export default function(pi) {
    pi.registerTool({
        name:"probe", label:"Probe", description:"Probe", parameters:{type:"object",properties:{}},
        execute:async()=>({content:[{type:"text",text:"ok"}]}),
        renderCall:()=>({render:()=>["PROBE TITLE"]}),
        renderResult:(_,options)=>({render:()=>[options.expanded ? "PROBE OPEN" : "PROBE CLOSED"]}),
    });
    const off = pi.registerTranscriptView({
        plan({turns}) {
            const plans={};
            for (const turn of turns) {
                const reads=turn.rows.filter(row=>row.toolName==="read");
                const first=turn.rows.find(row=>row.kind==="assistant" && !row.text && row.toolCalls);
                if (reads.length!==2 || !first) continue;
                plans[turn.id]=[{id:"pair", from:first.id, to:reads[1].id, lines:["GROUP 2 reads  [info]"],openLines:["OPEN GROUP"],indent:"│ ",
                    regions:[{line:0,from:15,to:21,action:"info"}]}];
            }
            return plans;
        },
        onAction(e,ctx){ctx.ui.notify([e.blockId,e.action,e.button,e.line,e.col].join(":"))}
    });
    pi.registerCommand("unfold",{handler:()=>off()});
    pi.registerShortcut("ctrl+shift+g",{handler:ctx=>ctx.ui.setTranscriptBlock("last","toggle")});
}"#;

fn pair(mode: TuiMode) -> Options {
    Options {
        files: vec![(".pi/extensions/group.ts", GROUP), ("a.txt", "FIRST READ"), ("b.txt", "SECOND READ")],
        tui_mode: mode,
        responses: vec![
            FauxResponse::tool_calls(&[
                ("a", "read", json!({"path":"a.txt"})),
                ("b", "read", json!({"path":"b.txt"})),
                ("c", "probe", json!({})),
            ]),
            FauxResponse::text("final answer"),
        ],
        ..Options::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fullscreen_routes_clicks_below_a_fold_and_after_fallback() {
    local(async {
        let ui = start(pair(TuiMode::Fullscreen)).await;
        ui.submit("run all").await;
        ui.wait_for("final answer").await;
        ui.wait_until("folded pair", |ui| {
            ui.screen().contains("GROUP 2 reads") && ui.screen().contains("PROBE CLOSED")
        })
        .await;
        ui.click("PROBE TITLE", 2).await;
        ui.wait_for("PROBE OPEN").await;
        assert!(ui.screen().contains("GROUP 2 reads") && !ui.screen().contains("FIRST READ"), "{}", ui.screen());
        ui.click("GROUP 2 reads", 16).await;
        ui.wait_for("pair:info:left:0:16").await;
        let header_y = ui.cell("GROUP 2 reads", 0).1;
        ui.click("GROUP 2 reads", 0).await;
        ui.wait_until("read order", |ui| {
            let screen = ui.screen();
            matches!((screen.find("read a.txt"),screen.find("read b.txt")),(Some(a),Some(b)) if a<b)
        })
        .await;
        assert_eq!(header_y, ui.cell("OPEN GROUP", 1).1);
        assert!(!ui.screen().contains("FIRST READ"));
        ui.click("OPEN GROUP", 1).await;
        ui.wait_until("closed", |ui| ui.screen().contains("GROUP 2 reads")).await;
        ui.submit("/unfold").await;
        ui.wait_until("removed", |ui| ui.screen().contains("read b.txt") && !ui.screen().contains("GROUP 2 reads"))
            .await;
        ui.send("\x1b[1;5F").await;
        ui.wait_until("independent tool", |ui| ui.screen().contains("PROBE OPEN")).await;
        ui.click("PROBE TITLE", 2).await;
        ui.wait_until("native hit map", |ui| ui.screen().contains("PROBE CLOSED")).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn regular_mode_expands_all_and_supports_an_extension_shortcut() {
    local(async {
        let ui = start(pair(TuiMode::Regular)).await;
        ui.submit("run all").await;
        ui.wait_for("final answer").await;
        ui.wait_until("group", |ui| ui.screen().contains("GROUP 2 reads")).await;
        assert!(!ui.writes().contains("\x1b[?1002h"));
        ui.send("\x0f").await;
        ui.wait_until("expanded", |ui| ui.screen().contains("FIRST READ") && ui.screen().contains("PROBE OPEN")).await;
        ui.send("\x0f").await;
        ui.wait_until("defaults", |ui| ui.screen().contains("GROUP 2 reads") && !ui.screen().contains("FIRST READ"))
            .await;
        ui.send("\x1b[103;6u").await;
        ui.wait_until("shortcut", |ui| ui.screen().contains("OPEN GROUP")).await;
    })
    .await;
}

fn native_options(mode: TuiMode, behavior: &str) -> Options {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native/fixture.mjs");
    let package = json!({"name":"view-fixture","pi":{"native":[{
        "command":env!("CARGO_BIN_EXE_pi"),"args":[fixture],"env":{"PI_JS_FORK":"1","NATIVE_TRANSCRIPT":behavior}
    }]}})
    .to_string();
    Options {
        files: vec![(".pi/extensions/native/package.json", Box::leak(package.into_boxed_str()))],
        responses: vec![
            FauxResponse::tool_call("probe-7", "native_draw", json!({"text":"seven"})),
            FauxResponse::text("native answer"),
        ],
        tui_mode: mode,
        ..Options::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_view_and_result_actions_use_the_painted_rows() {
    local(async {
        let ui = start(native_options(TuiMode::Fullscreen, "on")).await;
        ui.submit("draw").await;
        ui.wait_for("NATIVE BLOCK probe-7").await;
        assert!(!ui.screen().contains("RESULT drew"));
        ui.click("NATIVE BLOCK", 2).await;
        ui.wait_for("native-block:inspect:2:left").await;
        ui.wait_for("NATIVE HEADER").await;
        ui.wait_until("native result", |ui| ui.screen().contains("RESULT drew seven")).await;
        ui.click("RESULT drew seven", 3).await;
        ui.wait_for("render.toolResult:probe-7:copy:3").await;
        ui.click("RESULT drew seven", 9).await;
        ui.wait_for("EXPANDED").await;
        ui.submit("/native-view off").await;
        ui.wait_until("view removed", |ui| {
            !ui.screen().contains("NATIVE HEADER") && ui.screen().contains("RESULT drew seven")
        })
        .await;
        ui.send("\x04").await;
        ui.wait_until("native shutdown", |ui| ui.mode.is_exited()).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_decline_and_late_registration_in_regular_mode() {
    local(async {
        let ui = start(native_options(TuiMode::Regular, "null")).await;
        ui.submit("draw").await;
        ui.wait_for("native answer").await;
        ui.wait_for("RESULT drew seven").await;
        ui.submit("/native-view on").await;
        ui.wait_until("native group", |ui| ui.screen().contains("NATIVE BLOCK")).await;
        ui.send("\x0f").await;
        ui.wait_until("expanded result", |ui| ui.screen().contains("RESULT drew seven")).await;
        ui.send("\x04").await;
        ui.wait_until("native shutdown", |ui| ui.mode.is_exited()).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_invalid_late_and_exited_views_leave_rows_reachable() {
    local(async {
        let ui = start(native_options(TuiMode::Fullscreen, "null")).await;
        ui.submit("draw").await;
        ui.wait_for("native answer").await;
        ui.wait_for("RESULT drew seven").await;
        ui.submit("/native-view invalid").await;
        ui.wait_for("ATTEMPT invalid").await;
        ui.wait_for("invalid type").await;
        assert!(ui.screen().contains("RESULT drew seven"));
        ui.submit("/native-view sleep").await;
        ui.wait_for("ATTEMPT sleep").await;
        ui.send("typing").await;
        assert!(ui.screen().contains("typing") && !ui.screen().contains("NATIVE BLOCK"), "{}", ui.screen());
        ui.send("\x15").await;
        ui.wait_for("LATE NATIVE ANSWER").await;
        assert!(!ui.screen().contains("NATIVE BLOCK"));
        ui.submit("/native-view on").await;
        ui.wait_for("NATIVE BLOCK probe-7").await;
        ui.submit("/native-view crash").await;
        ui.wait_until("child exit restores rows", |ui| {
            let screen = ui.screen();
            !screen.contains("NATIVE BLOCK") && screen.contains("native answer") && screen.contains("RESULT drew seven")
        })
        .await;
        ui.send("\x04").await;
        ui.wait_until("exit", |ui| ui.mode.is_exited()).await;
    })
    .await;
}
