use super::harness::{Setup, harness};
use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::extension_ui::ExtensionMode;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn transcript_views_stay_idle_outside_the_tui() {
    let extension = r#"export default function(pi) {
        let plans = 0;
        pi.registerTranscriptView({plan() { plans++; return {}; }});
        pi.on("session_start",(_, {ui})=>{
            ui.setTranscriptBlock("all",true);
            ui.refreshTranscript();
        });
        pi.registerCommand("counts",{handler:()=>pi.appendEntry("counts", {plans})});
    }"#;
    for mode in [ExtensionMode::Print, ExtensionMode::Json, ExtensionMode::Rpc] {
        let h = harness(Setup {
            mode,
            files: vec![("views.ts", extension.into())],
            load: vec!["views.ts"],
            responses: vec![FauxResponse::text("original answer")],
            ..Setup::default()
        })
        .await;
        assert_eq!(h.runner.registry().transcript_views.len(), 1);
        h.session.prompt("original question", vec![]).await.unwrap();
        assert_eq!(h.transcript(), ["system: ", "user: original question", "assistant: original answer"]);
        h.session.prompt("/counts", vec![]).await.unwrap();
        let entries = h.entries();
        let counts = entries.iter().find(|e| e["customType"] == "counts").unwrap();
        assert_eq!(counts["data"]["plans"], 0);
        assert!(h.errors().is_empty(), "{:?}", h.errors());
    }
}
