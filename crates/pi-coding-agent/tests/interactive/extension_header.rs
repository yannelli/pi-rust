//! Extension headers in the interactive mode: expansion, the live theme, reloads.

use crate::interactive::harness::{Options, Ui, local, start};
use crate::theme_tui::run_in_child;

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
