//! A read-only `pi.*` action publishes no registry snapshot; an action after a registration in the
//! same tick publishes it once, so Rust sees the registration (#488).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use pi_js::{HostFunction, HostValue, JsError};
use serde_json::json;

use super::session_entries_tests::{last_custom, start_with};

const EXTENSION: &str = r#"export default function (pi) {
	const tool = (name) => ({ name, description: name, parameters: { type: "object", properties: {} }, execute: async () => ({ content: [] }) });
	pi.registerTool(tool("probe"));
	pi.registerCommand("read", { handler: async () => {
		for (let call = 0; call < 10; call += 1) {
			pi.getSettings();
			pi.getSessionName();
			pi.getActiveTools();
			pi.getAllTools();
			pi.getCommands();
			pi.getThinkingLevel();
			pi.getPendingNamespaces();
		}
	} });
	pi.registerCommand("register", { handler: async () => {
		pi.registerTool(tool("late"));
		const listed = pi.getAllTools().some((info) => info.name === "late");
		pi.getSettings();
		pi.appendEntry("late", { listed });
	} });
}
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_only_actions_publish_no_registry() {
    let root = tempfile::tempdir().unwrap();
    let (runner, session) = start_with(root.path(), "faux-registry-flush", EXTENSION).await;

    let published = Arc::new(AtomicUsize::new(0));
    let (host, counted) = (Arc::downgrade(&runner), published.clone());
    let counting = HostFunction::sync(move |args| {
        let runner = host.upgrade().ok_or_else(|| JsError::new("The extension host has shut down"))?;
        if args.first().and_then(HostValue::as_str) == Some("registry") {
            counted.fetch_add(1, Ordering::SeqCst);
        }
        super::ops::dispatch_sync(&runner, args)
    });
    runner.js().register_host_function("ext.sync", counting);

    session.prompt("/read", Vec::new()).await.unwrap();
    assert_eq!(published.load(Ordering::SeqCst), 0, "reads publish nothing");

    session.prompt("/register", Vec::new()).await.unwrap();
    assert_eq!(last_custom(&session, "late"), Some(json!({"listed": true})));
    assert_eq!(published.load(Ordering::SeqCst), 1, "the registration publishes once");
}
