//! Extensions in the interactive mode: footer statuses, widgets around the editor, commands in
//! the slash menu, dialogs in the editor slot, message and entry renderers, and shortcuts.

use pi_ai::providers::faux::FauxResponse;

use crate::interactive::harness::{Options, Watchdog, local, start};

/// How long a native interactive test may run before the watchdog ends the test process.
const NATIVE_LIMIT: std::time::Duration = std::time::Duration::from_secs(90);

const EXTENSION: &str = r#"import { Text } from "@earendil-works/pi-tui";
export default function (pi) {
	pi.on("session_start", (_event, ctx) => {
		ctx.ui.setStatus("ext", "EXT-STATUS");
		ctx.ui.setWidget("above", ["WIDGET-ABOVE"]);
		ctx.ui.setWidget("below", (_tui, _theme) => new Text("WIDGET-BELOW", 1, 0), { placement: "belowEditor" });
	});
	pi.registerMessageRenderer("card", (message) => new Text(`CARD<${message.content}>`, 1, 0));
	pi.registerEntryRenderer("note", (entry, options) => new Text(`NOTE<${entry.data.color} ${options.expanded}>`, 1, 0));
	pi.registerCommand("pick-color", {
		description: "Pick a color",
		handler: async (_args, ctx) => {
			const color = await ctx.ui.select("Pick a color", ["Red", "Blue"]);
			ctx.ui.notify(`picked ${color}`);
			pi.sendMessage({ customType: "card", content: `UNSET-${color}` });
			pi.sendMessage({ customType: "card", content: color, display: true });
			pi.appendEntry("note", { color });
		},
	});
	pi.registerShortcut("ctrl+shift+k", { description: "Clear widgets", handler: async (ctx) => {
		ctx.ui.setWidget("above", undefined);
		ctx.ui.notify("shortcut ran");
	} });
}
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn extension_ui_shows_in_the_interactive_mode() {
    local(async {
        let ui = start(Options {
            files: vec![(".pi/extensions/ui.ts", EXTENSION)],
            responses: vec![FauxResponse::text("unused")],
            ..Options::default()
        })
        .await;
        ui.wait_for("WIDGET-ABOVE").await;
        ui.wait_for("WIDGET-BELOW").await;
        ui.wait_for("EXT-STATUS").await;
        let screen = ui.screen();
        let rows: Vec<&str> = screen.lines().collect();
        let row = |text: &str| rows.iter().position(|line| line.contains(text)).unwrap();
        assert!(row("WIDGET-ABOVE") < row("WIDGET-BELOW"), "{screen}");

        ui.send("/pick-c").await;
        ui.wait_for("Pick a color").await;
        ui.send("\x03").await;
        ui.submit("/pick-color").await;
        ui.wait_until("selector", |ui| ui.screen().contains("Red") && ui.screen().contains("Blue")).await;
        ui.send("\x1b[B").await;
        ui.send("\r").await;
        ui.wait_for("picked Blue").await;
        ui.wait_for("CARD<Blue>").await;
        ui.wait_for("NOTE<Blue false>").await;
        assert!(!ui.screen().contains("UNSET-"), "a message without display stays hidden: {}", ui.screen());

        ui.send("\x1b[107;6u").await;
        ui.wait_for("shortcut ran").await;
        ui.wait_until("widget removed", |ui| !ui.screen().contains("WIDGET-ABOVE")).await;
        assert!(ui.provider.requests().is_empty());
    })
    .await;
}

const WIDGETS: &str = r#"export default function (pi) {
	pi.on("session_start", (_event, ctx) => {
		for (const name of ["one", "two", "three"]) ctx.ui.setWidget(name, [`${name.toUpperCase()}-HEAD`, "a", "b", "c"]);
		ctx.ui.setWidget("four", ["FOUR-HEAD", "FOUR-BODY", "x", "y"], { placement: "belowEditor" });
	});
}
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn widgets_over_a_third_of_the_rows_collapse_and_toggle() {
    local(async {
        let ui = start(Options { files: vec![(".pi/extensions/widgets.ts", WIDGETS)], ..Options::default() }).await;
        ui.wait_for("FOUR-HEAD +3 lines").await;
        assert!(ui.screen().contains("ONE-HEAD +3 lines"), "{}", ui.screen());
        assert!(!ui.screen().contains("FOUR-BODY"), "{}", ui.screen());

        ui.send("\x1bw").await;
        ui.wait_for("FOUR-BODY").await;
        assert!(!ui.screen().contains("ONE-HEAD +3"), "{}", ui.screen());

        ui.submit("/widgets collapse").await;
        ui.wait_until("collapsed", |ui| !ui.screen().contains("FOUR-BODY")).await;
        ui.submit("/widgets").await;
        ui.wait_until("full view", |ui| ui.screen().contains("FOUR-BODY")).await;
        assert!(ui.screen().contains("four"), "{}", ui.screen());
    })
    .await;
}

