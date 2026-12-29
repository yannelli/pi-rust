//! Component factories share a live terminal and editor state with the Rust renderer.
use pi_ai::providers::faux::FauxResponse;
use pi_ai::{ContentBlock, StopReason};
use pi_coding_agent::settings::schema::TuiMode;
use serde_json::json;

use super::harness::{Options, local, start};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn editor_decorates_live_messages_and_tool_rows() {
    local(async {
        let extension = r#"import { CustomEditor, UserMessageComponent } from "@earendil-works/pi-coding-agent";
export default function (pi) {
    let preview = true;
    pi.registerCommand("reset-peek", { handler: async (_, ctx) => {
        preview = false;
        ctx.ui.setHiddenThinkingLabel();
    } });
    pi.registerToolRenderer((name, next) => {
        const base = next();
        if (name !== "read") return base;
        return {
            renderCall(...args) {
                const call = base.renderCall(...args);
                return { render: width => call.render(width - 8).map(line => "WRAPPED " + line) };
            },
            renderResult(result, options, theme, ctx) {
                return base.renderResult(result, { ...options, expanded: true }, theme, ctx);
            },
        };
    });
    pi.on("session_start", (_, ctx) => {
        ctx.ui.setEditorComponent((tui, ...args) => {
            const chat = tui.children[0].children[2];
            const render = chat.render.bind(chat);
            chat.render = width => {
                for (const row of chat.children) {
                    if (preview && row.setHiddenThinkingLabel) row.setHiddenThinkingLabel("PEEK " + width);
                }
                const tools = chat.children.filter(row => row.toolName && row.result).map(row => row.toolName);
                return [...render(width), "TOOLS " + tools.join(",")];
            };
            return new CustomEditor(tui, ...args);
        });
        const render = UserMessageComponent.prototype.render;
        UserMessageComponent.prototype.render = function(width) {
            return [...render.call(this, width), "COPY " + this.text];
        };
    });
}"#;
        let ui = start(Options {
            files: vec![(".pi/extensions/frames.ts", extension), ("file.txt", "example")],
            settings: json!({"hideThinkingBlock": true}),
            responses: vec![
                FauxResponse::tool_call("call-1", "read", json!({"path":"file.txt"})),
                FauxResponse::Message {
                    content: vec![
                        ContentBlock::Thinking { thinking: "reason".into(), thinking_signature: None, redacted: false },
                        ContentBlock::text("answer"),
                    ],
                    stop: StopReason::Stop,
                },
            ],
            ..Options::default()
        })
        .await;
        ui.wait_for("TOOLS").await;
        ui.submit("hello").await;
        ui.wait_for("COPY hello").await;
        ui.wait_for("TOOLS read").await;
        ui.wait_for("WRAPPED read file.txt").await;
        ui.wait_for("example").await;
        ui.wait_for("answer").await;
        ui.wait_for("PEEK 100").await;
        ui.terminal.borrow_mut().resize(72, 24);
        ui.wait_for("PEEK 72").await;
        ui.submit("/reset-peek").await;
        ui.wait_until("reset label", |ui| ui.screen().contains("Thinking...") && !ui.screen().contains("PEEK")).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn custom_editor_embeds_and_clears_the_working_indicator() {
    local(async {
        let extension = r#"import { CustomEditor } from "@earendil-works/pi-coding-agent";
export default function (pi) {
    pi.on("session_start", (_, ctx) => {
        ctx.ui.setWorkingMessage("BUSY");
        ctx.ui.setEditorComponent((...args) => new class extends CustomEditor {
            embedWorkingStatus = true;
            setWorkingStatusIndicator(indicator) {
                this.status = indicator;
                args[0].requestRender();
            }
            renderTopBorder() {
                return this.status ? "FRAME " + this.status.renderInBorder(30) : "FRAME IDLE";
            }
        }(...args));
    });
}"#;
        let ui = start(Options {
            files: vec![(".pi/extensions/editor.ts", extension)],
            responses: vec![FauxResponse::Hang],
            ..Options::default()
        })
        .await;
        ui.wait_for("FRAME IDLE").await;
        ui.submit("begin").await;
        ui.wait_until("embedded indicator", |ui| {
            ui.screen().lines().any(|row| row.contains("FRAME") && row.contains("BUSY"))
        })
        .await;
        assert_eq!(ui.screen().matches("BUSY").count(), 1);
        ui.send("\x1b").await;
        ui.wait_until("cleared indicator", |ui| !ui.session().is_streaming() && ui.screen().contains("FRAME IDLE"))
            .await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fullscreen_forwards_local_mouse_events_to_custom_rows() {
    local(async {
        let extension = r#"export default function(pi) {
            let ui;
            const row = name => () => ({
                render: () => [name + " ROW"],
                handleMouse(e) {
                    if (e.type !== "click") return;
                    ui.notify(name + " " + e.x + ":" + e.y);
                    return { handled: true };
                }
            });
            pi.registerEntryRenderer("item", row("ENTRY"));
            pi.registerMessageRenderer("card", row("CARD"));
            pi.registerCommand("rows", {handler: (_, ctx) => {
                ui = ctx.ui;
                pi.appendEntry("item", {});
                pi.sendMessage({customType:"card", content:"example", display:true});
            }});
        }"#;
        let ui = start(Options {
            files: vec![(".pi/extensions/rows.ts", extension)],
            tui_mode: TuiMode::Fullscreen,
            ..Options::default()
        })
        .await;
        ui.submit("/rows").await;
        for name in ["ENTRY", "CARD"] {
            let label = format!("{name} ROW");
            ui.wait_for(&label).await;
            ui.click(&label, 2).await;
            ui.wait_for(&format!("{name} 2:0")).await;
        }
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fullscreen_routes_only_full_widget_rows() {
    local(async {
        let extension = r#"export default function(pi) {
            pi.on("session_start", (_, {ui}) => {
                let hits = 0;
                ui.setWidget("above", ["ABOVE"]);
                ui.setWidget("buttons", () => ({
                    render: () => ["WIDGET HEAD", "WIDGET BUTTON"],
                    handleMouse(e) {
                        if (e.type !== "click") return;
                        ui.notify("HIT " + (++hits) + " " + e.x + ":" + e.y);
                        return { handled: true };
                    }
                }), {placement:"belowEditor"});
            });
        }"#;
        let ui = start(Options {
            files: vec![(".pi/extensions/buttons.ts", extension)],
            tui_mode: TuiMode::Fullscreen,
            ..Options::default()
        })
        .await;
        ui.wait_for("WIDGET BUTTON").await;
        ui.click("WIDGET BUTTON", 3).await;
        ui.wait_for("HIT 1 3:1").await;
        ui.submit("/widgets collapse").await;
        ui.wait_for("WIDGET HEAD +1 line").await;
        ui.click("WIDGET HEAD", 1).await;
        ui.submit("/widgets expand").await;
        ui.wait_for("WIDGET BUTTON").await;
        // A second click on the same word selects it instead of dispatching a click.
        ui.click("WIDGET BUTTON", 9).await;
        ui.wait_for("HIT 2 9:1").await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fullscreen_overlay_receives_local_mouse_events() {
    local(async {
        let extension = r#"import { TuiAltScreen } from "@earendil-works/pi-tui";
export default function (pi) {
    pi.registerCommand("buttons", { handler: async (_, ctx) => {
        const result = await ctx.ui.custom((tui, theme, keys, done) => ({
            render: () => [tui instanceof TuiAltScreen ? "CLICK HERE" : "WRONG MODE"],
            handleMouse(event) {
                if (event.type === "click") {
                    tui.flash("BUTTON FLASH");
                    done([event.button, event.x, event.y, event.screenX, event.screenY, event.clickCount].join(":"));
                }
                return { handled: true, render: false };
            }
        }), { overlay: true, overlayOptions: {width: 10} });
        ctx.ui.notify("CLICKED " + result);
    } });
}"#;
        let ui = start(Options {
            files: vec![(".pi/extensions/overlay.ts", extension)],
            tui_mode: TuiMode::Fullscreen,
            ..Options::default()
        })
        .await;
        ui.submit("/buttons").await;
        ui.wait_for("CLICK HERE").await;
        let screen = ui.screen();
        let (y, row) = screen.lines().enumerate().find(|(_, row)| row.contains("CLICK HERE")).unwrap();
        let x = row.find("CLICK HERE").unwrap() + 2;
        ui.send(&format!("\x1b[<0;{};{}M", x + 1, y + 1)).await;
        ui.send(&format!("\x1b[<0;{};{}m", x + 1, y + 1)).await;
        ui.wait_for(&format!("CLICKED left:2:0:{x}:{y}:1")).await;
        ui.wait_for("BUTTON FLASH").await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn editor_controls_the_live_cursor_and_restores_it() {
    local(async {
        let extension = r#"import { CustomEditor } from "@earendil-works/pi-coding-agent";
export default function (pi) {
    let saved;
    pi.on("session_start", (_, ctx) => {
        ctx.ui.setEditorComponent((tui, theme, keys) => {
            saved = tui.getShowHardwareCursor();
            const terminal = tui.terminal;
            const underline = () => {
                tui.setShowHardwareCursor(true);
                if (!tui.getShowHardwareCursor()) throw new Error("cursor did not change");
                terminal.write("\x1b[4 q");
            };
            underline();
            return new class extends CustomEditor {
                renderTopBorder() {
                    if (!tui.getShowHardwareCursor()) underline();
                    return "FRAME " + terminal.columns + "x" + terminal.rows;
                }
            }(tui, theme, keys);
        });
    });
    pi.registerCommand("restore", { handler: async (_, ctx) => {
        ctx.ui.setEditorComponent(undefined);
        ctx.ui.setWidget("restored", (tui) => {
            const live = tui.getShowHardwareCursor();
            tui.terminal.write("\x1b[0 q");
            tui.setShowHardwareCursor(saved);
            tui.invalidate();
            tui.requestRender();
            return { render: () => ["CURSOR " + live + " -> " + tui.getShowHardwareCursor()] };
        });
    } });
}"#;
        let ui = start(Options {
            files: vec![(".pi/extensions/editor.ts", extension)],
            settings: json!({"showHardwareCursor": false}),
            ..Options::default()
        })
        .await;
        ui.wait_for("FRAME 100x30").await;
        assert!(ui.mode.tui().get_show_hardware_cursor());
        assert!(ui.writes().contains("\x1b[4 q"));
        ui.terminal.borrow_mut().resize(72, 24);
        ui.wait_for("FRAME 72x24").await;
        ui.submit("/restore").await;
        ui.wait_for("CURSOR true -> false").await;
        assert!(!ui.mode.tui().get_show_hardware_cursor());
        assert!(ui.writes().contains("\x1b[0 q"));
    })
    .await;
}
