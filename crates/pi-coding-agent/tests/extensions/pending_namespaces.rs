//! `pi.registerPendingNamespace()` and `pi.getPendingNamespaces()` (upstream `agent-session-codemode.test.ts`):
//! codemode lists a pending namespace as connecting, and a script's call to one of its tools waits for it.

use std::time::Duration;

use pi_ai::providers::faux::FauxResponse;
use pi_ai::{ContentBlock, Message, ToolResultMessage};
use serde_json::{Value, json};

use crate::agent_session::tool_support::prompt_section;
use crate::extensions::harness::{Harness, Setup, harness};
use crate::extensions::mcp_fake::{Fake, FakeOptions};

/// `lab`, pending until `open_lab` registers `lab__echo`, or until `break_lab` rejects its `ready`.
const LAB: &str = r#"import { Type } from "typebox";
export default function (pi) {
	const lab = { name: "lab", description: "Lab tools" };
	let open, fail;
	pi.registerPendingNamespace(lab, new Promise((resolve, reject) => { open = resolve; fail = reject; }));
	const tool = (name, execute, extra = {}) => ({
		name, label: name, description: name, parameters: Type.Object({}), exposure: "codemode", execute, ...extra,
	});
	pi.registerTool(tool("open_lab", async () => {
		pi.registerTool(tool("lab__echo", async (_id, params) => ({ content: [{ type: "text", text: `echo: ${params.text}` }] }),
			{ parameters: Type.Object({ text: Type.String() }), namespace: lab }));
		open();
		return { content: [{ type: "text", text: "opened" }] };
	}));
	pi.registerTool(tool("break_lab", async () => {
		fail(new Error("lab broke"));
		return { content: [{ type: "text", text: "broken" }] };
	}));
}
"#;

async fn run_script(source: &str, code: &str) -> Harness {
    let setup = Setup {
        files: vec![("lab.ts", source.into())],
        load: vec!["lab.ts"],
        responses: vec![FauxResponse::tool_call("c1", "codemode", json!({ "code": code })), FauxResponse::text("done")],
        settings: json!({ "defaultTools": ["codemode"] }),
        ..Setup::default()
    };
    let h = harness(setup).await;
    h.session.prompt("go", Vec::new()).await.unwrap();
    h
}

fn codemode_result(h: &Harness) -> ToolResultMessage {
    let mut results = h.session.messages().into_iter().filter_map(|message| match message {
        Message::ToolResult(result) if result.tool_name == "codemode" => Some(result),
        _ => None,
    });
    results.next_back().expect("a codemode result")
}

fn text(result: &ToolResultMessage) -> String {
    result.content.iter().filter_map(ContentBlock::as_text).collect::<Vec<_>>().join("\n")
}