const STDERR: &str = r#"export default function (pi) {
	pi.registerCommand("errs", {
		description: "Write to stderr",
		handler: async () => {
			console.error("console %s", "error");
			console.warn("console warn");
			process.stderr.write("raw stderr\n");
		},
	});
}
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn extension_stderr_shows_as_warnings_in_the_chat() {
    local(async {
        let ui = start(Options { files: vec![(".pi/extensions/errs.ts", STDERR)], ..Options::default() }).await;
        ui.submit("/errs").await;
        ui.wait_for("Warning: [errs.ts] console error").await;
        ui.wait_for("Warning: [errs.ts] console warn").await;
        ui.wait_for("Warning: [errs.ts] raw stderr").await;
    })
    .await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn extension_stderr_keeps_its_label_through_a_path_alias() {
    local(async {
        let root = tempfile::tempdir().unwrap();
        let agent_dir = root.path().join("agent");
        let extensions = agent_dir.join("extensions");
        std::fs::create_dir_all(&extensions).unwrap();
        let source = root.path().join("source.ts");
        std::fs::write(&source, STDERR).unwrap();
        std::os::unix::fs::symlink(source, extensions.join("errs.ts")).unwrap();
        let ui = start(Options { agent_dir: Some(agent_dir), ..Options::default() }).await;
        ui.submit("/errs").await;
        ui.wait_for("Warning: [errs.ts] console error").await;
        ui.wait_for("Warning: [errs.ts] console warn").await;
        ui.wait_for("Warning: [errs.ts] raw stderr").await;
    })
    .await;
}

/// `package.json` of the native fixture, which pi runs as a child process.
pub(super) fn native_package() -> &'static str {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native/fixture.mjs");
    let package = serde_json::json!({"name": "native-fixture", "pi": {"native": [{
        "command": env!("CARGO_BIN_EXE_pi"),
        "args": [fixture.display().to_string()],
        "env": {"PI_JS_FORK": "1"},
    }]}});
    Box::leak(package.to_string().into_boxed_str())
}

/// The render width of the first visible line with `prefix`: the number after its last ` at `.
fn drawn_width(screen: &str, prefix: &str) -> Option<usize> {
    let line = screen.lines().find(|line| line.contains(prefix))?;
    line.rsplit(" at ").next()?.split_whitespace().next()?.parse().ok()
}

