//! Port of upstream `test/harness-structured-output.test.ts`.

use crate::support;

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use pi_ai::{ContentBlock, Message, ToolResultMessage};
use pi_chord::Context;
use pi_durable::env::{
    BinaryReader, FileError, FileErrorCode, FileInfo, FileResult, FileSystem, LineRange, LineScan, LocalEnvOptions,
    LocalExecutionEnv, SharedEnv, ShellOutputSkip, ShellOutputWindow,
};
use pi_durable::harness::tool::{ToolHookCall, ToolHooks, tool_task};
use pi_durable::harness::*;
use pi_durable::storage::MemoryStorage;
use pi_durable::tools::{BashToolOptions, ImageModel, ToolCallApi, create_bash_tool, execute_bash};
use pi_durable::{CommitChange, DocumentCommitChange, DurableError, DurableResult};
use serde_json::{Value, json};
use support::chat::{add_tool, answer, call, calls, no_parameters};
use support::harness_support::*;
use support::tools_support::HookedEnv;
use support::{ControlledStorage, commit_observer};

fn count_schema() -> Value {
    json!({ "type": "object", "properties": { "count": { "type": "number" } }, "required": ["count"] })
}

/// A tool that returns `result`.
fn returning(name: &str, result: ToolExecutionResult) -> ToolRegistration {
    define_tool(name, name, no_parameters(), move |_, _, _| {
        let result = result.clone();
        async move { Ok(result) }
    })
}

fn text(text: &str) -> ContentBlock {
    ContentBlock::text(text)
}

fn output(blocks: Vec<ContentBlock>) -> ToolExecutionResult {
    ToolExecutionResult { output: Some(blocks), ..ToolExecutionResult::default() }
}

fn structured(value: Value) -> ToolExecutionResult {
    ToolExecutionResult { structured_output: Some(value.into()), ..ToolExecutionResult::default() }
}

