//! Keyboard input between an extension's `session_start` and restoration of the editor.

use super::harness::{Options, Ui, local, start};

const GATE: &str = r#"import { appendFileSync, readFileSync } from "node:fs";
export default function (pi) {
    pi.on("session_start", async (event, ctx) => {
        if (event.reason !== "reload") return;
        appendFileSync("./reloads", "x");
        if (readFileSync("./reloads", "utf8") !== "x") return;
        await new Promise(resolve => {
            const off = ctx.ui.onTerminalInput(data => {
                if (data === "!") {
                    ctx.ui.setEditorText("existing draft");
                    return { consume: true };
                }
                if (data !== "~") return;
                off();
                resolve();
                return { consume: true };
            });
            ctx.ui.setWidget("gate", ["Reload widget ready"]);
        });
    });
}"#;

async fn during_reload(keys: &[&str]) -> Ui {
    let ui = start(Options { files: vec![(".pi/extensions/gate.ts", GATE)], ..Options::default() }).await;
    let editor = ui.mode.tui().get_focused_component().unwrap();
    ui.terminal.borrow().send_input("/reload");
    ui.terminal.borrow().send_input("\r");
    ui.wait_for("Reload widget ready").await;
    assert!(ui.screen().contains("Reloading keybindings"), "{}", ui.screen());
    for key in keys {
        ui.terminal.borrow().send_input(key);
    }
    ui.terminal.borrow().send_input("~");
    ui.wait_until("restored editor", |ui| {
        ui.mode.tui().get_focused_component().is_some_and(|focus| pi_tui::same_component(&focus, &editor))
    })
    .await;
    ui
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reload_accepts_one_pending_reload() {
    local(async {
        let ui = during_reload(&["/", "r", "e", "l", "o", "a", "d", "\r", "/reload", "\r", "/quit", "\r"]).await;
        assert_eq!(std::fs::read_to_string(ui.cwd().join("reloads")).unwrap(), "xx");
        assert!(ui.provider.requests().is_empty());
        assert!(!ui.mode.is_exited());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pending_reload_preserves_the_existing_draft() {
    use pi_coding_agent::interactive::components::CustomEditor;

    local(async {
        let ui = during_reload(&["!", "/reload", "\r"]).await;
        assert_eq!(std::fs::read_to_string(ui.cwd().join("reloads")).unwrap(), "xx");
        let focus = ui.mode.tui().get_focused_component().unwrap();
        let editor = focus.borrow().as_any().downcast_ref::<CustomEditor>().unwrap().handle();
        assert_eq!(editor.get_text(), "existing draft");
        assert!(ui.provider.requests().is_empty());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reload_keeps_a_command_split_across_editor_restoration() {
    local(async {
        let ui = during_reload(&["/rel"]).await;
        ui.wait_for("Reloaded keybindings").await;
        ui.wait_until("partial reload command", |ui| ui.screen().lines().any(|line| line.trim() == "/rel")).await;
        ui.terminal.borrow().send_input("oad");
        ui.terminal.borrow().send_input("\r");
        ui.wait_until("second reload", |ui| std::fs::read_to_string(ui.cwd().join("reloads")).unwrap() == "xx").await;
        assert!(ui.provider.requests().is_empty());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reload_does_not_replay_unrelated_input() {
    local(async {
        let ui = during_reload(&[
            "/quit",
            "\r",
            "not",
            "/reload",
            "\r",
            "/reload more",
            "\r",
            "/reload",
            "\x1b",
            "\r",
            "\x1b[200~/reload\x1b[201~",
            "\r",
            "!",
            "/rel",
        ])
        .await;
        ui.wait_for("existing draft").await;
        assert_eq!(std::fs::read_to_string(ui.cwd().join("reloads")).unwrap(), "x");
        assert!(ui.provider.requests().is_empty());
        assert!(!ui.mode.is_exited());
    })
    .await;
}
