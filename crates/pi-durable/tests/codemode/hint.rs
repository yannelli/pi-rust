//! The code mode extension's hint on the model's direct calls of tools only scripts may call (upstream
//! `codemode.test.ts`, "durable code mode's hint on direct calls of script-only tools").

use pi_ai::StopReason;
use pi_durable::codemode::create_codemode_extension;
use pi_durable::testing::faux::{FauxMessageOptions, faux_assistant_message, faux_tool_call_with_id};

use super::*;

const HINT: &str =
    "Tool grep is not available as a direct tool call: call it from a codemode script, as `await tools.grep(args)`";

/// A tool only scripts may call.
fn script_only(name: &str, result: ToolExecutionResult) -> ToolRegistration {
    tool(name, move |_, _, _| {
        let result = result.clone();
        async move { Ok(result) }
    })
    .with_callers(vec![ToolCaller::Tools])
}

struct ModelCall {
    /// The text of the model's message for the call.
    text: String,
    diagnostics: Vec<String>,
}

/// What the model gets for its call of `name` with `arguments`, in a chat with the `codemode` extension and `grep`,
/// which only scripts may call. `model_tools` filters what the model is offered; `respond` runs as the model answers.
async fn model_call(
    name: &str,
    arguments: Value,
    model_tools: Option<ModelToolFilter>,
    respond: impl Fn(&ChatSetup) + Send + Sync + 'static,
) -> ModelCall {
    let setup = chat_setup(Default::default());
    setup.registry.install(create_codemode_extension(CodemodeToolOptions::new(new_sandbox()))).unwrap();
    add_tool(&setup, script_only("grep", ToolExecutionResult::text("")));
    let (responder, name) = (setup.clone(), name.to_string());
    let call = FauxResponseStep::factory(move |_, _, _, _| {
        respond(&responder);
        let call = faux_tool_call_with_id(&name, arguments.clone(), "d1");
        faux_assistant_message(vec![call], FauxMessageOptions::stop_reason(StopReason::ToolUse))
    });
    setup.faux.set_responses([call, done()]);
    let (harness, root) = open_chat(Arc::new(MemoryStorage::new()), &setup).await;
    if let Some(filter) = model_tools {
        let change = AgentChange { model_tools: Change::Set(filter), ..AgentChange::default() };
        root.configure(change, &ctx()).await.unwrap();
    }
    let id = submit(&root, "go").await;
    wait(&harness, id).await;
    let entries = all_entries(&root).await;
    let entry = entries.iter().find(|entry| entry.kind == "pi.tool-result").unwrap();
    let Some(Message::ToolResult(result)) = entry.model.as_ref().and_then(|model| model.first()) else { panic!() };
    let text = result.content.iter().filter_map(ContentBlock::as_text).collect();
    let data = entry.data.as_ref().unwrap().to_serde();
    let diagnostics = data["diagnostics"].as_array().unwrap();
    let diagnostics =
        diagnostics.iter().map(|diagnostic| diagnostic["message"].as_str().unwrap().to_string()).collect();
    harness.close(&ctx()).await.unwrap();
    ModelCall { text, diagnostics }
}

fn nothing(_: &ChatSetup) {}

#[tokio::test]
async fn tells_the_model_to_call_a_tool_only_scripts_may_call_from_a_code_mode_script() {
    let called = model_call("grep", json!({}), None, nothing).await;
    assert_eq!(called.text, format!("<harness>\n[error] {HINT}\n</harness>"));
    assert_eq!(called.diagnostics, [HINT]);
}

#[tokio::test]
async fn leaves_a_tool_no_one_may_call_as_it_was() {
    assert_eq!(model_call("nope", json!({}), None, nothing).await.diagnostics, ["Tool nope is not available"]);
}

#[tokio::test]
async fn leaves_a_script_only_tool_as_it_was_where_the_model_is_not_offered_code_mode() {
    let called = model_call("grep", json!({}), Some(ModelToolFilter::List(Vec::new())), nothing).await;
    assert_eq!(called.diagnostics, ["Tool grep is not available"]);
}

#[tokio::test]
async fn leaves_a_tool_installed_during_the_run_as_it_was_since_the_next_request_offers_it() {
    let respond =
        |setup: &ChatSetup| add_tool(setup, tool("late", |_, _, _| async { Ok(ToolExecutionResult::text("")) }));
    assert_eq!(model_call("late", json!({}), None, respond).await.diagnostics, ["Tool late is not available"]);
}

#[tokio::test]
async fn leaves_a_script_s_call_that_fails_tool_unavailable_as_it_was() {
    // A script-only tool answering as an unavailable one would: only the call being nested keeps the hint away.
    let unavailable = ToolDiagnostic {
        severity: DiagnosticSeverity::Error,
        code: Some("tool_unavailable".into()),
        message: "Tool proxied is not available".into(),
    };
    let result = ToolExecutionResult {
        is_error: Some(true),
        diagnostics: Some(vec![unavailable]),
        ..ToolExecutionResult::text("")
    };
    let respond = move |setup: &ChatSetup| add_tool(setup, script_only("proxy", result.clone()));
    let code = "return await tools.proxy({}).catch((error) => error.message);";
    let called = model_call("codemode", json!({ "code": code }), None, respond).await;
    assert!(called.text.contains("Tool proxied is not available"), "{}", called.text);
    assert!(!called.text.contains("direct tool call"), "{}", called.text);
}
