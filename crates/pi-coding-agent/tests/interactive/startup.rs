//! Renderer modes and the startup trust prompt.

use std::time::Duration;

use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::interactive::startup_ui::prompt_project_trust_on;
use pi_coding_agent::resources::trust::ProjectTrustStore;
use pi_coding_agent::settings::schema::TuiMode;
use pi_tui::testing::VirtualTerminal;

use crate::interactive::harness::{Options, local, start, start_before_ready};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn submit_preserves_the_draft_until_session_start_finishes() {
    const EXTENSION: &str = r#"import fs from "node:fs";
export default function (pi) {
    pi.on("session_start", async (_event, ctx) => {
        ctx.ui.notify("Waiting for release");
        while (!fs.existsSync("./release")) await new Promise(resolve => setTimeout(resolve, 10));
    });
    pi.registerCommand("verify", { handler: async args => fs.appendFileSync("./result", args) });
}"#;
    local(async {
        let ui =
            start_before_ready(Options { files: vec![(".pi/extensions/gate.ts", EXTENSION)], ..Options::default() })
                .await;
        ui.wait_for("Waiting for release").await;
        ui.send("\x1b[200~ /verify prepost\x1b[201~").await;
        for _ in 0..4 {
            ui.send("\x1b[D").await;
        }
        for key in ["\r", "\x1b[13;3u", "\x1b[13;5u"] {
            ui.send(key).await;
        }
        ui.wait_for("Startup is still in progress").await;
        ui.send("MID").await;
        ui.wait_for(" /verify preMIDpost").await;
        assert!(!ui.mode.is_ready());
        let result = ui.cwd().join("result");
        assert!(!result.exists());
        std::fs::write(ui.cwd().join("release"), "").unwrap();
        ui.wait_until("session_start", |ui| ui.mode.is_ready()).await;
        ui.wait_until("clear startup notice", |ui| !ui.screen().contains("Startup is still in progress")).await;
        ui.send("\r").await;
        ui.wait_until("command", |_| std::fs::read_to_string(&result).as_deref().ok() == Some("preMIDpost")).await;
        ui.submit("/quit").await;
        ui.wait_until("exit", |ui| ui.mode.is_exited()).await;
    })
    .await;
}

