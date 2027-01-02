//! OSC 7577: with a terminal token, pi reports its resume command once the session has a file,
//! and clears it when the user quits (upstream `program-resume-reporter.test.ts`).

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use pi_ai::providers::faux::FauxResponse;

use crate::interactive::harness::{Options, Ui, local, start};

const TOKEN: &str = "terminal-token";

/// Each OSC 7577 report written so far, without its introducer and terminator.
fn reports(ui: &Ui) -> Vec<String> {
    let writes = ui.writes();
    writes.split("\x1b]7577;").skip(1).map(|rest| rest.split("\x1b\\").next().unwrap_or_default().to_string()).collect()
}

/// The report's `mac` is SHA-256 over the report body and the token.
fn assert_signed(report: &str) {
    let (body, mac) = report.rsplit_once(":mac=").expect("mac pair");
    let digest = ring::digest::digest(&ring::digest::SHA256, format!("{body}:{TOKEN}").as_bytes());
    let expected: String = digest.as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(mac, expected, "{report}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reports_the_resume_command_after_the_first_message_and_clears_it_on_quit() {
    local(async {
        let responses = vec![FauxResponse::text("first answer")];
        let ui = start(Options { responses, program_resume_token: Some(TOKEN.into()), ..Options::default() }).await;
        assert!(reports(&ui).is_empty(), "a new session has no file to resume");

        ui.submit("hello").await;
        ui.wait_for("first answer").await;
        ui.wait_until("resume report", |ui| !reports(ui).is_empty()).await;
        let report = reports(&ui).remove(0);
        assert_signed(&report);
        let session_id = ui.session().session_id();
        let argv = report.split(":argv=").nth(1).and_then(|rest| rest.split(':').next()).unwrap_or_default();
        let words: Vec<String> =
            argv.split(',').map(|word| String::from_utf8(STANDARD.decode(word).unwrap()).unwrap()).collect();
        assert_eq!(words[0], pi_coding_agent::resources::brand::APP_NAME);
        assert_eq!(words[words.len() - 2..], ["--session".to_string(), session_id]);
        let cwd = ui.session().session_manager().cwd().display().to_string();
        assert!(report.contains(&format!(":cwd={}:", STANDARD.encode(cwd))), "{report}");

        ui.send("\x04").await;
        ui.wait_until("exit", |ui| ui.mode.is_exited()).await;
        let reports = reports(&ui);
        assert_eq!(reports.len(), 2, "{reports:?}");
        assert!(reports[1].contains(":clear=1:"), "{reports:?}");
        assert_signed(&reports[1]);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reports_nothing_without_a_token() {
    local(async {
        let ui = start(Options { responses: vec![FauxResponse::text("answer")], ..Options::default() }).await;
        ui.submit("hello").await;
        ui.wait_for("answer").await;
        ui.send("\x04").await;
        ui.wait_until("exit", |ui| ui.mode.is_exited()).await;
        assert!(reports(&ui).is_empty());
    })
    .await;
}
