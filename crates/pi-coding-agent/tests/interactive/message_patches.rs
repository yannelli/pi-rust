use pi_ai::providers::faux::FauxResponse;
use pi_ai::{ContentBlock, StopReason};

use super::harness::{Options, local, start};

const PATCH: &str = r#"
import { UserMessageComponent, AssistantMessageComponent } from '@earendil-works/pi-coding-agent';
export default function (pi) {
    const user = UserMessageComponent.prototype;
    const assistant = AssistantMessageComponent.prototype;
    const render = user.render, update = assistant.updateContent;
    pi.on('session_start', () => {
        Object.defineProperty(user, 'render', {configurable: true, writable: true, value(width) {
            if (this.text === 'broken') return ['x'.repeat(width + 1)];
            return ['FRAME', ...render.call(this, width)];
        }});
        assistant.updateContent = function (message, streaming) {
            update.call(this, message, streaming);
            this.render = () => [(streaming ? 'STREAM' : 'DONE') + ':' + message.content[0].thinking];
        };
    });
    pi.registerCommand('reset-frames', { handler() {
        user.render = render;
        assistant.updateContent = update;
    }});
}
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn patched_messages_revert_in_place_when_the_extension_removes_its_hooks() {
    local(async {
        let response = FauxResponse::Message {
            content: vec![
                ContentBlock::Thinking { thinking: "test step".into(), thinking_signature: None, redacted: false },
                ContentBlock::text("original answer"),
            ],
            stop: StopReason::Stop,
        };
        let ui = start(Options {
            files: vec![(".pi/extensions/frames.ts", PATCH)],
            responses: vec![response],
            ..Options::default()
        })
        .await;
        ui.submit("question").await;
        ui.wait_for("FRAME").await;
        ui.wait_for("DONE:test step").await;
        ui.submit("/reset-frames").await;
        ui.wait_for("original answer").await;
        let screen = ui.screen();
        assert!(screen.contains("question") && !screen.contains("FRAME") && !screen.contains("DONE:"), "{screen}");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn renderer_settings_restyle_existing_tool_rows_without_running_the_tool_again() {
    const TOOLS: &str = r#"
        import { Text } from '@earendil-works/pi-tui';
        export default function (pi) {
            let active = false;
            pi.registerToolRenderer((name, next) => name !== 'read' || !active ? next() : {
                renderShell: 'self',
                renderCall: args => new Text('CUSTOM-READ ' + args.path, 0, 0),
                renderResult: result => new Text('SAVED: ' + result.content[0].text, 0, 0),
            });
            pi.registerCommand('switch-renderer', {handler() { active = !active; }});
        }
    "#;
    local(async {
        let ui = start(Options {
            files: vec![(".pi/extensions/tools.ts", TOOLS), ("sample.txt", "first version")],
            responses: vec![
                FauxResponse::tool_call("c1", "read", serde_json::json!({"path":"sample.txt"})),
                FauxResponse::text("read complete"),
            ],
            ..Options::default()
        })
        .await;
        ui.submit("read it").await;
        ui.wait_for("read complete").await;
        std::fs::write(ui.cwd().join("sample.txt"), "second version").unwrap();
        ui.submit("/switch-renderer").await;
        ui.wait_for("CUSTOM-READ sample.txt").await;
        ui.wait_for("SAVED: first version").await;
        ui.submit("/switch-renderer").await;
        ui.wait_until("native read restored", |ui| !ui.screen().contains("CUSTOM-READ")).await;
        assert!(ui.screen().contains("sample.txt"));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn selector_render_patches_keep_native_keyboard_navigation() {
    const SELECTORS: &str = r#"
        import { ModelSelectorComponent, SettingsSelectorComponent } from '@earendil-works/pi-coding-agent';
        export default function () {
            for (const [type, title] of [[ModelSelectorComponent, 'MODELS'], [SettingsSelectorComponent, 'SETTINGS']]) {
                const render = type.prototype.render;
                type.prototype.render = function(width) {
                    const lines = render.call(this, width);
                    lines[0] = `PATCHED-${title}`;
                    return lines;
                };
            }
        }
    "#;
    local(async {
        let ui = start(Options { files: vec![(".pi/extensions/selector.ts", SELECTORS)], ..Options::default() }).await;
        ui.submit("/settings").await;
        ui.wait_for("PATCHED-SETTINGS").await;
        ui.send("\x1b[27u").await;
        ui.submit("/model").await;
        ui.wait_for("PATCHED-MODELS").await;
        ui.wait_for("tiny").await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn overwide_patch_keeps_the_native_message_visible() {
    local(async {
        let ui = start(Options {
            files: vec![(".pi/extensions/frames.ts", PATCH)],
            responses: vec![FauxResponse::text("acknowledged")],
            ..Options::default()
        })
        .await;
        ui.submit("broken").await;
        ui.wait_for("acknowledged").await;
        ui.wait_for("fit the terminal width").await;
        assert!(ui.screen().contains("broken"));
    })
    .await;
}