/// A probe tool that runs each `(name, args)` as a nested call and records what it got back.
fn probe(calls: Vec<(&'static str, Value)>) -> (ToolRegistration, Arc<Mutex<Vec<NestedToolExecutionResult>>>) {
    let received = Arc::new(Mutex::new(Vec::new()));
    let sink = received.clone();
    let tool = define_tool("probe", "probe", no_parameters(), move |_, api, context| {
        let (sink, calls) = (sink.clone(), calls.clone());
        async move {
            for (name, args) in calls {
                let args = args.as_object().cloned().unwrap_or_default();
                let result = api.execute_tool(name, args, &context, ExecuteToolOptions::default()).await?;
                sink.lock().unwrap().push(result);
            }
            Ok(ToolExecutionResult::default())
        }
    });
    (tool, received)
}

async fn go(root: &Conversation) {
    root.submit(SubmissionDraft::input("go"), &ctx()).await.unwrap().wait(&ctx()).await.unwrap();
}

/// Run `name` as a nested call of a `probe` tool and return what the probe received.
async fn nested(setup: &ChatSetup, name: &'static str) -> NestedToolExecutionResult {
    nested_with(setup, name, json!({}), None).await
}

/// `nested` with arguments, in `env` when given.
async fn nested_with(
    setup: &ChatSetup,
    name: &'static str,
    args: Value,
    env: Option<SharedEnv>,
) -> NestedToolExecutionResult {
    let (tool, received) = probe(vec![(name, args)]);
    add_tool(setup, tool);
    setup.faux.set_responses([call("probe", "c1"), answer("done")]);
    let options = match env {
        Some(env) => setup.options().with_shared_env(env),
        None => setup.options(),
    };
    let (harness, root) = open_chat_with(Arc::new(MemoryStorage::new()), setup, options).await;
    go(&root).await;
    harness.close(&ctx()).await.unwrap();
    received.lock().unwrap().remove(0)
}

/// Run `name` as a model-issued call and return its transcript message.
async fn direct(setup: &ChatSetup, name: &str) -> ToolResultMessage {
    setup.faux.set_responses([call(name, "c1"), answer("done")]);
    let (harness, root) = open_chat(Arc::new(MemoryStorage::new()), setup).await;
    go(&root).await;
    let entries = all_entries(&root).await;
    harness.close(&ctx()).await.unwrap();
    let entry = entries.into_iter().find(|entry| entry.kind == "pi.tool-result").unwrap();
    match entry.model.unwrap().remove(0) {
        Message::ToolResult(result) => result,
        other => panic!("expected a tool result, got {other:?}"),
    }
}

fn codes(result: &NestedToolExecutionResult) -> Vec<Option<String>> {
    result.diagnostics.iter().map(|diagnostic| diagnostic.code.clone()).collect()
}

fn value(result: &NestedToolExecutionResult) -> Option<Value> {
    result.structured_output.as_ref().map(Value::from)
}

#[tokio::test]
async fn gives_callers_a_schema_less_tool_s_output_one_text_as_a_string_one_image_as_itself_else_the_list() {
    let image = ContentBlock::Image { data: "AAAA".into(), mime_type: "image/png".into() };
    let image_json = json!({ "type": "image", "data": "AAAA", "mimeType": "image/png" });
    let text_json = json!({ "type": "text", "text": "one" });
    let cases = [
        (vec![text("one")], json!("one")),
        (vec![image.clone()], image_json.clone()),
        (Vec::new(), json!("")),
        (vec![text("one"), image], json!([text_json, image_json])),
        (vec![text("one"), text("one")], json!([text_json, text_json])),
    ];
    for (blocks, expected) in cases {
        let setup = chat_setup(Default::default());
        add_tool(&setup, returning("plain", output(blocks)));
        let received = nested(&setup, "plain").await;
        assert_eq!(value(&received), Some(expected));
        assert!(!received.is_error && received.diagnostics.is_empty());
        assert_eq!((received.details.as_ref(), received.usage.as_ref()), (None, None));
    }
}

#[tokio::test]
async fn gives_callers_the_bounded_output_as_the_model_sees_it_without_the_rendered_diagnostics() {
    let setup = chat_setup(Default::default());
    let result = ToolExecutionResult {
        diagnostics: Some(vec![ToolDiagnostic::new(DiagnosticSeverity::Info, "note")]),
        ..output(vec![text("a\nb\nc")])
    };
    let limits = ToolOutputLimits { max_lines: Some(1), ..Default::default() };
    add_tool(&setup, returning("long", result).with_output_limits(limits));
    let received = nested(&setup, "long").await;
    assert_eq!(value(&received), Some(json!("a\n")));
    assert_eq!(codes(&received), [None, Some("truncated".to_owned())]);
}

#[tokio::test]
async fn stores_exactly_what_callers_and_events_get_without_the_model_s_output_and_keeps_a_stored_null() {
    let setup = chat_setup(Default::default());
    add_tool(&setup, returning("plain", output(vec![text("a")])));
    add_tool(
        &setup,
        returning("nothing", structured(Value::Null)).with_structured_output_schema(json!({ "type": "null" })),
    );
    let (tool, received) = probe(vec![("plain", json!({})), ("nothing", json!({}))]);
    add_tool(&setup, tool);
    setup.faux.set_responses([call("probe", "c1"), answer("done")]);
    let storage = Arc::new(ControlledStorage::default());
    let (harness, root) = open_chat(storage.clone(), &setup).await;
    // The result each nested call's document got, as committed.
    let stored = Arc::new(Mutex::new(Vec::new()));
    let sink = stored.clone();
    let _listener = harness.observe_commits(commit_observer(move |publication, _| {
        for change in &publication.changes {
            if let CommitChange::Document(DocumentCommitChange::Change { record, value, ops, .. }) = change
                && record.kind == "pi.tool.nested-call"
                && !ops.is_empty()
                && !value["result"].is_null()
            {
                sink.lock().unwrap().push(Value::from(&value["result"]));
            }
        }
        Ok(())
    }));
    go(&root).await;
    harness.wait_for_idle(&ctx()).await.unwrap();
    harness.close(&ctx()).await.unwrap();

    let received: Vec<Value> =
        received.lock().unwrap().iter().map(|result| serde_json::to_value(result).unwrap()).collect();
    assert_eq!((received[0]["structuredOutput"].clone(), received[0]["isError"].clone()), (json!("a"), json!(false)));
    assert_eq!((received[1]["structuredOutput"].clone(), received[1]["isError"].clone()), (Value::Null, json!(false)));
    assert!(received[1].as_object().unwrap().contains_key("structuredOutput"));
    assert!(received[0].get("output").is_none());
    // A client reads a live caller's nested results from the same documents.
    assert_eq!(*stored.lock().unwrap(), received);
}

#[tokio::test]
async fn gives_callers_a_schema_tool_s_validated_structured_output_which_the_transcript_does_not_store() {
    let result =
        ToolExecutionResult { structured_output: Some(json!({ "count": 3 }).into()), ..output(vec![text("3 things")]) };
    let setup = chat_setup(Default::default());
    add_tool(&setup, returning("counter", result.clone()).with_structured_output_schema(count_schema()));
    let received = nested(&setup, "counter").await;
    assert_eq!((value(&received), received.is_error), (Some(json!({ "count": 3 })), false));

    let model_setup = chat_setup(Default::default());
    add_tool(&model_setup, returning("counter", result).with_structured_output_schema(count_schema()));
    let stored = direct(&model_setup, "counter").await;
    assert!(!stored.is_error);
    assert_eq!(stored.content, [text("3 things")]);
    assert!(serde_json::to_value(&stored).unwrap().get("structuredOutput").is_none());
}

#[tokio::test]
async fn turns_structured_output_that_breaks_the_schema_into_an_error_result_for_callers_and_a_report_for_the_model_s_calls()
 {
    let cases = [
        ("wrong", structured(json!({ "count": "three" })), true, "does not match its schema: count:"),
        ("missing", output(Vec::new()), true, "returned no structuredOutput"),
        ("undeclared", structured(json!({ "count": 3 })), false, "declares no structuredOutputSchema"),
    ];
    for (name, result, schema, message) in cases {
        let register = |setup: &ChatSetup| {
            let tool = returning(name, result.clone());
            add_tool(setup, if schema { tool.with_structured_output_schema(count_schema()) } else { tool });
        };
        let setup = chat_setup(Default::default());
        register(&setup);
        let received = nested(&setup, name).await;
        assert!(received.is_error);
        // The broken value is dropped; a schema-less tool's error result still carries its output, here none.
        assert_eq!(value(&received), (!schema).then(|| json!("")));
        assert_eq!(codes(&received), [Some("invalid_structured_output".to_owned())]);
        assert!(received.diagnostics[0].message.contains(message), "{}", received.diagnostics[0].message);

        let model_setup = chat_setup(Default::default());
        register(&model_setup);
        // The model never sees structured output: its call stands, and the host gets a report.
        let stored = direct(&model_setup, name).await;
        assert!(!stored.is_error);
        assert!(!serde_json::to_string(&stored.content).unwrap().contains(message));
        assert!(model_setup.reports().join("\n").contains(message), "{:?}", model_setup.reports());
    }
}

#[tokio::test]
async fn gives_callers_the_output_of_an_error_result_of_a_tool_without_a_schema() {
    let setup = chat_setup(Default::default());
    add_tool(&setup, returning("bad", ToolExecutionResult::error("bad")));
    let received = nested(&setup, "bad").await;
    assert_eq!((received.is_error, value(&received)), (true, Some(json!("bad"))));
}

#[tokio::test]
async fn gives_callers_no_structured_output_for_an_error_result_the_harness_wrote_only_diagnostics() {
    let received = nested(&chat_setup(Default::default()), "missing").await;
    assert!(received.is_error);
    assert_eq!(codes(&received), [Some("tool_unavailable".to_owned())]);
    assert_eq!(value(&received), None);
}

fn diagnostics_json(result: &NestedToolExecutionResult) -> Value {
    serde_json::to_value(&result.diagnostics).unwrap()
}

#[tokio::test]
async fn gives_callers_a_schema_tool_s_error_text_as_a_diagnostic_never_as_structured_output() {
    let failing =
        || returning("fails", ToolExecutionResult::error("nope")).with_structured_output_schema(count_schema());
    let setup = chat_setup(Default::default());
    add_tool(&setup, failing());
    // Its text reaches the caller as an error diagnostic: structuredOutput is only ever the tool's own value.
    let received = nested(&setup, "fails").await;
    assert!(received.is_error);
    assert_eq!(diagnostics_json(&received), json!([{ "severity": "error", "code": "tool_error", "message": "nope" }]));
    assert_eq!(value(&received), None);

    // The model's call keeps the text in its output, without the extra diagnostic.
    let model_setup = chat_setup(Default::default());
    add_tool(&model_setup, failing());
    assert_eq!(direct(&model_setup, "fails").await.content, [text("nope")]);

    // A thrown error's message is in its tool_error diagnostic, not in the output.
    let thrown = chat_setup(Default::default());
    let throws = define_tool("throws", "throws", no_parameters(), |_, _, _| async {
        Err::<ToolExecutionResult, _>(DurableError::error("permission denied"))
    });
    add_tool(&thrown, throws.with_structured_output_schema(count_schema()));
    let thrown_result = nested(&thrown, "throws").await;
    // One diagnostic: the thrown message, not a second one from its (empty) output.
    assert!(thrown_result.is_error);
    assert_eq!(codes(&thrown_result), [Some("tool_error".to_owned())]);
    assert_eq!(thrown_result.diagnostics[0].message, "permission denied");
    assert_eq!(value(&thrown_result), None);

    // An error result whose own diagnostics say what went wrong gets no second one from its output.
    let explained = chat_setup(Default::default());
    let quota = ToolDiagnostic::new(DiagnosticSeverity::Error, "quota exceeded").with_code("quota");
    let result = ToolExecutionResult { diagnostics: Some(vec![quota]), ..ToolExecutionResult::error("partial log") };
    add_tool(&explained, returning("fails", result).with_structured_output_schema(count_schema()));
    let received = nested(&explained, "fails").await;
    assert_eq!(
        diagnostics_json(&received),
        json!([{ "severity": "error", "code": "quota", "message": "quota exceeded" }])
    );

    // An error result that has structured output keeps it.
    let kept = chat_setup(Default::default());
    let with_value = ToolExecutionResult {
        structured_output: Some(json!({ "count": 0 }).into()),
        ..ToolExecutionResult::error("nope")
    };
    add_tool(&kept, returning("fails", with_value).with_structured_output_schema(count_schema()));
    let received = nested(&kept, "fails").await;
    assert_eq!((received.is_error, value(&received)), (true, Some(json!({ "count": 0 }))));
}

#[tokio::test]
async fn keeps_structured_output_when_after_tool_replaces_the_output_and_validates_one_after_tool_replaces() {
    let setup = chat_setup(Default::default());
    add_tool(&setup, returning("plain", output(vec![text("secret")])));
    add_tool(
        &setup,
        returning("counter", structured(json!({ "count": 1 }))).with_structured_output_schema(count_schema()),
    );
    add_tool(
        &setup,
        returning("other", structured(json!({ "count": 1 }))).with_structured_output_schema(count_schema()),
    );
    let hooks = ToolHooks {
        before_tool: None,
        after_tool: Some(Arc::new(|(call, result): (ToolHookCall, ToolExecutionResult), _, _| {
            let replaced = match call.call.name.as_str() {
                "other" => {
                    ToolExecutionResult { structured_output: Some(json!({ "count": "broken" }).into()), ..result }
                }
                "probe" => result,
                _ => ToolExecutionResult { output: Some(vec![text("rewritten")]), ..result },
            };
            Box::pin(async move { Ok(Some(replaced)) })
        })),
    };
    setup.registry.install(Extension::new("hooks").hook(hook(&tool_task(), hooks))).unwrap();
    let (tool, received) = probe(vec![("plain", json!({})), ("counter", json!({})), ("other", json!({}))]);
    add_tool(&setup, tool);
    setup.faux.set_responses([call("probe", "c1"), answer("done")]);
    let (harness, root) = open_chat(Arc::new(MemoryStorage::new()), &setup).await;
    go(&root).await;
    harness.close(&ctx()).await.unwrap();
    let received = received.lock().unwrap().clone();
    // A schema-less tool's value is its output, so redacting the output redacts what programs get.
    assert_eq!(value(&received[0]), Some(json!("rewritten")));
    assert_eq!(value(&received[1]), Some(json!({ "count": 1 })));
    assert!(received[2].is_error);
    assert_eq!(codes(&received[2]), [Some("invalid_structured_output".to_owned())]);
}

#[tokio::test]
async fn gives_callers_of_bash_its_output_and_exit_code_also_for_a_nonzero_exit() {
    if cfg!(windows) {
        // The commands are POSIX shell; the Windows shell cases live in the tools tests.
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let setup = chat_setup(Default::default());
    add_tool(&setup, create_bash_tool(BashToolOptions::default()));
    let (tool, received) =
        probe(vec![("bash", json!({ "command": "printf ok" })), ("bash", json!({ "command": "printf bad; exit 4" }))]);
    add_tool(&setup, tool);
    setup.faux.set_responses([call("probe", "c1"), answer("done")]);
    let env = LocalExecutionEnv::new(LocalEnvOptions::new(directory.path().to_string_lossy().into_owned()));
    let options = setup.options().with_shared_env(Arc::new(env));
    let (harness, root) = open_chat_with(Arc::new(MemoryStorage::new()), &setup, options).await;
    go(&root).await;
    harness.close(&ctx()).await.unwrap();
    let received = received.lock().unwrap().clone();
    assert!(!received[0].is_error);
    assert_eq!(value(&received[0]), Some(json!({ "output": "ok", "truncated": false, "exitCode": 0 })));
    assert!(received[1].is_error);
    assert_eq!(value(&received[1]), Some(json!({ "output": "bad", "truncated": false, "exitCode": 4 })));
    assert_eq!(codes(&received[1]), [Some("exit_code".to_owned())]);
}

// Shell output for programs.

const MIB: usize = 1024 * 1024;

/// A local environment whose spill files stay in `directory`, removed with it (upstream `ReadingEnv`).
fn reading_env(directory: &Path) -> HookedEnv {
    let directory = directory.to_string_lossy().into_owned();
    let options = LocalEnvOptions { temp_dir: Some(directory.clone()), ..LocalEnvOptions::new(directory) };
    HookedEnv::wrap(LocalExecutionEnv::new(options))
}

/// Run `cat` over a file holding `content` with `tool`, called by another tool.
async fn cat(content: &[u8], tool: ToolRegistration) -> Value {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("file"), content).unwrap();
    let setup = chat_setup(Default::default());
    add_tool(&setup, tool);
    let env = Arc::new(reading_env(directory.path()));
    let result = nested_with(&setup, "bash", json!({ "command": "cat file" }), Some(env)).await;
    value(&result).unwrap()
}

fn bash() -> ToolRegistration {
    create_bash_tool(BashToolOptions::default())
}

fn output_of(value: &Value) -> &str {
    value["output"].as_str().unwrap()
}

#[tokio::test]
async fn gives_a_program_the_whole_output_past_the_model_s_limits_up_to_1_mib() {
    if cfg!(windows) {
        return;
    }
    let one_line = format!("HEAD{}", "A".repeat(MIB - 4));
    let value = cat(one_line.as_bytes(), bash()).await;
    assert!(value["fullOutputPath"].is_string());
    assert_eq!(
        value,
        json!({ "output": one_line, "truncated": false, "fullOutputPath": value["fullOutputPath"], "exitCode": 0 })
    );
    let lines = "x\n".repeat(3000);
    let value = cat(lines.as_bytes(), bash()).await;
    assert_eq!((output_of(&value), &value["truncated"]), (lines.as_str(), &json!(false)));
}

#[tokio::test]
async fn gives_a_program_no_less_than_the_model_s_limit_when_that_is_higher() {
    if cfg!(windows) {
        return;
    }
    let content = format!("x\n{}", "A".repeat(2 * MIB));
    let limits = ToolOutputLimits { max_bytes: Some(3 * MIB), max_lines: Some(1), retain: Some(Retain::Tail) };
    let value = cat(content.as_bytes(), bash().with_output_limits(limits)).await;
    assert_eq!((output_of(&value), &value["truncated"]), (content.as_str(), &json!(false)));
}

#[tokio::test]
async fn keeps_both_ends_of_longer_output_cut_between_characters_and_counts_what_it_left_out() {
    if cfg!(windows) {
        return;
    }
    // Three-byte characters after one byte: both cuts fall inside one.
    let content = format!("a{}", "€".repeat(MIB / 2));
    let value = cat(content.as_bytes(), bash()).await;
    assert_eq!(value["truncated"], json!(true));
    let (first, rest) = output_of(&value).split_once("\n\n[... ").unwrap();
    let (omitted, last) = rest.split_once(" bytes omitted ...]\n\n").unwrap();
    assert!(first.starts_with("a€") && first[1..].chars().all(|c| c == '€'), "{}", &first[..10]);
    assert!(!last.is_empty() && last.chars().all(|c| c == '€'));
    let kept = first.len() + last.len();
    // All but the bytes of the character the head's end cut.
    let uncounted = content.len() as i64 - kept as i64 - omitted.parse::<i64>().unwrap();
    assert!((0..=3).contains(&uncounted), "{uncounted}");
    assert!(kept > MIB - 6 && kept <= MIB, "{kept}");
}

#[tokio::test]
async fn keeps_both_ends_of_output_that_is_not_utf_8() {
    if cfg!(windows) {
        return;
    }
    let value = cat(&vec![0x80; MIB + 10], bash()).await;
    assert!(output_of(&value).chars().count() > MIB - 10);
}

#[tokio::test]
async fn sanitizes_it_like_the_retained_output() {
    if cfg!(windows) {
        return;
    }
    let value = cat(format!("\x1b[31mred\x1b[0m\r\n{}", "x\n".repeat(3000)).as_bytes(), bash()).await;
    assert!(output_of(&value).starts_with("red\nx\n"));
}

/// A call api that replaces `secret` in the output and so keeps no window, as a wrapper that transforms it must.
struct Redacting(ToolExecutionApi);

#[async_trait]
impl ToolCallApi for Redacting {
    fn env(&self) -> Option<SharedEnv> {
        self.0.env.clone()
    }

    fn caller(&self) -> ToolCaller {
        self.0.caller
    }

    fn output_window(&self) -> Option<ShellOutputWindow> {
        None
    }

    fn output(&self, chunk: &str, skipped: Option<ShellOutputSkip>) -> DurableResult<()> {
        ToolCallApi::output(&self.0, &chunk.replace("secret", "[redacted]"), skipped)
    }

    fn retained_output(&self) -> DurableResult<(String, bool)> {
        self.0.retained_output()
    }

    fn diagnostic(&self, diagnostic: ToolDiagnostic) -> DurableResult<()> {
        self.0.diagnostic(diagnostic)
    }

    async fn image_model(&self, context: &Context) -> DurableResult<ImageModel> {
        ToolCallApi::image_model(&self.0, context).await
    }
}

#[tokio::test]
async fn keeps_the_retained_tail_when_a_wrapper_transforms_the_output_whose_file_holds_the_text_before_it() {
    if cfg!(windows) {
        return;
    }
    let mut redacting = bash();
    redacting.execute = Arc::new(|args, api, context| {
        Box::pin(
            async move { execute_bash(&BashToolOptions::default(), args, Arc::new(Redacting(api)), context).await },
        )
    });
    let value = cat("secret\n".repeat(3000).as_bytes(), redacting).await;
    assert_eq!(value["truncated"], json!(true));
    assert_eq!(output_of(&value), "[redacted]\n".repeat(2000));
}

#[tokio::test]
async fn keeps_the_retained_tail_when_the_full_output_s_file_cannot_be_read() {
    if cfg!(windows) {
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let mut env = reading_env(directory.path());
    env.on_open = Some(Arc::new(|_, path, _, _| {
        Box::pin(async move { Err(FileError::new(FileErrorCode::NotFound, "gone", Some(path))) })
    }));
    let setup = chat_setup(Default::default());
    add_tool(&setup, bash());
    let command = "i=1; while [ $i -le 3000 ]; do echo $i; i=$((i + 1)); done; exit 7";
    let result = nested_with(&setup, "bash", json!({ "command": command }), Some(Arc::new(env))).await;
    assert!(result.is_error);
    let value = value(&result).unwrap();
    assert_eq!((&value["truncated"], &value["exitCode"]), (&json!(true), &json!(7)));
    assert!(output_of(&value).starts_with("1001\n"));
}

/// A reader whose `info` is what it was when the file was opened.
struct StaleInfo {
    inner: Box<dyn BinaryReader>,
    info: FileInfo,
}

#[async_trait]
impl BinaryReader for StaleInfo {
    async fn info(&self, _context: &Context) -> FileResult<FileInfo> {
        Ok(self.info.clone())
    }
    async fn read(&self, offset: u64, length: u64, context: &Context) -> FileResult<Vec<u8>> {
        self.inner.read(offset, length, context).await
    }
    async fn scan_lines(&self, range: LineRange, context: &Context) -> FileResult<LineScan> {
        self.inner.scan_lines(range, context).await
    }
    async fn close(&self, context: &Context) {
        self.inner.close(context).await
    }
}

#[tokio::test]
async fn keeps_the_retained_tail_when_the_file_was_cut_while_it_was_read() {
    if cfg!(windows) {
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("file"), "x\n".repeat(3000)).unwrap();
    let mut env = reading_env(directory.path());
    env.on_open = Some(Arc::new(|inner, path, no_follow, context| {
        Box::pin(async move {
            let reader = inner.open_binary_reader(&path, no_follow, &context).await?;
            let info = reader.info(&context).await?;
            std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(3).unwrap();
            Ok(Box::new(StaleInfo { inner: reader, info }) as Box<dyn BinaryReader>)
        })
    }));
    let setup = chat_setup(Default::default());
    add_tool(&setup, bash());
    let result = nested_with(&setup, "bash", json!({ "command": "cat file" }), Some(Arc::new(env))).await;
    let value = value(&result).unwrap();
    assert_eq!((output_of(&value), &value["truncated"]), ("x\n".repeat(2000).as_str(), &json!(true)));
}

#[tokio::test]
async fn hands_after_tool_no_success_when_an_abort_cut_off_the_read() {
    if cfg!(windows) {
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("file"), "x\n".repeat(3000)).unwrap();
    let mut env = reading_env(directory.path());
    let reading = Arc::new(tokio::sync::Notify::new());
    let notify = reading.clone();
    env.on_open = Some(Arc::new(move |_, path, _, context| {
        let notify = notify.clone();
        Box::pin(async move {
            notify.notify_one();
            context.abort_signal().unwrap().cancelled().await;
            Err(FileError::new(FileErrorCode::Aborted, "aborted", Some(path)))
        })
    }));
    let setup = chat_setup(Default::default());
    add_tool(&setup, bash());
    let errors = Arc::new(Mutex::new(Vec::new()));
    let sink = errors.clone();
    let hooks = ToolHooks {
        before_tool: None,
        after_tool: Some(Arc::new(move |(call, result): (ToolHookCall, ToolExecutionResult), _, _| {
            if call.call.name == "bash" {
                sink.lock().unwrap().push(result.is_error);
            }
            Box::pin(async { Ok(None) })
        })),
    };
    setup.registry.install(Extension::new("hooks").hook(hook(&tool_task(), hooks))).unwrap();
    let (tool, _) = probe(vec![("bash", json!({ "command": "cat file" }))]);
    add_tool(&setup, tool);
    setup.faux.set_responses([call("probe", "c1"), answer("done")]);
    let options = setup.options().with_shared_env(Arc::new(env));
    let (harness, root) = open_chat_with(Arc::new(MemoryStorage::new()), &setup, options).await;
    let submission = root.submit(SubmissionDraft::input("go"), &ctx()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(30), reading.notified()).await.expect("the spill file is read");
    root.abort(&ctx(), false).await.unwrap();
    submission.wait(&ctx()).await.unwrap();
    harness.close(&ctx()).await.unwrap();
    let errors = errors.lock().unwrap().clone();
    assert!(!errors.is_empty());
    assert!(errors.iter().all(|is_error| *is_error == Some(true)), "{errors:?}");
}

#[tokio::test]
async fn reads_the_file_for_a_program_s_call_not_for_the_model_s() {
    if cfg!(windows) {
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("file"), "x\n".repeat(3000)).unwrap();
    let mut env = reading_env(directory.path());
    let opened = Arc::new(AtomicUsize::new(0));
    let count = opened.clone();
    env.on_reader = Some(Arc::new(move |reader| {
        count.fetch_add(1, Ordering::SeqCst);
        reader
    }));
    let env: SharedEnv = Arc::new(env);
    let calling = chat_setup(Default::default());
    add_tool(&calling, bash());
    nested_with(&calling, "bash", json!({ "command": "cat file" }), Some(env.clone())).await;
    assert_eq!(opened.load(Ordering::SeqCst), 1);
    let setup = chat_setup(Default::default());
    add_tool(&setup, bash());
    setup.faux.set_responses([calls(&[("bash", json!({ "command": "cat file" }), "c1")]), answer("done")]);
    let options = setup.options().with_shared_env(env);
    let (harness, root) = open_chat_with(Arc::new(MemoryStorage::new()), &setup, options).await;
    go(&root).await;
    let entries = all_entries(&root).await;
    harness.close(&ctx()).await.unwrap();
    let entry = entries.into_iter().find(|entry| entry.kind == "pi.tool-result").unwrap();
    assert!(serde_json::to_string(&entry.model).unwrap().contains("Full output: "));
    assert_eq!(opened.load(Ordering::SeqCst), 1);
}