fn rows(result: &ToolResultMessage) -> Vec<(String, String)> {
    let calls = result.details.as_ref().unwrap()["calls"].as_array().unwrap().clone();
    calls.iter().map(|row| (row["name"].as_str().unwrap().into(), row["status"].as_str().unwrap().into())).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_a_pending_namespace_as_connecting_and_a_scripts_call_to_its_tool_waits_for_the_tool() {
    // The call starts before the tool exists and waits for it.
    let code = r#"const echoed = tools.lab.echo({ text: "hi" }); await tools.open_lab({}); return await echoed;"#;
    let h = run_script(LAB, code).await;

    let section = prompt_section(&h.session, "codemode").unwrap();
    assert!(
        section.contains(
            "\n- lab (connecting: its tools are not listed yet; a call to one by name waits for it): Lab tools"
        ),
        "{section}"
    );
    let result = codemode_result(&h);
    assert!(!result.is_error, "{}", text(&result));
    assert_eq!(text(&result).lines().last(), Some("echo: hi"));
    // The waiting call shows from the start.
    assert_eq!(rows(&result), [("lab__echo".into(), "ok".into()), ("open_lab".into(), "ok".into())]);
    assert!(h.session.pending_namespaces().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn fails_a_scripts_call_to_a_namespace_whose_ready_rejected() {
    let code = "const run = tools.lab.run({}); await tools.break_lab({}); return await run;";
    let h = run_script(LAB, code).await;

    let result = codemode_result(&h);
    assert!(result.is_error);
    assert!(
        text(&result).contains(r#"Tool "lab__run" is not available: lab failed to connect: lab broke"#),
        "{}",
        text(&result)
    );
    assert_eq!(rows(&result), [("lab__run".into(), "error".into()), ("break_lab".into(), "ok".into())]);
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_declared_namespaces_until_they_settle_and_a_declaration_replaces_one_of_the_same_name() {
    const SOURCE: &str = r#"export default function (pi) {
	let finish, fail;
	pi.registerPendingNamespace({ name: "lab" }, new Promise((resolve) => { finish = resolve; }));
	pi.registerPendingNamespace({ name: "old" }, new Promise(() => {}));
	pi.registerPendingNamespace({ name: "old", description: "Again" }, new Promise((_, reject) => { fail = reject; }));
	pi.registerCommand("settle", { description: "Settle", handler: async (_args, ctx) => {
		const before = pi.getPendingNamespaces().map(({ namespace }) => namespace.description ?? namespace.name);
		finish();
		fail(new Error("gone"));
		await new Promise((resolve) => setTimeout(resolve, 0));
		ctx.ui.notify(JSON.stringify({ before, after: pi.getPendingNamespaces().length }));
	} });
}
"#;
    let h = harness(Setup { files: vec![("lab.ts", SOURCE.into())], load: vec!["lab.ts"], ..Setup::default() }).await;
    let names = |h: &Harness| -> Vec<String> {
        h.session.pending_namespaces().into_iter().map(|pending| pending.namespace.name).collect()
    };
    assert_eq!(names(&h), ["lab", "old"]);

    h.session.prompt("/settle", Vec::new()).await.unwrap();
    let calls = h.ui.calls();
    let report =
        calls.iter().find_map(|call| call.strip_prefix("notify(info): ")).unwrap_or_else(|| panic!("{calls:?}"));
    assert_eq!(serde_json::from_str::<Value>(report).unwrap(), json!({ "before": ["lab", "Again"], "after": 0 }));
    assert!(names(&h).is_empty());
    assert!(h.errors().is_empty(), "{:?}", h.errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_a_connecting_mcp_server_whose_ready_waits_for_it() {
    const SOURCE: &str = r#"export default function (pi) {
	pi.registerCommand("pending", { description: "Pending", handler: async (_args, ctx) => {
		const pending = pi.getPendingNamespaces();
		const names = pending.map(({ namespace }) => namespace.name);
		await Promise.all(pending.map(({ ready }) => ready));
		ctx.ui.notify(JSON.stringify({ names, after: pi.getPendingNamespaces().length }));
	} });
}
"#;
    let fake = Fake::new(FakeOptions { initialize_delay: Some(Duration::from_secs(1)), ..FakeOptions::default() });
    let mcp =
        fake.session_options("docs", json!({ "url": "http://unused.invalid", "exposure": "codemode" }), json!({}));
    let setup = Setup {
        files: vec![("pending.ts", SOURCE.into())],
        load: vec!["pending.ts"],
        mcp: Some(mcp),
        ..Setup::default()
    };
    let h = harness(setup).await;

    h.session.prompt("/pending", Vec::new()).await.unwrap();
    let calls = h.ui.calls();
    let report =
        calls.iter().find_map(|call| call.strip_prefix("notify(info): ")).unwrap_or_else(|| panic!("{calls:?}"));
    assert_eq!(serde_json::from_str::<Value>(report).unwrap(), json!({ "names": ["mcp__docs"], "after": 0 }));
    assert!(h.session.callable_tool_names().contains(&"mcp__docs__search".to_string()));
}