const SWAP_EDITOR: &str = r#"import fs from "node:fs";
import { CustomEditor } from "@earendil-works/pi-coding-agent";
async function wait(name) {
    while (!fs.existsSync(name)) await new Promise(resolve => setTimeout(resolve, 10));
}
export default function (pi) {
    pi.on("session_start", async (_event, ctx) => {
        ctx.ui.notify("Waiting for draft");
        await wait("./swap");
        ctx.ui.setEditorComponent((...args) => new class extends CustomEditor {
            render(width) { return ["Replacement editor", ...super.render(width)]; }
        }(...args));
        await wait("./release");
    });
    pi.registerCommand("verify", { handler: async args => fs.appendFileSync("./result", args) });
}"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replacement_editor_keeps_pastes_undo_and_the_visible_command() {
    local(async {
        let follow_up = if pi_coding_agent::keybindings::use_windows_keybindings() { "\x11" } else { "\x1b[13;3u" };
        for (payload, submit) in [("🚀".repeat(501), follow_up), ("line\n".repeat(11), "\x1b[13;5u")] {
            let ui = start_before_ready(Options {
                files: vec![(".pi/extensions/swap.ts", SWAP_EDITOR)],
                ..Options::default()
            })
            .await;
            ui.wait_for("Waiting for draft").await;
            ui.send(&format!("\x1b[200~ /verify {payload}end\x1b[201~")).await;
            ui.wait_for("paste #1").await;
            ui.send("🌙X").await;
            ui.send("\x1b[D").await;
            ui.send("TEMP").await;
            ui.wait_for("🌙TEMPX").await;
            std::fs::write(ui.cwd().join("swap"), "").unwrap();
            ui.wait_for("Replacement editor").await;
            ui.send("\r").await;
            ui.wait_for("Startup is still in progress").await;
            ui.undo().await;
            ui.send("MID").await;
            ui.wait_for("🌙MIDX").await;
            ui.send(submit).await;
            let result = ui.cwd().join("result");
            assert!(!ui.mode.is_ready() && !result.exists());
            std::fs::write(ui.cwd().join("release"), "").unwrap();
            ui.wait_until("editor ready", |ui| ui.mode.is_ready()).await;
            // Both keys are already queued when the editor forwards the action.
            ui.terminal.borrow().send_input(submit);
            ui.terminal.borrow().send_input("NEXT");
            ui.wait_until("visible command", |_| result.exists()).await;
            ui.wait_until("next draft", |ui| ui.screen().contains("NEXT")).await;
            ui.send("\x03").await;
            ui.send("\x04").await;
            ui.wait_until("exit", |ui| ui.mode.is_exited()).await;
            assert_eq!(std::fs::read_to_string(result).unwrap(), format!("{payload}end🌙MIDX"));
            assert!(ui.provider.requests().is_empty());
        }
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn undo_restores_a_paste_deleted_before_editor_replacement() {
    local(async {
        let ui =
            start_before_ready(Options { files: vec![(".pi/extensions/swap.ts", SWAP_EDITOR)], ..Options::default() })
                .await;
        ui.wait_for("Waiting for draft").await;
        let payload = "P".repeat(1024);
        ui.send(&format!("\x1b[200~/verify {payload}\x1b[201~")).await;
        ui.wait_for("paste #1").await;
        ui.send("\x7f").await;
        ui.wait_until("empty editor", |ui| !ui.screen().contains("paste #1")).await;
        std::fs::write(ui.cwd().join("swap"), "").unwrap();
        ui.wait_for("Replacement editor").await;
        ui.undo().await;
        ui.wait_until("restored paste", |ui| ui.screen().contains("paste #1")).await;
        std::fs::write(ui.cwd().join("release"), "").unwrap();
        ui.wait_until("editor ready", |ui| ui.mode.is_ready()).await;
        ui.send("\r").await;
        ui.wait_until("restored command", |ui| {
            std::fs::read_to_string(ui.cwd().join("result")).is_ok_and(|text| text == payload)
        })
        .await;
        ui.send("\x04").await;
        ui.wait_until("exit", |ui| ui.mode.is_exited()).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopping_during_binding_does_not_leave_the_draft_on_screen() {
    local(async {
        for tui_mode in [TuiMode::Regular, TuiMode::Fullscreen] {
            let ui = start_before_ready(Options {
                tui_mode,
                files: vec![(".pi/extensions/swap.ts", SWAP_EDITOR)],
                ..Options::default()
            })
            .await;
            ui.wait_for("Waiting for draft").await;
            ui.send("cancelled-draft").await;
            std::fs::write(ui.cwd().join("swap"), "").unwrap();
            ui.wait_for("Replacement editor").await;
            assert!(ui.screen().contains("cancelled-draft") && !ui.mode.is_ready());
            ui.mode.stop(None);
            std::fs::write(ui.cwd().join("release"), "").unwrap();
            assert!(!ui.screen().contains("cancelled-draft"), "{}", ui.screen());
            if tui_mode == TuiMode::Fullscreen {
                let writes = ui.writes();
                let (_, shell) = writes.split_once("\x1b[?1049l").expect("return to main screen");
                assert!(!shell.contains("cancelled-draft"));
            }
        }
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fullscreen_uses_the_alternate_screen_and_regular_does_not() {
    local(async {
        for (tui_mode, alternate) in [(TuiMode::Fullscreen, true), (TuiMode::Regular, false)] {
            let responses = vec![FauxResponse::text("rendered answer")];
            let ui = start(Options { responses, tui_mode, ..Options::default() }).await;
            assert_eq!(ui.mode.tui().is_viewport(), alternate);
            assert_eq!(ui.writes().contains("\x1b[?1049h"), alternate, "{tui_mode:?}");
            ui.submit("show me").await;
            ui.wait_for("rendered answer").await;
            ui.submit("/quit").await;
            ui.wait_until("exit", |ui| ui.mode.is_exited()).await;
        }
    })
    .await;
}

/// A project that needs trust, and the prompt answered with `keys`.
async fn answer_trust_prompt(keys: &'static str) -> (Option<bool>, Option<bool>) {
    let root = tempfile::tempdir().unwrap();
    let (cwd, agent_dir) = (root.path().join("work"), root.path().join("agent"));
    std::fs::create_dir_all(cwd.join(".pi")).unwrap();
    std::fs::create_dir_all(&agent_dir).unwrap();
    std::fs::write(cwd.join(".pi/settings.json"), "{}").unwrap();
    let terminal = VirtualTerminal::shared(100, 30);
    let input = terminal.clone();
    tokio::task::spawn_local(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        input.borrow().send_input(keys);
    });
    let trusted = prompt_project_trust_on(terminal.clone(), &cwd, &agent_dir, None).await;
    let shown = terminal.borrow().writes().contains("Trust project folder?");
    assert!(shown, "the prompt was not drawn");
    let saved = ProjectTrustStore::new(&agent_dir).get(&cwd).unwrap();
    (trusted, saved)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn trust_prompt_saves_the_first_choice() {
    local(async {
        let (trusted, saved) = answer_trust_prompt("\r").await;
        assert_eq!(trusted, Some(true));
        assert_eq!(saved, Some(true));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dismissing_the_trust_prompt_leaves_the_project_untrusted() {
    local(async {
        let (trusted, saved) = answer_trust_prompt("\x1b").await;
        assert_eq!(trusted, Some(false));
        assert_eq!(saved, None);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_trust_prompt_without_project_resources() {
    local(async {
        let root = tempfile::tempdir().unwrap();
        let terminal = VirtualTerminal::shared(80, 24);
        let trusted = prompt_project_trust_on(terminal.clone(), root.path(), root.path(), None).await;
        assert_eq!(trusted, None);
        assert!(terminal.borrow().writes().is_empty());
    })
    .await;
}

/// A user package at `../work/demo` (relative to the agent directory) updated from 1.0.0 to
/// 1.1.0 since the last launch.
fn updated_package_options(collapse: bool) -> Options {
    let key = r#"{"source":"../work/demo","scope":"user"}"#;
    Options {
        settings: serde_json::json!({
            "packages": ["../work/demo"],
            "extensionChangelogVersions": {key: "1.0.0"},
            "collapseChangelog": collapse,
        }),
        files: vec![
            ("demo/package.json", r#"{"name": "demo-ext", "version": "1.1.0"}"#),
            ("demo/extensions/index.ts", "export default function() {}"),
            ("demo/CHANGELOG.md", "## [1.1.0]\n\n- Added feature A\n\n## [1.0.0]\n\n- Initial release\n"),
        ],
        ..Options::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shows_extension_updates_from_package_changelogs_once() {
    local(async {
        let ui = start(updated_package_options(false)).await;
        ui.wait_for("Extension Updates").await;
        let screen = ui.screen();
        assert!(screen.contains("demo-ext [1.1.0]") && screen.contains("Added feature A"), "{screen}");
        assert!(!screen.contains("Initial release"), "{screen}");
        let key = r#"{"source":"../work/demo","scope":"user"}"#;
        assert_eq!(ui.session().settings().extension_changelog_version(key).as_deref(), Some("1.1.0"));

        let collapsed = start(updated_package_options(true)).await;
        collapsed.wait_for("Updated demo-ext to v1.1.0.").await;
        assert!(!collapsed.screen().contains("Extension Updates"), "{}", collapsed.screen());
    })
    .await;
}

// Upstream #11508: fullscreen must not print the notice to the shell's main screen.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fullscreen_shows_the_model_scope_in_the_header() {
    local(async {
        let options = |quiet: bool| Options {
            tui_mode: TuiMode::Fullscreen,
            settings: serde_json::json!({"enabledModels": ["local/tiny:high", "local/other"], "quietStartup": quiet,
                "fullscreenExitOutput": "resume-hint"}),
            ..Options::default()
        };
        let ui = start(options(false)).await;
        ui.wait_until("model scope", |ui| ui.screen().contains(" Model scope: tiny:high, other (Ctrl+P to cycle)"))
            .await;
        ui.terminal.borrow_mut().resize(40, 30);
        ui.wait_until("wrapped scope", |ui| ui.screen().contains(" Model scope: tiny:high, other (Ctrl+P\n to cycle)"))
            .await;
        ui.submit("/quit").await;
        ui.wait_until("exit", |ui| ui.mode.is_exited()).await;
        let writes = ui.writes();
        let (_, shell) = writes.split_once("\x1b[?1049l").expect("return to main screen");
        assert!(!shell.contains("Model scope"), "{shell:?}");

        let quiet = start(options(true)).await;
        assert!(!quiet.history().contains("Model scope"), "{}", quiet.history());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reload_shows_skill_warnings_with_quiet_startup() {
    local(async {
        let ui = start(Options {
            settings: serde_json::json!({"quietStartup": true}),
            files: vec![(".pi/skills/Bad_Name/SKILL.md", "---\nname: Bad_Name\ndescription: Loads\n---\nbody\n")],
            ..Options::default()
        })
        .await;
        ui.submit("/reload").await;
        ui.wait_for("[Skill warnings]").await;
        assert!(!ui.history().contains("[Skills]"), "{}", ui.history());
    })
    .await;
}
