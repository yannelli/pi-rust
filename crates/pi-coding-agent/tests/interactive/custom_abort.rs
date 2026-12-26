//! `ctx.ui.custom(factory, { signal })` (#489): an aborted signal mounts nothing, and an abort
//! closes the shown component, restores the editor, and resolves the call with `undefined`.

use pi_tui::program_status::BlockedKind;

use crate::interactive::extension_dialogs::reports_blocked;
use crate::interactive::harness::{Options, Ui, local, start};

const EXTENSION: &str = r#"import { appendFileSync } from "node:fs";
export default function (pi) {
	const view = (ctx, text, onKey) => ({
		render: () => [text], invalidate() {}, handleInput: onKey,
		dispose: () => appendFileSync(`${ctx.cwd}/disposed.txt`, `${text}\n`),
	});
	pi.registerCommand("pre-aborted", { handler: async (_args, ctx) => {
		const controller = new AbortController();
		controller.abort();
		let built = false;
		const result = await ctx.ui.custom(() => {
			built = true;
			return view(ctx, "NEVER", () => {});
		}, { signal: controller.signal });
		ctx.ui.notify(`pre ${result} built ${built}`);
	} });
	pi.registerCommand("abort-shown", { handler: async (_args, ctx) => {
		const controller = new AbortController();
		ctx.ui.setEditorText("draft");
		const result = await ctx.ui.custom((_tui, _theme, _keys, done) => view(ctx, "SHOWN", (data) => {
			appendFileSync(`${ctx.cwd}/keys.txt`, data);
			if (data === "a") controller.abort();
			else if (data === "d") done("late");
		}), { signal: controller.signal, blocked: { kind: "question", message: "Wait?" } });
		ctx.ui.notify(`shown ${result}`);
	} });
	pi.registerCommand("abort-overlay", { handler: async (_args, ctx) => {
		const controller = new AbortController();
		const result = await ctx.ui.custom(() => view(ctx, "FLOATING", (data) => {
			if (data === "a") controller.abort();
		}), { overlay: true, signal: controller.signal, blocked: { kind: "question", message: "Float?" } });
		ctx.ui.notify(`overlay ${result}`);
	} });
	pi.registerCommand("abort-pending", { handler: async (_args, ctx) => {
		const controller = new AbortController();
		let release;
		const gate = new Promise((resolve) => { release = resolve; });
		const result = ctx.ui.custom(async () => {
			controller.abort();
			await gate;
			return view(ctx, "LATE", () => {});
		}, { signal: controller.signal });
		ctx.ui.notify(`pending ${await result}`);
		release();
	} });
}
"#;

fn showing(ui: &Ui, text: &str) -> bool {
    ui.screen().contains(text)
}

fn file(ui: &Ui, name: &str) -> String {
    std::fs::read_to_string(ui.cwd().join(name)).unwrap_or_default()
}

async fn start_ui() -> Ui {
    start(Options { files: vec![(".pi/extensions/abort.ts", EXTENSION)], ..Options::default() }).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_aborted_signal_mounts_no_custom_component() {
    local(async {
        let ui = start_ui().await;
        ui.submit("/pre-aborted").await;
        ui.wait_for("pre undefined built false").await;
        assert!(!showing(&ui, "NEVER"), "{}", ui.screen());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_abort_closes_the_shown_component_and_restores_the_editor() {
    local(async {
        let ui = start_ui().await;
        let wait = Some((BlockedKind::Question, "Wait?"));
        ui.submit("/abort-shown").await;
        ui.wait_until("component", |ui| showing(ui, "SHOWN") && reports_blocked(ui, wait)).await;
        ui.send("a").await;
        ui.wait_for("shown undefined").await;
        ui.wait_until("editor restored", |ui| !showing(ui, "SHOWN") && showing(ui, "draft")).await;
        assert!(reports_blocked(&ui, None), "the blocked status is cleared");
        assert_eq!(file(&ui, "disposed.txt"), "SHOWN\n");
        // Keys reach the editor, not the closed component.
        ui.send("d").await;
        ui.wait_until("typed into the editor", |ui| showing(ui, "draftd")).await;
        assert_eq!(file(&ui, "keys.txt"), "a");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_abort_removes_a_custom_overlay() {
    local(async {
        let ui = start_ui().await;
        let float = Some((BlockedKind::Question, "Float?"));
        ui.submit("/abort-overlay").await;
        ui.wait_until("overlay", |ui| showing(ui, "FLOATING") && reports_blocked(ui, float)).await;
        ui.send("a").await;
        ui.wait_for("overlay undefined").await;
        ui.wait_until("overlay removed", |ui| !showing(ui, "FLOATING")).await;
        assert!(reports_blocked(&ui, None), "the blocked status is cleared");
        assert_eq!(file(&ui, "disposed.txt"), "FLOATING\n");
        assert!(!ui.mode.tui().has_overlay());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_abort_while_the_factory_runs_resolves_at_once_and_discards_the_component() {
    local(async {
        let ui = start_ui().await;
        ui.submit("/abort-pending").await;
        ui.wait_for("pending undefined").await;
        ui.wait_until("late component disposed", |ui| file(ui, "disposed.txt") == "LATE\n").await;
        ui.settle(200).await;
        assert!(!showing(&ui, "LATE"), "{}", ui.screen());
    })
    .await;
}
