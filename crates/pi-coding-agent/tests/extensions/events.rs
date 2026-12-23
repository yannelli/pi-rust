//! Extension events with their upstream payloads and return semantics.

use pi_ai::providers::faux::FauxResponse;
use pi_ai::{Message, StopReason, UserContent};
use pi_coding_agent::messages::{CustomMessage, CustomRole};
use serde_json::{Value, json};

use crate::extensions::harness::{Setup, eventually, harness};

/// An extension tool `probe` that echoes its `text` argument.
const PROBE_TOOL: &str = r#"
	pi.registerTool({
		name: "probe", label: "Probe", description: "Echo", parameters: Type.Object({ text: Type.String() }),
		async execute(_id, params) { return { content: [{ type: "text", text: `echo ${params.text}` }], details: {} }; },
	});
"#;

fn with_probe(body: &str) -> String {
    format!("import {{ Type }} from \"typebox\";\nexport default function (pi) {{\n{PROBE_TOOL}\n{body}\n}}\n")
}

fn text_of(value: &Value) -> String {
    match &value["content"] {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks.iter().filter_map(|block| block["text"].as_str()).collect(),
        _ => String::new(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_events_arrive_in_order() {
    let body = r#"
	const seen = [];
	const types = ["session_start", "input", "before_agent_start", "agent_start", "turn_start", "tool_call",
		"tool_execution_start", "tool_execution_end", "tool_result", "turn_end", "agent_end"];
	for (const type of types) pi.on(type, (event) => { seen.push(event.type === "turn_end" ? `turn_end:${event.turnIndex}` : event.type); });
	pi.on("agent_start", (_, ctx) => { seen.push(`idle=${ctx.isIdle()}`); });
	pi.on("agent_settled", (_, ctx) => { seen.push(`agent_settled:idle=${ctx.isIdle()}`); });
	pi.on("message_end", (event) => { seen.push(`message_end:${event.message.role}`); });
	pi.registerCommand("seen", { handler: async (_args, ctx) => ctx.ui.notify(seen.join(" ")) });
"#;
    let h = harness(Setup {
        files: vec![("events.ts", with_probe(body))],
        load: vec!["events.ts"],
        responses: vec![FauxResponse::tool_call("c1", "probe", json!({"text": "a"})), FauxResponse::text("done")],
        ..Setup::default()
    })
    .await;
    h.session.prompt("go", Vec::new()).await.unwrap();
    h.session.prompt("/seen", Vec::new()).await.unwrap();
    // Upstream runs `tool_call` and `tool_result` inside the tool execution events.
    let expected = "session_start input before_agent_start agent_start idle=false turn_start message_end:system \
        message_end:user message_end:assistant tool_execution_start tool_call tool_result tool_execution_end \
        message_end:toolResult turn_end:0 turn_start message_end:assistant turn_end:1 agent_end agent_settled:idle=true";
    assert_eq!(h.ui.calls(), vec![format!("notify(info): {expected}")]);
    assert_eq!(h.errors(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn before_agent_start_and_context_change_what_the_model_sees() {
    let body = r#"
	pi.on("before_agent_start", (event) => ({
		systemPrompt: `${event.systemPrompt}\nEXTRA RULES`,
		message: { customType: "hint", content: `hint for ${event.prompt}`, display: false },
	}));
	pi.on("context", (event) => ({
		messages: event.messages.map((message) =>
			message.role === "user" && typeof message.content === "string" ? { ...message, content: message.content.toUpperCase() } : message),
	}));
"#;
    let h = harness(Setup {
        files: vec![("context.ts", with_probe(body))],
        load: vec!["context.ts"],
        responses: vec![FauxResponse::text("ok")],
        ..Setup::default()
    })
    .await;
    h.session.prompt("question", Vec::new()).await.unwrap();
    let request = h.provider.requests().pop().expect("request");
    let system: Vec<String> = request
        .messages
        .iter()
        .filter(|message| message.role() == "system")
        .map(|message| text_of(&serde_json::to_value(message).unwrap()))
        .chain(request.system_prompt.clone())
        .collect();
    assert!(system.iter().any(|text| text.ends_with("\nEXTRA RULES")), "{system:?}");
    let texts: Vec<String> = request.messages.iter().map(|m| text_of(&serde_json::to_value(m).unwrap())).collect();
    assert!(texts.contains(&"hint for question".to_string()), "{texts:?}");
    let transcript = h.transcript();
    assert!(
        transcript.contains(&"user: question".to_string()),
        "context edits stay out of the session: {transcript:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn resources_discover_context_entries_are_listed_or_found_with_tool_search() {
    let body = r#"
	pi.on("resources_discover", () => ({
		contextEntries: [
			{ kind: "agent", name: "reviewer", description: "Reviews a diff and lists bugs.", usage: "Call the subagent tool with agent \"reviewer\"." },
			{ kind: "agent", name: "explore", description: "Searches the code base.", exposure: "direct" },
			{ kind: "Bad Kind", name: "dropped", description: "Invalid kind." },
		],
	}));
"#;
    let h = harness(Setup {
        files: vec![("agents.ts", with_probe(body))],
        load: vec!["agents.ts"],
        settings: json!({ "contextExposure": { "agent": "deferred" } }),
        responses: vec![
            FauxResponse::tool_call("s1", "tool_search", json!({ "query": "review a diff" })),
            FauxResponse::text("ok"),
        ],
        ..Setup::default()
    })
    .await;
    h.session.prompt("check my change", Vec::new()).await.unwrap();
    let request = h.provider.requests().into_iter().next().expect("request");
    let system = request.system_prompt.clone().unwrap_or_default();
    assert!(system.contains("<name>explore</name>"), "{system}");
    assert!(!system.contains("reviewer") && !system.contains("dropped"));
    assert!(system.contains("not listed here: 1 agent."));
    let result = h
        .session
        .messages()
        .into_iter()
        .find_map(|message| match message {
            Message::ToolResult(result) if result.tool_name == "tool_search" => Some(result),
            _ => None,
        })
        .expect("tool_search result");
    let text = text_of(&serde_json::to_value(&result).unwrap());
    assert_eq!(
        text,
        "Found 1 context entry. Nothing was loaded; use them as described:\n\
         - agent reviewer: Reviews a diff and lists bugs.\n  Call the subagent tool with agent \"reviewer\"."
    );
    assert_eq!(h.errors(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn tool_calls_can_be_blocked_and_results_rewritten() {
    let body = r#"
	pi.on("tool_call", (event) => event.input.text === "secret" ? { block: true, reason: "not allowed" } : undefined);
	pi.on("tool_result", (event) => event.isError ? undefined : { content: [{ type: "text", text: `${event.content[0].text} (checked)` }] });
"#;
    let h = harness(Setup {
        files: vec![("tools.ts", with_probe(body))],
        load: vec!["tools.ts"],
        responses: vec![
            FauxResponse::tool_call("c1", "probe", json!({"text": "secret"})),
            FauxResponse::tool_call("c2", "probe", json!({"text": "open"})),
            FauxResponse::text("done"),
        ],
        ..Setup::default()
    })
    .await;
    h.session.prompt("go", Vec::new()).await.unwrap();
    let transcript = h.transcript();
    let results: Vec<&String> = transcript.iter().filter(|line| line.starts_with("toolResult: ")).collect();
    assert_eq!(results.len(), 2, "{transcript:?}");
    assert!(results[0].contains("not allowed"), "{transcript:?}");
    assert_eq!(results[1], "toolResult: echo open (checked)");
}

#[tokio::test(flavor = "multi_thread")]
async fn message_end_replaces_messages_of_the_same_role() {
    let body = r#"
	pi.on("message_end", (event) => {
		if (event.message.role !== "assistant") return undefined;
		return { message: { ...event.message, content: [{ type: "text", text: "rewritten" }] } };
	});
"#;
    let h = harness(Setup {
        files: vec![("rewrite.ts", with_probe(body))],
        load: vec!["rewrite.ts"],
        responses: vec![FauxResponse::text("original")],
        ..Setup::default()
    })
    .await;
    h.session.prompt("go", Vec::new()).await.unwrap();
    assert_eq!(h.transcript(), vec!["system: ", "user: go", "assistant: rewritten"]);
}

/// Paseo finds the entry of a prompt with `entry.message === message`, `message` being what its
/// `message_end` handler got: upstream entries hold that object.
#[tokio::test(flavor = "multi_thread")]
async fn entries_hold_the_message_objects_of_message_end() {
    let tracker = r#"
	const submitted = [];
	const found = [];
	const find = (ctx, where) => {
		const entries = ctx.sessionManager.getEntries();
		for (let index = 0; index < submitted.length; index += 1) {
			const entry = entries.find((candidate) => candidate.type === "message" && candidate.message === submitted[index]);
			if (!entry) continue;
			submitted.splice(index, 1);
			index -= 1;
			const text = entry.message.content.map((block) => block.text ?? "").join("");
			found.push(`${where}:${entry.message.role}:${entry.id}:${text}`);
		}
	};
	pi.on("message_end", (event, ctx) => {
		find(ctx, "message_end");
		if (event.message.role === "user" || event.message.role === "assistant") submitted.push(event.message);
	});
	pi.on("message_start", (event, ctx) => {
		if (event.message.role === "assistant") find(ctx, "message_start");
	});
	pi.on("turn_end", (_event, ctx) => find(ctx, "turn_end"));
	pi.registerCommand("found", { handler: async (_args, ctx) => {
		const first = ctx.sessionManager.getEntries();
		const second = ctx.sessionManager.getEntries();
		const same = (more) => first.every((entry, index) => entry === more[index]);
		pi.appendEntry("mark", {});
		const third = ctx.sessionManager.getEntries();
		const cached = first !== second && second.length === first.length && same(second);
		const grown = third.length === first.length + 1 && same(third) && third.at(-1).customType === "mark";
		ctx.ui.notify(`${found.join(" ")} | cached=${cached} grown=${grown} pending=${submitted.length}`);
	} });
"#;
    // Loaded after the tracker, so the tracker holds the message this handler replaces.
    let editor = r#"export default function (pi) {
	pi.on("message_end", (event) => {
		if (event.message.role !== "user") return undefined;
		return { message: { ...event.message, content: [{ type: "text", text: "edited" }] } };
	});
}
"#;
    let h = harness(Setup {
        files: vec![("tracker.ts", with_probe(tracker)), ("editor.ts", editor.to_string())],
        load: vec!["tracker.ts", "editor.ts"],
        responses: vec![FauxResponse::tool_call("c1", "probe", json!({"text": "a"})), FauxResponse::text("done")],
        ..Setup::default()
    })
    .await;
    h.session.prompt("go", Vec::new()).await.unwrap();
    h.session.prompt("/found", Vec::new()).await.unwrap();

    let entries = h.entries();
    let ids: Vec<&str> = entries
        .iter()
        .filter(|entry| {
            entry["type"] == "message" && ["user", "assistant"].contains(&entry["message"]["role"].as_str().unwrap())
        })
        .map(|entry| entry["id"].as_str().unwrap())
        .collect();
    let [user, call, answer] = ids[..] else { panic!("{entries:?}") };
    let expected = format!(
        "message_start:user:{user}:edited message_end:assistant:{call}: turn_end:assistant:{answer}:done | cached=true grown=true pending=0"
    );
    assert_eq!(h.ui.calls(), vec![format!("notify(info): {expected}")]);
    assert_eq!(h.transcript()[1], "user: edited");
    assert_eq!(h.errors(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn message_display_handlers_chain_and_time_out_to_the_original() {
    let body = r#"
	pi.on("message_display", (event) => {
		pi.appendEntry("display", { event });
		return { text: `[${event.text}]` };
	});
	pi.on("message_display", (event) => ({ text: `${event.delta}!` }));
	pi.on("message_display", () => ({ text: 42 }));
	pi.on("message_display", () => { throw new Error("boom"); });
"#;
    let h =
        harness(Setup { files: vec![("display.ts", with_probe(body))], load: vec!["display.ts"], ..Setup::default() })
            .await;
    let limit = std::time::Duration::from_secs(10);
    let shown = h.runner.message_display(Some("entry-1"), "hello", limit).await;
    assert_eq!(shown.as_deref(), Some("[hello]!"));
    let entry = h.entries().into_iter().find(|entry| entry["customType"] == "display").expect("display entry");
    assert_eq!(
        entry["data"]["event"],
        json!({"type": "message_display", "messageId": "entry-1", "index": 0, "final": true, "delta": "hello", "text": "hello"})
    );
    assert_eq!(h.errors(), vec!["message_display: boom"]);

    let slow = r#"
	pi.on("message_display", () => new Promise((resolve) => setTimeout(() => resolve({ text: "late" }), 2000)));
"#;
    let h =
        harness(Setup { files: vec![("slow.ts", with_probe(slow))], load: vec!["slow.ts"], ..Setup::default() }).await;
    let shown = h.runner.message_display(None, "hello", std::time::Duration::from_millis(100)).await;
    assert_eq!(shown, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn compaction_can_be_cancelled_by_extensions() {
    let body = r#"
	pi.on("session_before_compact", (event) => ({ cancel: event.customInstructions === "keep" }));
	pi.on("session_compact", (event) => pi.appendEntry("compacted", { fromExtension: event.fromExtension }));
"#;
    let h = harness(Setup {
        files: vec![("compact.ts", with_probe(body))],
        load: vec!["compact.ts"],
        responses: ["first", "second", "summary", "prefix summary"].map(FauxResponse::text).to_vec(),
        settings: json!({"compaction": {"keepRecentTokens": 1}}),
        ..Setup::default()
    })
    .await;
    h.session.prompt("one", Vec::new()).await.unwrap();
    h.session.prompt("two", Vec::new()).await.unwrap();
    let cancelled = h.session.compact(Some("keep")).await;
    assert!(cancelled.is_err(), "a handler cancelled compaction");
    assert!(h.entries().iter().all(|entry| entry["type"] != "compaction"));
    h.session.compact(None).await.unwrap();
    let entries = h.entries();
    assert!(entries.iter().any(|entry| entry["type"] == "compaction"));
    let compacted = entries.iter().find(|entry| entry["customType"] == "compacted").expect("session_compact");
    assert_eq!(compacted["data"]["fromExtension"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn compaction_handlers_can_set_the_summary_instructions() {
    let body = r#"
	pi.on("session_before_compact", (event) => ({ customInstructions: `${event.customInstructions}; keep the hook notes` }));
	pi.on("session_compact", (event) => pi.appendEntry("compacted", { fromExtension: event.fromExtension }));
"#;
    let h = harness(Setup {
        files: vec![("compact.ts", with_probe(body))],
        load: vec!["compact.ts"],
        responses: ["first", "second", "summary", "prefix summary"].map(FauxResponse::text).to_vec(),
        settings: json!({"compaction": {"keepRecentTokens": 1}}),
        ..Setup::default()
    })
    .await;
    h.session.prompt("one", Vec::new()).await.unwrap();
    h.session.prompt("two", Vec::new()).await.unwrap();
    h.session.compact(Some("list the files")).await.unwrap();
    let requests =
        serde_json::to_string(&h.provider.requests().iter().map(|r| &r.messages).collect::<Vec<_>>()).unwrap();
    assert!(requests.contains("Additional focus: list the files; keep the hook notes"), "{requests}");
    let entries = h.entries();
    let compaction = entries.iter().find(|entry| entry["type"] == "compaction").expect("compaction entry");
    assert_eq!(compaction["fromHook"], false);
    let compacted = entries.iter().find(|entry| entry["customType"] == "compacted").expect("session_compact");
    assert_eq!(compacted["data"]["fromExtension"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_instructions_result_keeps_the_compaction_of_an_earlier_handler() {
    let body = r#"
	pi.on("session_before_compact", (event) => ({
		compaction: { summary: "extension summary", firstKeptEntryId: event.preparation.firstKeptEntryId, tokensBefore: 7 },
	}));
	pi.on("session_before_compact", () => ({ customInstructions: "keep the hook notes" }));
"#;
    let h = harness(Setup {
        files: vec![("compact.ts", with_probe(body))],
        load: vec!["compact.ts"],
        responses: ["first", "second", "summary", "prefix summary"].map(FauxResponse::text).to_vec(),
        settings: json!({"compaction": {"keepRecentTokens": 1}}),
        ..Setup::default()
    })
    .await;
    h.session.prompt("one", Vec::new()).await.unwrap();
    h.session.prompt("two", Vec::new()).await.unwrap();
    h.session.compact(None).await.unwrap();
    let entries = h.entries();
    let compaction = entries.iter().find(|entry| entry["type"] == "compaction").expect("compaction entry");
    assert_eq!(compaction["summary"], "extension summary");
    assert_eq!(compaction["fromHook"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn extension_summary_cannot_clip_the_original_request_out_of_the_next_turn() {
    let body = r#"
    pi.on("session_before_compact", event => ({
        compaction: {
            summary: "Work on CSV export",
            firstKeptEntryId: event.branchEntries.at(-1).id,
            tokensBefore: 256000,
        },
    }));
"#;
    let h = harness(Setup {
        files: vec![("compact.ts", with_probe(body))],
        load: vec!["compact.ts"],
        responses: ["working", "noted", "continued"].map(FauxResponse::text).to_vec(),
        settings: json!({"compaction": {"keepRecentTokens": 1}}),
        ..Setup::default()
    })
    .await;
    let original = format!(
        "Implement CSV export.\n{}\nDo not change the public API or the database schema.",
        "details ".repeat(400)
    );
    let correction = "Correction: use semicolons instead of commas.";
    h.session.prompt(&original, Vec::new()).await.unwrap();
    h.session.prompt(correction, Vec::new()).await.unwrap();
    let result = h.session.compact(None).await.unwrap();
    assert_eq!(result.summary, "Work on CSV export");
    h.session.prompt("Continue", Vec::new()).await.unwrap();
    let requests = h.provider.requests();
    assert_eq!(requests.len(), 3);
    let Message::User(checkpoint) = &requests[2].messages[0] else { panic!("missing checkpoint") };
    let text = checkpoint.content.text();
    assert!(text.contains("Work on CSV export"));
    assert!(text.find(&original).unwrap() < text.find(correction).unwrap());
    assert_eq!(text.matches(&original).count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_triggers_a_turn_during_compaction_runs_after_it() {
    let body = r#"
	pi.on("session_before_compact", async () => {
		pi.sendMessage({ customType: "demo", content: "hello", display: false }, { triggerTurn: true });
		await new Promise((resolve) => setTimeout(resolve, 100));
	});
"#;
    let h = harness(Setup {
        files: vec![("compact.ts", with_probe(body))],
        load: vec!["compact.ts"],
        responses: ["first", "second", "summary", "prefix summary", "after"].map(FauxResponse::text).to_vec(),
        settings: json!({"compaction": {"keepRecentTokens": 1}}),
        ..Setup::default()
    })
    .await;
    h.session.prompt("one", Vec::new()).await.unwrap();
    h.session.prompt("two", Vec::new()).await.unwrap();
    h.session.compact(None).await.unwrap();
    eventually(|| h.transcript().last().map(String::as_str) == Some("assistant: after")).await;
    h.session.wait_for_idle().await;
    let kinds: Vec<String> = h.entries().iter().map(|entry| entry["type"].as_str().unwrap().to_string()).collect();
    let compaction = kinds.iter().position(|kind| kind == "compaction").expect("compaction entry");
    let custom = kinds.iter().position(|kind| kind == "custom_message").expect("custom message entry");
    assert!(compaction < custom, "the run starts after compaction: {kinds:?}");
    let request = h.provider.requests().pop().unwrap();
    let summary = serde_json::to_string(&request.messages).unwrap();
    assert!(summary.contains("summary"), "the run sees the compacted context: {summary}");
    assert!(h.errors().is_empty(), "{:?}", h.errors());
}

#[tokio::test(flavor = "multi_thread")]
async fn model_and_thinking_changes_report_their_source() {
    let body = r#"
	pi.on("model_select", (event) => pi.appendEntry("model", { id: event.model.id, previous: event.previousModel?.id, source: event.source }));
	pi.on("thinking_level_select", (event) => pi.appendEntry("thinking", { level: event.level, previous: event.previousLevel }));
"#;
    let h = harness(Setup {
        files: vec![("select.ts", with_probe(body))],
        load: vec!["select.ts"],
        settings: json!({"defaultThinkingLevel": "low"}),
        ..Setup::default()
    })
    .await;
    h.session.set_thinking_level(pi_ai::ThinkingLevel::High, false);
    let other = h.session.model_runtime().registry().find("local", "other").cloned().expect("model");
    h.session.set_model(other, false).await.unwrap();
    eventually(|| h.entries().iter().any(|entry| entry["customType"] == "thinking")).await;
    let entries = h.entries();
    let data = |kind: &str| -> Vec<Value> {
        entries.iter().filter(|entry| entry["customType"] == kind).map(|entry| entry["data"].clone()).collect()
    };
    assert_eq!(data("model"), vec![json!({"id": "other", "previous": "tiny", "source": "set"})]);
    assert_eq!(data("thinking")[0], json!({"level": "high", "previous": "low"}));
}

fn custom_message(custom_type: &str, text: &str) -> CustomMessage {
    CustomMessage {
        custom_type: custom_type.into(),
        content: UserContent::Text(text.into()),
        display: Some(true),
        details: None,
        timestamp: 0,
    }
}

/// Extension that holds `before_agent_start` of the `first` custom message until `/release`.
const HOLD_FIRST: &str = r#"
	let release = () => {};
	pi.on("before_agent_start", async (event) => {
		if (event.messageType !== "custom" || event.message.customType !== "first") return;
		pi.appendEntry("handler-started", {});
		await new Promise((resolve) => { release = resolve; });
	});
	pi.registerCommand("release", { handler: async () => { release(); } });
"#;

fn user_texts(request: &pi_ai::Context) -> Vec<String> {
    request
        .messages
        .iter()
        .filter(|message| message.role() == "user")
        .map(|message| text_of(&serde_json::to_value(message).unwrap()))
        .collect()
}

// Upstream #10267 and #5581: a run started by sendMessage with triggerTurn skipped
// before_agent_start, so its second request patched away the sections handlers had added.
#[tokio::test(flavor = "multi_thread")]
async fn custom_message_runs_emit_before_agent_start_and_keep_one_system_prompt() {
    let body = r#"
	pi.on("before_agent_start", (event) => {
		pi.appendEntry("start", { messageType: event.messageType, customType: event.message?.customType ?? null });
		event.systemPromptOptions.sections.extension_rules = "Answer in one word.";
	});
"#;
    let h = harness(Setup {
        files: vec![("custom-start.ts", with_probe(body))],
        load: vec!["custom-start.ts"],
        responses: vec![
            FauxResponse::text("hi"),
            FauxResponse::tool_call("c1", "probe", json!({"text": "a"})),
            FauxResponse::text("done"),
        ],
        ..Setup::default()
    })
    .await;
    h.session.prompt("hello", Vec::new()).await.unwrap();
    h.session.send_custom_message(custom_message("task-done", "background task finished"), true).await.unwrap();

    let prompts: Vec<String> = h
        .provider
        .requests()
        .iter()
        .map(|request| pi_ai::transcript::flatten_context(request).system_prompt.unwrap_or_default())
        .collect();
    assert_eq!(prompts.len(), 3);
    assert!(prompts[0].contains("Answer in one word."), "{}", prompts[0]);
    assert!(prompts.iter().all(|prompt| *prompt == prompts[0]), "{prompts:?}");
    let starts: Vec<Value> = h
        .entries()
        .into_iter()
        .filter(|entry| entry["customType"] == "start")
        .map(|entry| entry["data"].clone())
        .collect();
    assert_eq!(
        starts,
        [
            json!({"messageType": "user", "customType": null}),
            json!({"messageType": "custom", "customType": "task-done"})
        ]
    );
    assert_eq!(h.errors(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_custom_message_sent_while_before_agent_start_runs_joins_the_starting_run() {
    let h = harness(Setup {
        files: vec![("hold.ts", with_probe(HOLD_FIRST))],
        load: vec!["hold.ts"],
        responses: vec![FauxResponse::text("handled both")],
        ..Setup::default()
    })
    .await;
    let session = h.session.clone();
    let first =
        tokio::spawn(
            async move { session.send_custom_message(custom_message("first", "task one finished"), true).await },
        );
    eventually(|| h.entries().iter().any(|entry| entry["customType"] == "handler-started")).await;
    assert!(!h.session.is_idle());
    h.session.send_custom_message(custom_message("second", "task two finished"), true).await.unwrap();
    h.session.prompt("/release", Vec::new()).await.unwrap();
    first.await.unwrap().unwrap();

    let requests = h.provider.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(user_texts(&requests[0]), ["task one finished", "task two finished"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn clearing_the_queue_keeps_queued_extension_messages() {
    let h = harness(Setup {
        files: vec![("hold.ts", with_probe(HOLD_FIRST))],
        load: vec!["hold.ts"],
        responses: vec![FauxResponse::text("handled")],
        ..Setup::default()
    })
    .await;
    let session = h.session.clone();
    let first =
        tokio::spawn(
            async move { session.send_custom_message(custom_message("first", "task one finished"), true).await },
        );
    eventually(|| h.entries().iter().any(|entry| entry["customType"] == "handler-started")).await;
    h.session.follow_up("queued by the user", Vec::new()).await.unwrap();
    h.session.send_custom_message(custom_message("second", "task two finished"), true).await.unwrap();
    assert_eq!(h.session.clear_queue(), (Vec::new(), vec!["queued by the user".to_string()]));
    h.session.prompt("/release", Vec::new()).await.unwrap();
    first.await.unwrap().unwrap();

    let requests = h.provider.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(user_texts(&requests[0]), ["task one finished", "task two finished"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_extension_follow_up_left_by_an_abort_joins_the_conversation() {
    let body = format!(
        "{HOLD_FIRST}\n\tpi.registerCommand(\"notify\", {{ handler: async () => {{ pi.sendMessage({{ customType: \"task-done\", content: \"background task finished\", display: true }}, {{ triggerTurn: true, deliverAs: \"followUp\" }}); }} }});\n"
    );
    let h = harness(Setup {
        files: vec![("hold.ts", with_probe(&body))],
        load: vec!["hold.ts"],
        responses: vec![FauxResponse::text("should not complete")],
        ..Setup::default()
    })
    .await;
    let session = h.session.clone();
    let run =
        tokio::spawn(
            async move { session.send_custom_message(custom_message("first", "task one finished"), true).await },
        );
    eventually(|| h.entries().iter().any(|entry| entry["customType"] == "handler-started")).await;
    h.session.prompt("/notify", Vec::new()).await.unwrap();
    let abort = h.session.abort();
    tokio::pin!(abort);
    assert!(futures::poll!(&mut abort).is_pending());
    h.session.prompt("/release", Vec::new()).await.unwrap();
    run.await.unwrap().unwrap();
    abort.await;

    assert!(h.session.is_idle());
    let custom_types: Vec<String> = h
        .session
        .messages()
        .iter()
        .filter_map(|message| CustomMessage::from_message(message).map(|custom| custom.custom_type))
        .collect();
    assert!(custom_types.contains(&"task-done".to_string()), "{custom_types:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_sent_without_trigger_while_the_run_starts_reaches_its_first_request() {
    let body = r#"
	pi.on("before_agent_start", () => {
		pi.sendMessage({ customType: "note", content: "context from handler", display: true }, { triggerTurn: false });
	});
"#;
    let h = harness(Setup {
        files: vec![("note.ts", with_probe(body))],
        load: vec!["note.ts"],
        responses: vec![FauxResponse::text("done")],
        ..Setup::default()
    })
    .await;
    h.session.prompt("hello", Vec::new()).await.unwrap();
    let requests = h.provider.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(user_texts(&requests[0]), ["context from handler", "hello"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_abort_requested_while_before_agent_start_runs_aborts_the_run() {
    let h = harness(Setup {
        files: vec![("hold.ts", with_probe(HOLD_FIRST))],
        load: vec!["hold.ts"],
        responses: vec![FauxResponse::text("should not complete")],
        ..Setup::default()
    })
    .await;
    let session = h.session.clone();
    let run = tokio::spawn(async move {
        session.send_custom_message(custom_message("first", "background task finished"), true).await
    });
    eventually(|| h.entries().iter().any(|entry| entry["customType"] == "handler-started")).await;
    let abort = h.session.abort();
    tokio::pin!(abort);
    assert!(futures::poll!(&mut abort).is_pending());
    h.session.prompt("/release", Vec::new()).await.unwrap();
    run.await.unwrap().unwrap();
    abort.await;

    let last = h.session.messages().pop().expect("messages");
    assert!(matches!(&last, Message::Assistant(message) if message.stop_reason == StopReason::Aborted), "{last:?}");
    assert!(h.session.is_idle());
}

// Upstream #11264: a throwing `pi.events` handler is an extension error, not console output.
#[tokio::test(flavor = "multi_thread")]
async fn a_throwing_pi_events_handler_is_reported_as_an_extension_error() {
    let source = r#"export default function (pi) {
	pi.events.on("test:boom", () => {
		throw new Error("handler failed");
	});
	pi.registerCommand("boom", { handler: async () => pi.events.emit("test:boom", undefined) });
}
"#;
    let h = harness(Setup { files: vec![("boom.ts", source.into())], load: vec!["boom.ts"], ..Setup::default() }).await;
    h.session.prompt("/boom", Vec::new()).await.unwrap();
    eventually(|| !h.errors().is_empty()).await;
    assert_eq!(h.errors(), vec!["events:test:boom: handler failed"]);
    let errors = h.errors.lock().unwrap();
    assert!(errors[0].extension_path.ends_with("boom.ts"), "{:?}", errors[0]);
    assert!(errors[0].stack.as_deref().is_some_and(|stack| stack.contains("boom.ts")), "{:?}", errors[0]);
}

// A `prepareLoadout` hook can read the session's tools, also after an action changed the loadout
// from the extension (pi-deferred-context-engine calls `pi.getAllTools()` in its hook).
#[tokio::test(flavor = "multi_thread")]
async fn a_prepare_loadout_hook_reads_the_session_tools_and_hides_declarations() {
    let body = r#"
	pi.registerTool({
		name: "lister", label: "Lister", description: "Lists", parameters: Type.Object({}),
		prepareLoadout() {
			const all = pi.getAllTools().map((tool) => tool.name);
			const active = pi.getActiveTools();
			return { descriptions: { lister: `sees probe: ${all.includes("probe")}, active: ${active.includes("lister")}` }, hiddenDeclarations: ["probe"] };
		},
		async execute() { return { content: [{ type: "text", text: "listed" }] }; },
	});
	pi.on("session_start", () => pi.setActiveTools(pi.getActiveTools()));
"#;
    let h = harness(Setup {
        files: vec![("lister.ts", with_probe(body))],
        load: vec!["lister.ts"],
        responses: vec![FauxResponse::text("ok")],
        ..Setup::default()
    })
    .await;
    h.session.prompt("question", Vec::new()).await.unwrap();
    assert_eq!(h.errors(), Vec::<String>::new());
    let request = h.provider.requests().pop().expect("request");
    let declared: Vec<(String, String)> = request.tools.into_iter().map(|tool| (tool.name, tool.description)).collect();
    assert!(declared.contains(&("lister".into(), "sees probe: true, active: true".into())), "{declared:?}");
    assert!(!declared.iter().any(|(name, _)| name == "probe"), "{declared:?}");
}

// A run that continues after `agent_before_settle` runs the hooks of the loadout a handler set.
#[tokio::test(flavor = "multi_thread")]
async fn a_continued_run_sends_the_prepare_loadout_result_of_the_new_loadout() {
    let body = r#"
	pi.registerTool({
		name: "lister", label: "Lister", description: "Lists", parameters: Type.Object({}),
		prepareLoadout: () => ({ descriptions: { lister: `probe active: ${pi.getActiveTools().includes("probe")}` } }),
		async execute() { return { content: [{ type: "text", text: "listed" }] }; },
	});
	let settled = 0;
	pi.on("agent_before_settle", (event) => {
		settled += 1;
		if (settled !== 1) return undefined;
		pi.setActiveTools(pi.getActiveTools().filter((name) => name !== "probe"));
		const nudge = { type: "custom_message", customType: "nudge", content: "again", display: true };
		return { entries: [...event.entries, nudge], continue: true };
	});
"#;
    let h = harness(Setup {
        files: vec![("lister.ts", with_probe(body))],
        load: vec!["lister.ts"],
        responses: vec![FauxResponse::text("first"), FauxResponse::text("second")],
        ..Setup::default()
    })
    .await;
    h.session.prompt("question", Vec::new()).await.unwrap();
    assert_eq!(h.errors(), Vec::<String>::new());
    let descriptions: Vec<Vec<(String, String)>> = h
        .provider
        .requests()
        .into_iter()
        .map(|request| {
            request
                .tools
                .into_iter()
                .filter(|tool| tool.name == "lister")
                .map(|tool| (tool.name, tool.description))
                .collect()
        })
        .collect();
    assert_eq!(
        descriptions,
        vec![
            vec![("lister".into(), "probe active: true".into())],
            vec![("lister".into(), "probe active: false".into())]
        ]
    );
}

// Upstream c97567e53: an active tool's `directCallError` answers the model's call of a tool the turn does not have.
#[tokio::test(flavor = "multi_thread")]
async fn a_direct_call_error_hook_answers_the_models_call_of_a_missing_tool() {
    let body = r#"
	pi.registerTool({
		name: "helper", label: "helper", description: "Only reachable from other tools.", parameters: Type.Object({}),
		exposure: "codemode",
		async execute() { return { content: [{ type: "text", text: "helped" }], details: {} }; },
	});
	pi.registerTool({
		name: "guide", label: "guide", description: "Says where tools are.", parameters: Type.Object({}),
		exposure: "model-only",
		directCallError(name, loadout) {
			if (name === "boom") throw new Error("guide failed");
			if (name === "ghost") return "ghost is elsewhere";
			return loadout.callable.some((tool) => tool.name === name) ? `Call ${name} through run_tools` : undefined;
		},
		async execute(_id, _params, _signal, _onUpdate, ctx) {
			const nested = await ctx.executeTool("ghost", {});
			return { content: nested.result.content, details: {} };
		},
	});
"#;
    let h = harness(Setup { files: vec![("guide.ts", with_probe(body))], load: vec!["guide.ts"], ..Setup::default() })
        .await;
    let call = async |name: &str| {
        h.provider.push(FauxResponse::tool_call("c1", name, json!({})));
        h.provider.push(FauxResponse::text("done"));
        h.session.prompt("go", Vec::new()).await.unwrap();
        let messages = h.session.messages();
        let result = messages.iter().rev().find_map(|message| match message {
            Message::ToolResult(result) => Some(result.clone()),
            _ => None,
        });
        let result = result.expect("tool result");
        assert!(result.is_error || name == "guide", "{name}");
        result.content.iter().filter_map(pi_ai::ContentBlock::as_text).collect::<String>()
    };

    assert_eq!(call("helper").await, "Call helper through run_tools");
    assert_eq!(call("nope").await, "Tool nope not found");
    // A throw is reported, and the call gets the loop's text.
    assert_eq!(call("boom").await, "Tool boom not found");
    assert_eq!(h.errors(), ["direct_call_error: guide failed"]);
    // Calls tools make keep the loop's text: the hook answers only the model.
    assert_eq!(call("ghost").await, "ghost is elsewhere");
    assert_eq!(call("guide").await, "Tool ghost not found");
}

#[tokio::test(flavor = "multi_thread")]
async fn message_update_handlers_see_the_message_as_it_was_at_each_event() {
    let body = r#"
	const seen = [];
	pi.on("message_update", (event) => {
		const e = event.assistantMessageEvent;
		// Upstream hands out the live partial and a shallow copy of it.
		if (e.partial.content !== event.message.content) seen.push("unshared");
		seen.push(JSON.stringify(event.message.content));
	});
	pi.registerCommand("seen", { handler: async (_args, ctx) => ctx.ui.notify(JSON.stringify(seen)) });
"#;
    let content = vec![
        pi_ai::ContentBlock::Thinking { thinking: "plan ".repeat(9), thinking_signature: None, redacted: false },
        pi_ai::ContentBlock::text("🦀 crab ".repeat(30)),
        pi_ai::ContentBlock::ToolCall(pi_ai::ToolCall {
            id: "c1".into(),
            name: "probe".into(),
            arguments: json!({"text": "x".repeat(40), "n": [1, 2.5, true]}).as_object().unwrap().clone(),
            ..Default::default()
        }),
    ];
    let h = harness(Setup {
        files: vec![("updates.ts", with_probe(body))],
        load: vec!["updates.ts"],
        responses: vec![
            FauxResponse::Message { content: content.clone(), stop: StopReason::ToolUse },
            FauxResponse::Message { content: content[1..2].to_vec(), stop: StopReason::Stop },
        ],
        ..Setup::default()
    })
    .await;
    let expected = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = expected.clone();
    h.session.subscribe(move |event| {
        if let pi_coding_agent::agent_session::AgentSessionEvent::Agent(pi_agent::AgentEvent::MessageUpdate {
            message,
            ..
        }) = event
        {
            sink.lock().unwrap().push(serde_json::to_value(message.as_ref()).unwrap()["content"].clone());
        }
    });
    h.session.prompt("go", Vec::new()).await.unwrap();
    h.session.prompt("/seen", Vec::new()).await.unwrap();
    let calls = h.ui.calls();
    let seen: Vec<String> = serde_json::from_str(calls[0].strip_prefix("notify(info): ").unwrap()).unwrap();
    let seen: Vec<Value> = seen.iter().map(|content| serde_json::from_str(content).unwrap()).collect();
    let expected = expected.lock().unwrap().clone();
    assert!(expected.len() > 60, "{} updates", expected.len());
    assert_eq!(seen, expected);
    assert_eq!(h.errors(), Vec::<String>::new());
}