#[test]
fn native_renderers_draw_tool_rows_messages_and_entries_in_the_transcript() {
    let dog = Watchdog::start("native_renderers_draw_tool_rows_messages_and_entries_in_the_transcript", NATIVE_LIMIT);
    dog.stage("build Tokio runtime");
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let package = native_package();
    runtime.block_on(local(async {
        dog.stage("start");
        let ui = start(Options {
            files: vec![(".pi/extensions/native/package.json", package)],
            responses: vec![
                FauxResponse::tool_call("c1", "native_draw", serde_json::json!({"text": 7})),
                FauxResponse::text("drawn"),
            ],
            ..Options::default()
        })
        .await;
        dog.stage("submit the tool call");
        ui.submit("draw seven").await;
        dog.stage("wait for the result row");
        ui.wait_for("RESULT drew coerced 7 at").await;
        dog.stage("wait for the call row");
        ui.wait_for("CALL ").await;
        let wide = drawn_width(&ui.screen(), "CALL ").expect("a call row with its width");
        assert!((80..100).contains(&wide), "call width {wide}:\n{}", ui.screen());
        dog.stage("resize to 70 columns");
        ui.terminal.borrow_mut().resize(70, 30);
        ui.wait_until("a narrower call row", |ui| drawn_width(&ui.screen(), "CALL ").is_some_and(|width| width < 70))
            .await;
        dog.stage("post the card and the note");
        ui.submit("/native-card").await;
        ui.wait_for("CARD teal card at").await;
        ui.wait_for("NOTE plum at").await;
        let screen = ui.screen();
        assert_eq!(drawn_width(&screen, "CARD teal card at"), Some(70), "{screen}");
        assert!(screen.contains("NOTE plum at 70 closed"), "{screen}");
        dog.stage("quit and shut down the native extension");
        ui.submit("/quit").await;
        ui.wait_until("native session shutdown", |ui| ui.mode.is_exited()).await;
        dog.stage("tear down");
    }));
    dog.stage("drop Tokio runtime");
    drop(runtime);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_native_panel_repaints_after_a_height_only_resize() {
    let package = native_package();
    let _dog = Watchdog::start("a_native_panel_repaints_after_a_height_only_resize", NATIVE_LIMIT);
    local(async {
        let ui =
            start(Options { files: vec![(".pi/extensions/native/package.json", package)], ..Options::default() }).await;
        ui.submit("/native-panel").await;
        ui.wait_until("30 rows", |ui| ui.screen().contains("height 30")).await;
        ui.terminal.borrow_mut().resize(100, 12);
        ui.wait_until("12 rows", |ui| ui.screen().contains("height 12")).await;
        ui.terminal.borrow_mut().resize(60, 12);
        ui.wait_until("60 columns", |ui| ui.screen().contains("width 60 height 12")).await;
    })
    .await;
}

fn entry_type(entry: &pi_coding_agent::session::Entry) -> Option<&str> {
    entry.raw().get("customType").and_then(|kind| kind.as_str())
}

/// The core `anthropic` login of the test: no browser and no request.
struct FakeAnthropic;

#[async_trait::async_trait]
impl pi_ai::auth::OAuthAuth for FakeAnthropic {
    fn name(&self) -> &str {
        "Anthropic (Claude Pro/Max)"
    }

    async fn login(
        &self,
        _: &dyn pi_ai::auth::AuthInteraction,
        _: &pi_ai::auth::LoginOptions,
        _: tokio_util::sync::CancellationToken,
    ) -> pi_ai::auth::AuthResult<pi_ai::auth::OAuthCredential> {
        let expires = pi_ai::now_ms() + 3_600_000;
        Ok(pi_ai::auth::OAuthCredential {
            refresh: "r".into(),
            access: "slot-access".into(),
            expires,
            extra: Default::default(),
        })
    }

    async fn refresh(
        &self,
        credential: &pi_ai::auth::OAuthCredential,
        _: tokio_util::sync::CancellationToken,
    ) -> pi_ai::auth::AuthResult<pi_ai::auth::OAuthCredential> {
        Ok(credential.clone())
    }

    fn to_auth(&self, credential: &pi_ai::auth::OAuthCredential) -> pi_ai::auth::ModelAuth {
        pi_ai::auth::ModelAuth { api_key: Some(credential.access.clone()), ..Default::default() }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_auth_login_runs_the_login_dialog_of_pi() {
    let package = native_package();
    let _dog = Watchdog::start("native_auth_login_runs_the_login_dialog_of_pi", NATIVE_LIMIT);
    let oauth: pi_ai::auth::OAuthLookup = std::sync::Arc::new(|id: &str| {
        (id == "anthropic").then(|| std::sync::Arc::new(FakeAnthropic) as std::sync::Arc<dyn pi_ai::auth::OAuthAuth>)
    });
    local(async {
        let files = vec![(".pi/extensions/native/package.json", package)];
        let ui = start(Options { files, oauth: Some(oauth), ..Options::default() }).await;
        ui.submit("/native-oauth").await;
        ui.submit("/native-login").await;
        let login = |ui: &crate::interactive::harness::Ui| {
            let session = ui.session();
            let manager = session.session_manager();
            let entries = manager.entries();
            let kind = |entry: &&_| entry_type(entry) == Some("native-login");
            entries.iter().find(kind).and_then(|entry| entry.raw().get("data").cloned())
        };
        ui.wait_until("the login result", |ui| login(ui).is_some()).await;
        let data = login(&ui).unwrap();
        assert_eq!(data["slot"], serde_json::json!({"result": true}), "{data}");
        assert_eq!(data["foreign"]["code"], serde_json::json!(-32602), "{data}");
        let store = ui.session().model_runtime().credential_store();
        let stored = store.read("anthropic-2").await.unwrap();
        assert!(
            matches!(stored, Some(pi_ai::auth::Credential::OAuth(ref credential)) if credential.access == "slot-access"),
            "{stored:?}"
        );
        assert!(store.read("anthropic").await.unwrap().is_none());
    })
    .await;
}

const DISPLAY: &str = r#"export default function (pi) {
	pi.on("message_display", (event) => {
		pi.appendEntry("display", { messageId: event.messageId, final: event.final, index: event.index });
		return { text: `DISPLAYED ${event.text.toUpperCase()}` };
	});
}
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn message_display_changes_the_shown_text_and_not_the_session() {
    local(async {
        let ui = start(Options {
            files: vec![(".pi/extensions/display.ts", DISPLAY)],
            responses: vec![FauxResponse::text("hello from model")],
            ..Options::default()
        })
        .await;
        ui.submit("hi").await;
        ui.wait_until("the display text", |ui| ui.screen().contains("DISPLAYED HELLO FROM MODEL")).await;
        assert!(!ui.screen().contains("hello from model"), "{}", ui.screen());

        // A redraw at another width uses the cached text and does not ask again.
        ui.terminal.borrow_mut().resize(80, 30);
        ui.settle(200).await;
        assert!(ui.screen().contains("DISPLAYED HELLO FROM MODEL"), "{}", ui.screen());

        let session = ui.session();
        let manager = session.session_manager();
        let entries = manager.entries();
        let assistant = entries
            .iter()
            .find(|entry| matches!(entry.message(), Some(pi_ai::Message::Assistant(_))))
            .expect("assistant entry");
        let Some(pi_ai::Message::Assistant(message)) = assistant.message() else { unreachable!() };
        assert_eq!(message.content, vec![pi_ai::ContentBlock::text("hello from model")]);
        let displays: Vec<_> = entries
            .iter()
            .filter(|entry| entry_type(entry) == Some("display"))
            .map(|entry| entry.raw()["data"].clone())
            .collect();
        let expected = serde_json::json!({"messageId": assistant.id(), "final": true, "index": 0});
        assert_eq!(displays, vec![expected]);
    })
    .await;
}

const BREAKDOWN: &str = r#"export default function (pi) {
	pi.on("agent_end", (_event, ctx) => {
		pi.appendEntry("breakdown", ctx.getContextBreakdown());
	});
}
"#;

/// `ctx.getContextBreakdown()` (pi-rust extension) gives the `/context` parts in order.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn context_breakdown_lists_the_parts_of_the_next_request() {
    local(async {
        let ui = start(Options {
            files: vec![(".pi/extensions/breakdown.ts", BREAKDOWN)],
            responses: vec![FauxResponse::text("breakdown answer")],
            ..Options::default()
        })
        .await;
        ui.submit("hi").await;
        let has_entry = |ui: &crate::interactive::harness::Ui| {
            ui.session().session_manager().entries().iter().any(|entry| entry_type(entry) == Some("breakdown"))
        };
        ui.wait_until("the breakdown entry", has_entry).await;
        let session = ui.session();
        let manager = session.session_manager();
        let entries = manager.entries();
        let entry = entries.iter().find(|entry| entry_type(entry) == Some("breakdown")).expect("entry");
        let data = &entry.raw()["data"];
        let parts = data["parts"].as_array().expect("parts");
        let ids: Vec<_> = parts.iter().map(|part| part["id"].as_str().unwrap_or_default()).collect();
        let expected = [
            "systemPrompt",
            "builtinTools",
            "extensionTools",
            "mcpTools",
            "contextFiles",
            "skills",
            "userMessages",
            "assistantMessages",
            "toolResults",
        ];
        assert_eq!(ids, expected);
        let tokens = |id: &str| parts.iter().find(|part| part["id"] == id).and_then(|part| part["tokens"].as_u64());
        assert!(tokens("systemPrompt") > Some(0) && tokens("builtinTools") > Some(0), "{data}");
        assert!(tokens("userMessages") > Some(0) && tokens("assistantMessages") > Some(0), "{data}");
        let sum: u64 = parts.iter().filter_map(|part| part["tokens"].as_u64()).sum();
        assert_eq!(data["total"].as_u64(), Some(sum));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quiet_startup_still_shows_an_extension_header() {
    const HEADER: &str = r#"import { Text } from "@earendil-works/pi-tui";
export default function (pi) {
	pi.on("session_start", (_event, ctx) => ctx.ui.setHeader(() => new Text("QUIET-HEADER", 1, 0)));
	pi.registerCommand("restore-header", { handler: async (_args, ctx) => ctx.ui.setHeader(undefined) });
}
"#;
    local(async {
        let ui = start(Options {
            settings: serde_json::json!({"quietStartup": true}),
            files: vec![(".pi/extensions/header.ts", HEADER)],
            ..Options::default()
        })
        .await;
        ui.wait_for("QUIET-HEADER").await;
        ui.submit("/restore-header").await;
        ui.wait_until("header restored", |ui| !ui.screen().contains("QUIET-HEADER")).await;
    })
    .await;
}

const SIDE_PANEL: &str = r#"import { Text } from "@earendil-works/pi-tui";
export default function (pi) {
    pi.on("session_start", (_event, ctx) => {
        ctx.ui.setSidePanel((_tui, _theme) => new Text("SIDE-PANEL", 1, 0));
        ctx.ui.setBottomBar((_tui, _theme) => new Text("BOTTOM-BAR", 1, 0));
    });
    pi.registerCommand("clear-slots", {
        description: "Clear both layout slots",
        handler: async (_args, ctx) => {
            ctx.ui.setSidePanel(undefined);
            ctx.ui.setBottomBar(undefined);
        },
    });
}
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn side_panel_and_bottom_bar_appear_in_fullscreen_mode() {
    local(async {
        let ui = start(Options {
            files: vec![(".pi/extensions/slots.ts", SIDE_PANEL)],
            tui_mode: pi_coding_agent::settings::schema::TuiMode::Fullscreen,
            ..Options::default()
        })
        .await;
        ui.wait_for("SIDE-PANEL").await;
        ui.wait_for("BOTTOM-BAR").await;
        let screen = ui.screen();
        // The bottom bar must appear below the side panel row in the rendered output.
        let rows: Vec<&str> = screen.lines().collect();
        let row = |text: &str| rows.iter().position(|line| line.contains(text));
        let panel_row = row("SIDE-PANEL").expect("SIDE-PANEL visible");
        let bar_row = row("BOTTOM-BAR").expect("BOTTOM-BAR visible");
        assert!(bar_row > panel_row, "bottom bar must be below the side panel: {screen}");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn side_panel_and_bottom_bar_clear_when_unset() {
    local(async {
        let ui = start(Options {
            files: vec![(".pi/extensions/slots.ts", SIDE_PANEL)],
            tui_mode: pi_coding_agent::settings::schema::TuiMode::Fullscreen,
            ..Options::default()
        })
        .await;
        ui.wait_for("SIDE-PANEL").await;
        ui.submit("/clear-slots").await;
        ui.wait_until("slots cleared", |ui| !ui.screen().contains("SIDE-PANEL") && !ui.screen().contains("BOTTOM-BAR"))
            .await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn side_panel_and_bottom_bar_absent_in_regular_mode() {
    local(async {
        // In regular mode the slots are built but their containers stay empty.
        let ui = start(Options {
            files: vec![(".pi/extensions/slots.ts", SIDE_PANEL)],
            tui_mode: pi_coding_agent::settings::schema::TuiMode::Regular,
            ..Options::default()
        })
        .await;
        // Wait long enough that the extension session_start has run.
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let screen = ui.screen();
        assert!(!screen.contains("SIDE-PANEL"), "side panel must not appear in regular mode: {screen}");
        assert!(!screen.contains("BOTTOM-BAR"), "bottom bar must not appear in regular mode: {screen}");
    })
    .await;
}

/// A side panel that fills whatever width it is drawn at, like a bordered sidebar, at a fixed
/// column count.
const FILLING_SIDE_PANEL: &str = r#"const fill = (width) => "[" + "=".repeat(Math.max(0, width - 2)) + "]";
export default function (pi) {
    pi.on("session_start", (_event, ctx) => {
        ctx.ui.setSidePanel((_tui, _theme) => ({ render: (drawWidth) => [fill(drawWidth)] }), { width: 20 });
    });
}
"#;

/// The same panel without a width, which takes the default share of the terminal.
const FILLING_SIDE_PANEL_NO_WIDTH: &str = r#"const fill = (width) => "[" + "=".repeat(Math.max(0, width - 2)) + "]";
export default function (pi) {
    pi.on("session_start", (_event, ctx) => {
        ctx.ui.setSidePanel((_tui, _theme) => ({ render: (drawWidth) => [fill(drawWidth)] }));
    });
}
"#;

/// The column of the panel's left edge in the first row that draws it, or `None`.
fn side_panel_column(screen: &str) -> Option<usize> {
    screen.lines().find(|line| line.contains("[==="))?.find("[===")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_filling_side_panel_is_drawn_at_the_requested_width() {
    local(async {
        let ui = start(Options {
            files: vec![(".pi/extensions/slots.ts", FILLING_SIDE_PANEL)],
            tui_mode: pi_coding_agent::settings::schema::TuiMode::Fullscreen,
            ..Options::default()
        })
        .await;
        ui.wait_for("[===").await;
        // A 100 column terminal: a 20 column panel leaves the transcript 80 columns.
        ui.wait_until("panel at column 80", |ui| side_panel_column(&ui.screen()) == Some(80)).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_filling_side_panel_without_width_takes_a_share_of_the_terminal() {
    local(async {
        let ui = start(Options {
            files: vec![(".pi/extensions/slots.ts", FILLING_SIDE_PANEL_NO_WIDTH)],
            tui_mode: pi_coding_agent::settings::schema::TuiMode::Fullscreen,
            ..Options::default()
        })
        .await;
        ui.wait_for("[===").await;
        // The default share is 30% of the 100 column terminal.
        ui.wait_until("panel at column 70", |ui| side_panel_column(&ui.screen()) == Some(70)).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shared_side_panel_keeps_its_share_when_the_terminal_resizes() {
    local(async {
        let ui = start(Options {
            files: vec![(".pi/extensions/slots.ts", FILLING_SIDE_PANEL_NO_WIDTH)],
            tui_mode: pi_coding_agent::settings::schema::TuiMode::Fullscreen,
            ..Options::default()
        })
        .await;
        ui.wait_for("[===").await;
        ui.wait_until("panel at column 70", |ui| side_panel_column(&ui.screen()) == Some(70)).await;
        ui.terminal.borrow_mut().resize(60, 30);
        // The share follows the terminal: 30% of 60 columns.
        ui.wait_until("panel at column 42", |ui| side_panel_column(&ui.screen()) == Some(42)).await;
    })
    .await;
}

const HAND_OVER: &str = r#"export default function (pi) {
	pi.registerCommand("bad-hand-over", { handler: (_args, ctx) => ctx.shutdown({ then: { args: [] } }) });
	pi.registerCommand("hand-over", {
		handler: (_args, ctx) => ctx.shutdown({ then: { command: "next-program", args: ["--flag"], env: { KEY: "value" } } }),
	});
}
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_with_then_leaves_the_program_for_the_end_of_the_process() {
    use pi_coding_agent::platform::process::{NextProgram, take_next};
    local(async {
        let ui = start(Options { files: vec![(".pi/extensions/hand-over.ts", HAND_OVER)], ..Options::default() }).await;
        ui.submit("/bad-hand-over").await;
        ui.wait_for("ctx.shutdown: invalid then").await;
        assert!(!ui.mode.is_exited());
        ui.submit("/hand-over").await;
        ui.wait_until("exit", |ui| ui.mode.is_exited()).await;
        let expected = NextProgram {
            command: "next-program".into(),
            args: vec!["--flag".into()],
            env: [("KEY".to_string(), "value".to_string())].into(),
        };
        assert_eq!(take_next(), Some(expected));
    })
    .await;
}

const LATER_SHORTCUT: &str = r#"export default function (pi) {
	pi.registerCommand("add-shortcut", {
		handler: async () => pi.registerShortcut("left", { when: "emptyEditor", handler: (ctx) => ctx.ui.notify("left ran") }),
	});
}
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_later_empty_editor_shortcut_leaves_the_key_to_the_editor_while_it_has_text() {
    local(async {
        let ui =
            start(Options { files: vec![(".pi/extensions/shortcut.ts", LATER_SHORTCUT)], ..Options::default() }).await;
        ui.submit("/add-shortcut").await;
        ui.wait_until("shortcut", |ui| ui.session().extension_runner().is_some_and(|r| !r.shortcuts().0.is_empty()))
            .await;
        assert!(ui.session().extension_runner().unwrap().shortcuts().1.is_empty(), "no conflict with the cursor key");
        ui.send("ac").await;
        ui.send("\x1b[D").await;
        ui.send("b").await;
        ui.wait_for("abc").await;
        assert!(!ui.screen().contains("left ran"), "{}", ui.screen());
        ui.send("\x03").await;
        ui.wait_until("empty editor", |ui| !ui.screen().contains("abc")).await;
        ui.send("\x1b[D").await;
        ui.wait_for("left ran").await;
    })
    .await;
}
