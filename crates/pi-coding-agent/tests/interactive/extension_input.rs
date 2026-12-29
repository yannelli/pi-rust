use super::harness::{Options, local, start};
use pi_coding_agent::settings::schema::TuiMode;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn forwarded_overlay_capture_does_not_serialize_the_editor() {
    local(async {
        let extension = r#"import {Container} from "@earendil-works/pi-tui";
import {CustomEditor} from "@earendil-works/pi-coding-agent";
export default function(pi) {
    pi.on("session_start", (_, ctx) => ctx.ui.setEditorComponent((...args) => new CustomEditor(...args)));
    pi.registerCommand("capture", {handler: async (_, {ui}) => {
        const value = await ui.custom((tui, theme, keys, done) => {
            const root = new Container();
            root.addChild({
                tui, root, render: () => ["CAPTURE"],
                handleMouse(e) {
                    if (e.type === "press") return {handled:true, capture:true, focus:true};
                    if (e.type === "drag") done(e.x);
                }
            });
            return root;
        }, {overlay:true, overlayOptions:{width:10}});
        ui.notify("DRAG " + value);
    }});
}"#;
        let ui = start(Options {
            files: vec![(".pi/extensions/capture.ts", extension)],
            tui_mode: TuiMode::Fullscreen,
            ..Options::default()
        })
        .await;
        ui.submit("/capture").await;
        ui.wait_for("CAPTURE").await;
        let screen = ui.screen();
        let (row, line) = screen.lines().enumerate().find(|(_, l)| l.contains("CAPTURE")).unwrap();
        let x = pi_tui::visible_width(line.split_once("CAPTURE").unwrap().0) + 1;
        let y = row + 1;
        ui.send(&format!("\x1b[<0;{x};{y}M")).await;
        ui.send(&format!("\x1b[<32;{};{y}M", x + 14)).await;
        ui.wait_for("DRAG 14").await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kitty_releases_observe_the_live_preference() {
    local(async {
        let extension = r#"export default function(pi) {
            pi.registerCommand("releases", {handler: async (_, {ui}) => {
                let enabled = false, count = 0;
                await ui.custom(() => ({
                    render: () => ["RELEASES " + count + " " + enabled],
                    get wantsKeyRelease() { return enabled; },
                    handleInput(data) {
                        if (data === "y") enabled = true;
                        else count++;
                    },
                }));
            }});
        }"#;
        let ui = start(Options { files: vec![(".pi/extensions/release.ts", extension)], ..Options::default() }).await;
        ui.submit("/releases").await;
        ui.wait_for("RELEASES 0 false").await;
        ui.send("\x1b[97;1:3u").await;
        ui.send("y").await;
        ui.wait_for("RELEASES 0 true").await;
        ui.send("\x1b[97;1:3u").await;
        ui.wait_for("RELEASES 1 true").await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn terminal_listener_follows_both_renderer_switches() {
    local(async {
        let extension = r#"export default function(pi) {
            let off;
            pi.on("session_start", (_, {ui}) => { off = ui.onTerminalInput(data => data === "x" ? {data:"X"} : undefined); });
            pi.registerCommand("unsubscribe", { handler(_, ctx) { off(); ctx.ui.notify("UNSUBSCRIBED"); } });
        }"#;
        let ui = start(Options {files:vec![(".pi/extensions/listener.ts",extension)], ..Options::default()}).await;
        for prefix in ["first-", "second-"] {
            ui.switch_screen().await;
            ui.send(prefix).await;
            ui.send("x").await;
            ui.wait_until("transformed input", |ui|ui.screen().contains(&format!("{prefix}X"))).await;
            ui.send("\x15").await;
            ui.wait_until("cleared draft", |ui| !ui.screen().contains(prefix)).await;
        }
        ui.submit("/unsubscribe").await;
        ui.wait_for("UNSUBSCRIBED").await;
        ui.send("after-").await;
        ui.send("x").await;
        ui.wait_for("after-x").await;
    }).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn overlay_visibility_tracks_terminal_size() {
    local(async {
        let extension = r#"export default function(pi) {
            pi.registerCommand("responsive", {handler: async (_, {ui}) => {
                let calls = 0;
                await ui.custom(() => ({
                    render: () => ["SIZE CALLS " + calls],
                    handleInput: () => {},
                }), {overlay:true, overlayOptions:{visible: width => { calls++; return width >= 70; }}});
            }});
        }"#;
        let ui = start(Options {
            files: vec![(".pi/extensions/responsive.ts", extension)],
            tui_mode: TuiMode::Fullscreen,
            ..Options::default()
        })
        .await;
        ui.terminal.borrow_mut().resize(80, 30);
        ui.submit("/responsive").await;
        ui.wait_for("SIZE CALLS 1").await;
        ui.terminal.borrow_mut().resize(55, 30);
        ui.wait_until("hidden overlay", |ui| !ui.screen().contains("SIZE CALLS")).await;
        ui.send("editor").await;
        ui.wait_for("editor").await;
        ui.terminal.borrow_mut().resize(80, 30);
        ui.wait_for("SIZE CALLS 3").await;
    })
    .await;
}
