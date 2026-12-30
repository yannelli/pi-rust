//! Extension headers in the interactive mode: expansion, the live theme, reloads, and the header
//! slot that native and JavaScript extensions share.

use serde_json::json;

use crate::interactive::extensions::native_package;
use crate::interactive::harness::{Options, Ui, Watchdog, local, start};
use crate::theme_tui::run_in_child;

const NATIVE_LIMIT: std::time::Duration = std::time::Duration::from_secs(90);
const CTRL_O: &str = "\x0f";
const BUILTIN: &str = "to show full startup help";

const EXPANDABLE: &str = r#"export default function (pi) {
	let expanded = "unset";
	const header = { render: () => [`JS-HEADER ${expanded}`], invalidate() {}, setExpanded: (value) => { expanded = value; } };
	const show = (ctx) => { expanded = "unset"; ctx.ui.setHeader(() => header); };
	pi.on("session_start", (_event, ctx) => show(ctx));
	pi.registerCommand("js-header", { handler: async (_args, ctx) => show(ctx) });
	pi.registerCommand("collapse", { handler: async (_args, ctx) => ctx.ui.setToolsExpanded(false) });
	pi.registerCommand("builtin", { handler: async (_args, ctx) => ctx.ui.setHeader(undefined) });
}
"#;

async fn shows(ui: &Ui, text: &str) {
    ui.wait_until(text, |ui| ui.screen().contains(text)).await;
}

fn closed_headers(ui: &Ui) -> usize {
    let session = ui.session();
    let entries = session.session_manager().entries().to_vec();
    entries.iter().filter(|entry| entry.raw().get("customType") == Some(&json!("native-closed"))).count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_extension_header_follows_the_expand_state() {
    local(async {
        let files = vec![(".pi/extensions/header.ts", EXPANDABLE)];
        let ui = start(Options { files, ..Options::default() }).await;
        shows(&ui, "JS-HEADER false").await;
        ui.send(CTRL_O).await;
        shows(&ui, "JS-HEADER true").await;
        ui.submit("/js-header").await;
        shows(&ui, "JS-HEADER true").await;
        ui.submit("/collapse").await;
        shows(&ui, "JS-HEADER false").await;
        ui.submit("/builtin").await;
        shows(&ui, BUILTIN).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_header_factory_gets_the_live_theme() {
    if run_in_child("interactive::extension_header::a_header_factory_gets_the_live_theme") {
        return;
    }
    const HEADER: &str = r#"export default function (pi) {
	pi.on("session_start", (_event, ctx) => {
		const kept = ctx.ui.theme;
		ctx.ui.setHeader((_tui, theme) => ({ render: () => [`THEME ${theme.name} ${kept.name}`], invalidate() {} }));
	});
	pi.registerCommand("light", { handler: async (_args, ctx) => { ctx.ui.setTheme("light"); } });
}
"#;
    local(async {
        let files = vec![(".pi/extensions/header.ts", HEADER)];
        let ui = start(Options { files, ..Options::default() }).await;
        shows(&ui, "THEME dark dark").await;
        ui.submit("/light").await;
        shows(&ui, "THEME light light").await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn context_reload_drops_the_old_header_and_reads_new_keybindings() {
    if run_in_child("interactive::extension_header::context_reload_drops_the_old_header_and_reads_new_keybindings") {
        return;
    }
    const BEFORE: &str = r#"export default function (pi) {
	pi.on("session_start", (_event, ctx) => ctx.ui.setHeader(() => ({ render: () => ["OLD-HEADER"], invalidate() {} })));
	pi.registerCommand("again", { handler: async (_args, ctx) => { await ctx.reload(); } });
}
"#;
    const AFTER: &str = r#"import { keyText } from "@earendil-works/pi-coding-agent";
export default function (pi) {
	pi.on("session_start", (_event, ctx) => ctx.ui.setWidget("key", [`EXPAND-KEY ${keyText("app.tools.expand")}`]));
}
"#;
    local(async {
        let path = ".pi/extensions/header.ts";
        let ui = start(Options { files: vec![(path, BEFORE)], ..Options::default() }).await;
        shows(&ui, "OLD-HEADER").await;
        std::fs::write(ui.cwd().join(path), AFTER).unwrap();
        std::fs::write(ui.agent_dir.join("keybindings.json"), r#"{"app.tools.expand": "ctrl+y"}"#).unwrap();
        ui.submit("/again").await;
        shows(&ui, "EXPAND-KEY ctrl+y").await;
        ui.wait_until("the built-in header", |ui| {
            let screen = ui.screen();
            screen.contains(BUILTIN) && !screen.contains("OLD-HEADER")
        })
        .await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_native_header_expands_and_the_last_extension_owns_it() {
    let _dog = Watchdog::start("a_native_header_expands_and_the_last_extension_owns_it", NATIVE_LIMIT);
    let files = vec![(".pi/extensions/native/package.json", native_package()), (".pi/extensions/js.ts", EXPANDABLE)];
    local(async {
        let ui = start(Options { files, ..Options::default() }).await;
        shows(&ui, "JS-HEADER false").await;
        ui.submit("/native-header one").await;
        shows(&ui, "NATIVE-HEADER one").await;
        ui.send(CTRL_O).await;
        shows(&ui, "NATIVE-OPEN one").await;
        ui.submit("/native-header two").await;
        shows(&ui, "NATIVE-OPEN two").await;
        ui.send(CTRL_O).await;
        shows(&ui, "NATIVE-HEADER two").await;

        ui.submit("/js-header").await;
        shows(&ui, "JS-HEADER false").await;
        ui.wait_until("ui.closed", |ui| closed_headers(ui) == 1).await;
        ui.submit("/native-header clear").await;
        ui.submit("/native-crash").await;
        ui.wait_for("exited with code 3").await;
        assert!(ui.screen().contains("JS-HEADER false"), "{}", ui.screen());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopped_native_extension_gives_the_header_back() {
    let _dog = Watchdog::start("a_stopped_native_extension_gives_the_header_back", NATIVE_LIMIT);
    let files = vec![(".pi/extensions/native/package.json", native_package())];
    local(async {
        let ui = start(Options { files, ..Options::default() }).await;
        ui.submit("/native-header one").await;
        shows(&ui, "NATIVE-HEADER one").await;
        ui.submit("/native-header clear").await;
        shows(&ui, BUILTIN).await;
        assert_eq!(closed_headers(&ui), 0, "a header the extension removed itself is not reported");
        ui.submit("/native-header two").await;
        shows(&ui, "NATIVE-HEADER two").await;
        assert!(!ui.screen().contains(BUILTIN), "{}", ui.screen());
        ui.submit("/native-crash").await;
        shows(&ui, BUILTIN).await;
    })
    .await;
}
