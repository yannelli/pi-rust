//! Interactive behavior ported from upstream `interactive-mode.ts`: extension autocomplete
//! providers, `custom()` rejection and overlay handles, self-framed tool renderers, `/import` of
//! a session whose folder is gone, and catalog refreshes from `/model`.

use pi_ai::providers::faux::FauxResponse;
use serde_json::json;

use crate::interactive::harness::{Options, Ui, local, start};

const EXTENSION: &str = r#"import { Text } from "@earendil-works/pi-tui";
import { Type } from "typebox";
export default function (pi) {
	pi.on("session_start", (_event, ctx) => {
		ctx.ui.addAutocompleteProvider((current) => ({
			triggerCharacters: ["%"],
			async getSuggestions(lines, line, col, options) {
				if (lines[line].slice(0, col).endsWith("%co")) {
					return { items: [{ value: "%color", label: "%color", description: "EXT-COMPLETION" }], prefix: "%co" };
				}
				return current.getSuggestions(lines, line, col, options);
			},
			applyCompletion: (...args) => current.applyCompletion(...args),
		}));
		ctx.ui.notify("AUTOCOMPLETE-READY");
	});
	pi.registerCommand("broken", { handler: async (_args, ctx) => {
		try {
			await ctx.ui.custom(() => { throw new Error("factory boom"); });
			ctx.ui.notify("custom resolved");
		} catch (error) {
			ctx.ui.notify(`custom rejected: ${error.message}`);
		}
	} });
	pi.registerCommand("overlay", { handler: async (_args, ctx) => {
		let finish;
		const result = await ctx.ui.custom((_tui, _theme, _keys, done) => {
			finish = done;
			return new Text("OVERLAY-BODY", 0, 0);
		}, { overlay: true, onHandle: (handle) => {
			const before = handle.isHidden();
			handle.setHidden(true);
			finish(`closed ${before} ${handle.isHidden()}`);
		} });
		ctx.ui.notify(`overlay ${result}`);
	} });
	pi.registerTool({
		name: "selfie", label: "Selfie", description: "Draws itself", parameters: Type.Object({}),
		renderShell: "self",
		renderCall: () => new Text("SELF-CALL", 0, 0),
		async execute() { return { content: [{ type: "text", text: "done" }], details: {} }; },
	});
}
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pending_bash_output_expands_and_joins_chat_after_the_run() {
    local(async {
        let words = |text: &str| FauxResponse::text(text.repeat(40));
        let ui = start(Options {
            responses: vec![words("first "), words("second ")],
            chunk_delay: std::time::Duration::from_millis(100),
            ..Options::default()
        })
        .await;
        ui.submit("start").await;
        ui.wait_for("first first").await;
        ui.submit("!!printf 'row-%s\\n' $(seq 1 24)").await;
        ui.wait_for("to expand").await;
        assert!(!ui.screen().contains("row-1\n"), "{}", ui.screen());
        ui.send("\x0f").await;
        ui.wait_until("expanded rows", |ui| ui.history().contains(" row-1\n")).await;

        ui.submit("queued").await;
        ui.wait_for("Steering: queued").await;
        assert!(ui.screen().contains(" row-24\n"), "{}", ui.screen());

        ui.wait_until("settled", |ui| !ui.session().is_streaming()).await;
        ui.wait_until("bash output in the chat", |ui| ui.screen().contains(" row-24\n")).await;
        ui.submit("!!echo later").await;
        ui.wait_until("later output", |ui| ui.screen().contains(" later\n")).await;
        let screen = ui.screen();
        assert!(screen.find("row-24") < screen.find("$ echo later"), "{screen}");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn consecutive_cache_warms_share_one_notice() {
    local(async {
        let ui = start(Options { settings: json!({"notices": {"cacheWarming": true}}), ..Options::default() }).await;
        for (cost, note) in [(0.01, None), (0.02, None), (0.5, Some("extension override"))] {
            let mut usage = pi_ai::Usage::default();
            usage.cost.total = cost;
            ui.session().session_manager().append_usage("cache_warm", "local", "tiny", &usage, note).unwrap();
        }
        ui.submit("/reload").await;
        ui.wait_for("Cache warmed (extension override): $0.500").await;
        let history = ui.history();
        assert_eq!(history.matches("Cache warmed").count(), 2, "{history}");
        assert!(history.contains(" Cache warmed: $0.030"), "{history}");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn custom_editor_completes_slash_commands() {
    local(async {
        let extension = r#"import { CustomEditor } from "@earendil-works/pi-coding-agent";
export default function (pi) {
    pi.on("session_start", (_event, ctx) => {
        ctx.ui.setEditorComponent((...args) => new class extends CustomEditor {
            renderTopBorder() { return "CUSTOM-EDITOR"; }
        }(...args));
    });
}"#;
        let ui = start(Options { files: vec![(".pi/extensions/editor.ts", extension)], ..Options::default() }).await;
        ui.wait_for("CUSTOM-EDITOR").await;
        ui.send("/sett").await;
        ui.wait_for("Open settings menu").await;
        ui.send("\t").await;
        ui.wait_until("command applied", |ui| ui.screen().contains("/settings")).await;
    })
    .await;
}

/// The completion list has a row for the `tiny` model, which the footer names too.
fn lists_tiny(ui: &Ui) -> bool {
    ui.screen().lines().any(|line| line.starts_with("  tiny ") || line.starts_with("\u{2192} tiny "))
}

/// Replacing the provider or the editor, as the end of extension startup does, once closed the list for good.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_model_list_survives_a_new_provider_and_a_new_editor() {
    local(async {
        let extension = r#"import { CustomEditor } from "@earendil-works/pi-coding-agent";
export default function (pi) {
    const provider = (current) => ({
        getSuggestions: (...args) => current.getSuggestions(...args),
        applyCompletion: (...args) => current.applyCompletion(...args),
    });
    let swaps = 0;
    pi.registerShortcut("f7", { handler: (ctx) => {
        ctx.ui.addAutocompleteProvider(provider);
        ctx.ui.setStatus("swap", `PROVIDER-${++swaps}`);
    } });
    pi.registerShortcut("f8", { handler: (ctx) => {
        ctx.ui.setEditorComponent((...args) => new class extends CustomEditor {
            renderTopBorder() { return "CUSTOM-EDITOR"; }
        }(...args));
    } });
}"#;
        let ui = start(Options { files: vec![(".pi/extensions/swap.ts", extension)], ..Options::default() }).await;
        let selected = |ui: &Ui| ui.screen().lines().find(|line| line.contains('\u{2192}')).map(str::to_string);
        ui.send("/model ").await;
        ui.wait_until("models listed", lists_tiny).await;
        ui.send("\x1b[B").await;
        ui.send("\x1b[B").await;
        ui.settle(50).await;
        let row = selected(&ui);
        assert!(row.is_some(), "{}", ui.screen());

        ui.send("\x1b[18~").await;
        ui.wait_for("PROVIDER-1").await;
        ui.settle(300).await;
        assert_eq!(selected(&ui), row, "the built-in editor: {}", ui.screen());

        ui.send("\x1b[19~").await;
        ui.wait_for("CUSTOM-EDITOR").await;
        ui.wait_until("models listed in the custom editor", lists_tiny).await;
        assert!(ui.screen().contains("/model"), "{}", ui.screen());

        ui.send("\x1b[B").await;
        ui.settle(50).await;
        let row = selected(&ui);
        ui.send("\x1b[18~").await;
        ui.wait_for("PROVIDER-2").await;
        ui.settle(300).await;
        assert_eq!(selected(&ui), row, "the custom editor: {}", ui.screen());
    })
    .await;
}

/// The arguments of an extension command, in the built-in editor and in an extension editor.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_argument_list_follows_edits_and_completions() {
    for custom in [false, true] {
        local(async move {
            let command = r#"const values = (prefix) => prefix.startsWith("use ") ? ["use claude", "use codex"] : ["status", "refresh", "use "];
export default function (pi) {
    pi.registerCommand("router", {
        getArgumentCompletions: (prefix) =>
            values(prefix).filter((value) => value.startsWith(prefix)).map((value) => ({ value, label: `<${value.trim()}>` })),
        handler: async (args, ctx) => ctx.ui.notify(`RAN[${args}]`),
    });
}"#;
            let editor = r#"import { CustomEditor } from "@earendil-works/pi-coding-agent";
export default function (pi) {
    pi.on("session_start", (_event, ctx) => ctx.ui.setEditorComponent((...args) => new class extends CustomEditor {
        renderTopBorder() { return "CUSTOM-EDITOR"; }
    }(...args)));
}"#;
            let mut files = vec![(".pi/extensions/router.ts", command)];
            if custom {
                files.push((".pi/extensions/editor.ts", editor));
            }
            let ui = start(Options { files, ..Options::default() }).await;
            if custom {
                ui.wait_for("CUSTOM-EDITOR").await;
            }
            let shows = async |text: &str| ui.wait_until(&format!("{text}, extension editor: {custom}"), |ui| {
                ui.screen().contains(text)
            }).await;
            let hides = async |text: &str| ui.wait_until(&format!("no {text}, extension editor: {custom}"), |ui| {
                !ui.screen().contains(text)
            }).await;

            ui.send("/rout").await;
            shows("[p]").await;
            ui.send("\t").await;
            shows("  <status>").await;
            ui.send("\r").await;
            shows("RAN[]").await;

            for key in ["/", "r", "o", "u", "t", "e", "r", "\x1b", " "] {
                ui.send(key).await;
                ui.settle(20).await;
            }
            shows("  <refresh>").await;
            ui.send("st").await;
            hides("<refresh>").await;
            shows("\u{2192} <status>").await;
            ui.send("\x17").await;
            shows("  <refresh>").await;

            ui.send("u").await;
            hides("<refresh>").await;
            ui.send("\t").await;
            shows("  <use codex>").await;
            ui.send("\x1b[A").await;
            shows("\u{2192} <use codex>").await;
            ui.send("\t").await;
            hides("<use codex>").await;
            ui.undo().await;
            shows("  <use codex>").await;
            ui.send("cl").await;
            hides("<use codex>").await;
            ui.send("aude").await;
            ui.settle(50).await;
            ui.send("\r").await;
            shows("RAN[use claude]").await;
        })
        .await;
    }
}

/// Providers that answer late, fail, or never answer, in the built-in editor and in an extension editor.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_or_broken_provider_does_not_stop_the_model_list() {
    for custom in [false, true] {
        local(async move {
            let editor = r#"import { CustomEditor } from "@earendil-works/pi-coding-agent";
export default function (pi) {
    pi.on("session_start", (_event, ctx) => ctx.ui.setEditorComponent((...args) => new CustomEditor(...args)));
}"#;
            let provider = r#"let mode = "slow";
export default function (pi) {
    pi.on("session_start", (_event, ctx) => {
        ctx.ui.addAutocompleteProvider((current) => ({
            async getSuggestions(lines, line, col, options) {
                options.signal.addEventListener("abort", () => ctx.ui.setStatus("abort", "SIGNAL-ABORTED"));
                if (options.signal.aborted) return null;
                const [was, text] = [mode, lines[line].slice(0, col)];
                if (text === "/" && was === "fails") throw new Error("PROVIDER-FAILED");
                if (text === "/" && was === "hangs") return new Promise(() => {});
                await new Promise((resolve) => setTimeout(resolve, 80));
                return current.getSuggestions(lines, line, col, options);
            },
            applyCompletion: (...args) => current.applyCompletion(...args),
        }));
        ctx.ui.setStatus("ready", "READY-slow");
    });
    pi.registerShortcut("f7", { handler: (ctx) => {
        mode = mode === "slow" ? "fails" : "hangs";
        ctx.ui.setStatus("ready", `READY-${mode}`);
    } });
}"#;
            let mut files = vec![(".pi/extensions/slow.ts", provider)];
            if custom {
                files.push((".pi/extensions/editor.ts", editor));
            }
            let ui = start(Options { files, ..Options::default() }).await;
            for mode in ["READY-slow", "READY-fails", "READY-hangs"] {
                ui.wait_for(mode).await;
                ui.send("/").await;
                ui.settle(20).await;
                for key in ["m", "o", "d", "e", "l", " "] {
                    ui.send(key).await;
                }
                ui.wait_until(&format!("{mode}: models listed, extension editor: {custom}"), lists_tiny).await;
                ui.send("\x1b").await;
                ui.wait_until("the list closes", |ui| !lists_tiny(ui)).await;
                ui.send("\x15").await;
                ui.send("\x1b[18~").await;
            }
            assert!(ui.screen().contains("SIGNAL-ABORTED"), "{}", ui.screen());
        })
        .await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn custom_editor_uses_extension_autocomplete_providers() {
    local(async {
        let extension = r#"import { CustomEditor } from "@earendil-works/pi-coding-agent";
const provider = (trigger, typed, value, description) => (current) => ({
    triggerCharacters: [trigger],
    async getSuggestions(lines, line, col, options) {
        if (lines[line].slice(0, col).endsWith(typed)) {
            return { items: [{ value, label: value, description }], prefix: typed };
        }
        return current.getSuggestions(lines, line, col, options);
    },
    applyCompletion: (...args) => current.applyCompletion(...args),
});
export default function (pi) {
    pi.on("session_start", (_event, ctx) => {
        ctx.ui.addAutocompleteProvider(provider("%", "%co", "%color", "BEFORE-EDITOR"));
        ctx.ui.setEditorComponent((...args) => new class extends CustomEditor {
            renderTopBorder() { return "CUSTOM-EDITOR"; }
        }(...args));
    });
    pi.registerCommand("more", { handler: async (_args, ctx) => {
        ctx.ui.addAutocompleteProvider(provider("~", "~ti", "~ticket", "AFTER-EDITOR"));
        ctx.ui.notify("MORE-READY");
    } });
}"#;
        let ui = start(Options { files: vec![(".pi/extensions/editor.ts", extension)], ..Options::default() }).await;
        ui.wait_for("CUSTOM-EDITOR").await;
        ui.send("%co").await;
        ui.wait_for("BEFORE-EDITOR").await;
        ui.send("\t").await;
        ui.wait_until("first provider applied", |ui| ui.screen().contains("%color")).await;
        ui.send("\x15").await;
        ui.send("/more").await;
        ui.wait_for("[p]").await;
        ui.send("\t").await;
        ui.send("\r").await;
        ui.wait_for("MORE-READY").await;
        ui.send("~ti").await;
        ui.wait_for("AFTER-EDITOR").await;
        ui.send("\t").await;
        ui.wait_until("second provider applied", |ui| ui.screen().contains("~ticket")).await;
        ui.send("\x15").await;
        ui.send("/sett").await;
        ui.wait_for("Open settings menu").await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn extension_autocomplete_custom_and_overlay_handles() {
    local(async {
        let ui = start(Options { files: vec![(".pi/extensions/gaps.ts", EXTENSION)], ..Options::default() }).await;
        // session_start runs after the UI starts; typing earlier would miss the provider.
        ui.wait_for("AUTOCOMPLETE-READY").await;
        ui.send("say %co").await;
        ui.wait_for("EXT-COMPLETION").await;
        ui.send("\t").await;
        ui.wait_until("completion applied", |ui| ui.screen().contains("say %color")).await;
        ui.send("\x03").await;

        ui.submit("/broken").await;
        ui.wait_for("custom rejected: factory boom").await;
        assert!(!ui.history().contains("custom resolved"));

        ui.submit("/overlay").await;
        ui.wait_for("overlay closed false true").await;
        assert!(!ui.screen().contains("OVERLAY-BODY"));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_self_framed_tool_renderer_draws_without_the_box() {
    local(async {
        let responses = vec![FauxResponse::tool_call("call-1", "selfie", json!({})), FauxResponse::text("All done")];
        let files = vec![(".pi/extensions/gaps.ts", EXTENSION)];
        let ui = start(Options { responses, files, ..Options::default() }).await;
        ui.submit("draw").await;
        ui.wait_for("All done").await;
        let history = ui.history();
        assert!(history.lines().any(|line| line.starts_with("SELF-CALL")), "{history}");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fullscreen_keeps_dynamic_extension_tools_live_outside_the_viewport() {
    local(async {
        let extension = r#"import { Type } from "typebox";
export default function (pi) {
    let draws = 0;
    pi.registerTool({
        name: "live", label: "Live", description: "Live row", parameters: Type.Object({}), renderShell: "self",
        renderCall: () => ({ render: () => Array(1 + draws++ % 2).fill("LIVE-ROW") }),
        async execute() { return { content: [{ type: "text", text: "done" }], details: {} }; },
    });
}"#;
        let responses = vec![
            FauxResponse::tool_call("call-1", "live", json!({})),
            FauxResponse::text(format!("{}end of reply", "line\n".repeat(100))),
        ];
        let ui = start(Options {
            responses,
            files: vec![(".pi/extensions/live.ts", extension)],
            tui_mode: pi_coding_agent::settings::schema::TuiMode::Fullscreen,
            ..Options::default()
        })
        .await;
        ui.submit("draw").await;
        ui.wait_for("end of reply").await;
        assert!(!ui.screen().contains("LIVE-ROW"));
        let tui = ui.mode.tui();
        let top = || {
            tui.render_now(false).unwrap();
            tui.viewport_top()
        };
        assert_eq!(top().abs_diff(top()), 1, "follow-end tracks the offscreen tool's changing height");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn import_of_a_session_whose_folder_is_gone_offers_the_current_folder() {
    local(async {
        let ui = start(Options::default()).await;
        let file = ui.agent_dir.parent().unwrap().join("moved.jsonl");
        let header = json!({"type": "session", "version": 3, "id": "0199a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b",
            "timestamp": "2026-01-02T03:04:05.678Z", "cwd": "/nonexistent/pi-gone"});
        std::fs::write(&file, format!("{header}\n")).unwrap();
        ui.submit(&format!("/import {}", file.display())).await;
        ui.wait_for("Replace current session with").await;
        ui.send("\r").await;
        ui.wait_for("Session cwd not found").await;
        ui.send("\r").await;
        ui.wait_for("Session imported from:").await;
        assert_ne!(ui.session().cwd(), std::path::Path::new("/nonexistent/pi-gone"));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn model_command_refreshes_catalogs_before_the_selector() {
    local(async {
        let ui = start(Options::default()).await;
        ui.submit("/model no-such-model").await;
        ui.wait_for("Only showing models from configured providers").await;
        let refreshed = |ui: &crate::interactive::harness::Ui| ui.screen().contains("Model catalogs refreshed.");
        ui.wait_until("selector refresh", refreshed).await;
        ui.send("\x1b").await;
        ui.wait_until("selector closed", |ui| !refreshed(ui)).await;
        ui.submit("/scoped-models").await;
        ui.wait_until("scoped models refresh", refreshed).await;
    })
    .await;
}
