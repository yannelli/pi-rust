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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn markdown_filters_each_extension_by_message_type() {
    local(async {
        let ui = start(Options {
            files:vec![
                (".pi/extensions/assistant.ts",r#"export default pi => {
                    pi.registerMarkdownTransformer(text => "ANSWER " + text, {messageTypes:["assistant"]});
                    pi.registerCommand("card", {handler: () => pi.sendMessage({customType:"card",content:"hello",display:true})});
                }"#),
                (".pi/extensions/custom.ts",r#"export default pi => pi.registerMarkdownTransformer(text=>"CARD "+text,{messageTypes:["custom"]})"#),
                (".pi/extensions/empty.ts",r#"export default pi => pi.registerMarkdownTransformer(()=>"BAD FILTER",{messageTypes:[]})"#),
            ],
            responses:vec![FauxResponse::text("ok")], ..Options::default()
        }).await;
        ui.submit("question").await;
        ui.wait_for("ANSWER ok").await;
        ui.submit("/card").await;
        ui.wait_for("CARD hello").await;
        let screen = ui.screen();
        assert!(screen.contains("question") && !screen.contains("ANSWER question") && !screen.contains("BAD FILTER"), "{screen}");
    }).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn theme_symbols_follow_changes_and_empty_patches_decline() {
    use pi_coding_agent::theme;

    // Other interactive tests reset the process-wide theme to dark during startup.
    const CHILD: &str = "PI_TEST_THEME_SYMBOLS_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let test = "interactive::message_patches::theme_symbols_follow_changes_and_empty_patches_decline";
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success() && stdout.contains(" 1 passed"), "{stdout}\n{stderr}");
        return;
    }

    local(async {
        let extension = r#"import {AssistantMessageComponent, Theme, theme} from "@earendil-works/pi-coding-agent";
        const keys = ["@earendil-works", "@mariozechner"].map(scope => Symbol.for(scope + "/pi-coding-agent:theme"));
        const proxies = keys.map(key => new Proxy({}, {get: (_, prop) => globalThis[key][prop]}));
        function checkTheme(raw) {
            if (!(raw instanceof Theme) || theme.fg("accent", "x") !== raw.fg("accent", "x")) {
                throw new Error("Expected the current theme instance and a live export");
            }
            for (const [index, proxy] of proxies.entries()) {
                if (globalThis[keys[index]] !== raw || proxy.name !== raw.name || proxy.appearance !== raw.appearance ||
                    proxy.colors !== raw.colors || proxy.fg !== raw.fg || proxy.getColorMode() !== raw.getColorMode() ||
                    proxy.getFgAnsi("accent") !== raw.getFgAnsi("accent") ||
                    proxy.getBgAnsi("selectedBg") !== raw.getBgAnsi("selectedBg") ||
                    proxy.fg("accent", "x") !== raw.fg("accent", "x") ||
                    proxy.bg("selectedBg", "x") !== raw.bg("selectedBg", "x")) {
                    throw new Error("Theme forwarding failed: " + String(keys[index]));
                }
            }
        }
        function checkPrototype(raw) {
            const fg = Theme.prototype.fg;
            const original = raw.fg("accent", "x");
            try {
                Theme.prototype.fg = function(color, text) { return "patched:" + fg.call(this, color, text); };
                for (const value of [raw, theme, ...proxies]) {
                    if (value.fg("accent", "x") !== "patched:" + original) throw new Error("Ignored prototype patch");
                }
            } finally {
                Theme.prototype.fg = fg;
            }
            checkTheme(raw);
            if (raw.fg("accent", "x") !== original) throw new Error("Failed to restore theme method");
        }
        checkTheme(globalThis[keys[0]]);
        export default function(pi) {
            let renders = 0;
            let dark;
            let cached;
            const extensionMethod = function() { return this; };
            pi.on("session_start", () => {
                AssistantMessageComponent.prototype.render = () => { renders++; return []; };
            });
            pi.registerCommand("probe-theme", {handler: (_, {ui}) => {
                const snapshot = ui.theme;
                if (snapshot !== dark) snapshot.extensionMethod = extensionMethod;
                for (const key of keys) globalThis[key] = null;
                checkTheme(snapshot);
                if (snapshot.extensionMethod !== extensionMethod) throw new Error("Rebound extension method");

                const previous = cached;
                const current = globalThis[keys[0]];
                if (previous?.theme !== current) cached = {theme: current, line: proxies[0].fg("accent", "x")};
                if (cached.line !== snapshot.fg("accent", "x")) throw new Error("Stale cached line");
                if (snapshot.name === "dark" && dark) {
                    if (snapshot !== dark || cached !== previous) throw new Error("Missed unchanged theme cache");
                    checkPrototype(dark);
                    return ui.notify("dark cache hit");
                }
                if (snapshot.name === "dark") dark = snapshot;
                if (snapshot.name === "light") {
                    if (snapshot === dark || dark.name !== "dark" || dark.getFgAnsi("accent") === snapshot.getFgAnsi("accent")) {
                        throw new Error("Expected a new light theme snapshot");
                    }
                    if (previous === cached || previous.line === cached.line ||
                        previous.theme.fg("accent", "x") !== previous.line) throw new Error("Expected fresh colors");
                    if (previous.theme.name === "light") return ui.notify("light palette replaced");
                }
                ui.notify(keys.map(key => globalThis[key].name).join("/") + " " + renders);
            }});
            pi.registerCommand("light", {handler: (_, {ui}) => { ui.setTheme("light"); }});
        }"#;
        let ui = start(Options {
            files:vec![(".pi/extensions/theme.ts",extension)],
            responses:vec![FauxResponse::Message{
                content:vec![ContentBlock::Thinking{thinking:"thought".into(),thinking_signature:None,redacted:false}, ContentBlock::text("plain answer")],
                stop:StopReason::Stop,
            }], ..Options::default()
        }).await;
        ui.submit("question").await;
        ui.wait_for("plain answer").await;
        ui.submit("/probe-theme").await;
        ui.wait_for("dark/dark ").await;
        let screen = ui.screen();
        assert!(!screen.contains("Expected rendered rows") && !screen.contains("dark/dark 0"), "{screen}");
        ui.submit("/probe-theme").await;
        ui.wait_for("dark cache hit").await;
        ui.submit("/light").await;
        ui.wait_until("light theme applied", |_| theme::theme().name() == Some("light")).await;
        ui.submit("/probe-theme").await;
        ui.wait_for("light/light ").await;
        ui.wait_for("plain answer").await;
        let screen = ui.screen();
        assert!(!screen.contains("Expected rendered rows") && !screen.contains("light/light 0"), "{screen}");

        let mut palette = theme::load_theme_json("light").unwrap();
        palette.colors.set(theme::ThemeToken::Accent, Some(pi_tui::colors::ColorValue::Text("#00ff00".into())));
        theme::set_theme_instance(theme::create_theme(&palette, None, None).unwrap().into());
        ui.submit("/probe-theme").await;
        ui.wait_for("light palette replaced").await;
    }).await;
}
