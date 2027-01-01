//! Renderer output, ported from upstream `tool-execution-component.test.ts` and
//! `tool-renderer-examples.test.ts`.

use std::path::Path;
use std::rc::Rc;

use pi_ai::ContentBlock;
use serde_json::{Value, json};

use super::*;

fn plain(lines: &[String]) -> Vec<String> {
    lines.iter().map(|line| pi_tui::strip_terminal_sequences(line).trim_end().to_string()).collect()
}

struct Call<'a> {
    renderer: Rc<dyn ToolRenderer>,
    args: Value,
    cwd: &'a Path,
    state: RendererState,
    expanded: bool,
    args_complete: bool,
}

impl<'a> Call<'a> {
    fn new(tool: &str, args: Value, cwd: &'a Path) -> Self {
        Self::with(builtin_renderer(tool).unwrap(), args, cwd)
    }

    fn with(renderer: Rc<dyn ToolRenderer>, args: Value, cwd: &'a Path) -> Self {
        Self { renderer, args, cwd, state: RendererState::default(), expanded: false, args_complete: true }
    }

    fn context(&mut self, partial: bool, is_error: bool) -> ToolRenderContext<'_> {
        ToolRenderContext {
            args: &self.args,
            tool_call_id: "call-1",
            invalidate: Rc::new(|| {}),
            state: &mut self.state,
            cwd: self.cwd,
            execution_started: true,
            args_complete: self.args_complete,
            is_partial: partial,
            expanded: self.expanded,
            show_images: true,
            is_error,
            duration_ms: Some(1500),
            output_pad: 1,
        }
    }

    fn header(&mut self) -> Vec<String> {
        let renderer = self.renderer.clone();
        let component = renderer.render_call(&mut self.context(false, false));
        let lines = component.borrow_mut().render(80);
        plain(&lines)
    }

    fn result(&mut self, result: &ToolResultView) -> Vec<String> {
        let renderer = self.renderer.clone();
        let component = renderer.render_result(result, &mut self.context(false, result.is_error)).unwrap();
        let lines = component.borrow_mut().render(80);
        plain(&lines)
    }

    /// A progress update of a running call.
    fn partial(&mut self, result: &ToolResultView) -> Vec<String> {
        let renderer = self.renderer.clone();
        let component = renderer.render_result(result, &mut self.context(true, false)).unwrap();
        let lines = component.borrow_mut().render(80);
        plain(&lines)
    }
}

fn output(text: &str) -> ToolResultView {
    ToolResultView { content: vec![ContentBlock::text(text)], ..ToolResultView::default() }
}

#[test]
fn shell_headers_show_prompt_command_and_timeout() {
    let cwd = Path::new("/tmp");
    assert_eq!(Call::new("bash", json!({"command": "ls -la", "timeout": 30}), cwd).header(), ["$ ls -la (timeout 30)"]);
    assert_eq!(Call::new("powershell", json!({"command": "dir"}), cwd).header(), ["PS> dir"]);
    assert_eq!(Call::new("bash", json!({"command": 5}), cwd).header(), ["$ [invalid arg]"]);
    assert_eq!(Call::new("bash", json!({}), cwd).header(), ["$ ..."]);
}

#[test]
fn shell_results_keep_the_last_lines_and_report_duration() {
    let cwd = Path::new("/tmp");
    let mut call = Call::new("bash", json!({"command": "seq 10"}), cwd);
    let text: Vec<String> = (1..=10).map(|n| n.to_string()).collect();
    let lines = call.result(&output(&text.join("\n")));
    assert!(lines.iter().any(|line| line.contains("... (5 earlier lines,")), "{lines:?}");
    assert!(lines.contains(&"10".to_string()) && !lines.contains(&"5".to_string()));
    assert_eq!(lines.last().unwrap(), "Took 1.5s");
    call.expanded = true;
    let lines = call.result(&output(&text.join("\n")));
    assert!(lines.contains(&"1".to_string()));
}

#[test]
fn shell_results_drop_the_truncation_footer_and_warn() {
    let cwd = Path::new("/tmp");
    let mut call = Call::new("bash", json!({"command": "big"}), cwd);
    let result = ToolResultView {
        content: vec![ContentBlock::text("tail line\n\n[Showing lines 1-2. Full output: /tmp/out.log]")],
        details: Some(json!({
            "truncation": {"truncated": true, "truncatedBy": "lines", "outputLines": 2, "totalLines": 9},
            "fullOutputPath": "/tmp/out.log"
        })),
        ..ToolResultView::default()
    };
    let lines = call.result(&result);
    assert!(!lines.iter().any(|line| line.contains("[Showing")), "{lines:?}");
    assert!(lines.contains(&"[Full output: /tmp/out.log. Truncated: showing 2 of 9 lines]".to_string()));

    // Upstream #12461: without a saved file, the footer goes too and the warning says why.
    let error = "ENOSPC: no space left on device, write";
    let result = ToolResultView {
        content: vec![ContentBlock::text(format!(
            "tail line\n\n[Showing lines 1-2. Could not save the full output: {error}]"
        ))],
        details: Some(json!({
            "truncation": {"truncated": true, "truncatedBy": "lines", "outputLines": 2, "totalLines": 9},
            "fullOutputError": error
        })),
        ..ToolResultView::default()
    };
    let lines = call.result(&result);
    assert!(!lines.iter().any(|line| line.contains("[Showing")), "{lines:?}");
    let warning = format!("[Could not save the full output: {error}. Truncated: showing 2 of 9 lines]");
    assert!(lines.join(" ").contains(&warning), "{lines:?}");
}

#[test]
fn read_headers_compact_context_files_and_skills() {
    let cwd = Path::new("/work");
    assert_eq!(
        Call::new("read", json!({"path": "src/a.rs", "offset": 5, "limit": 10}), cwd).header(),
        ["read src/a.rs:5-14"]
    );
    let header = Call::new("read", json!({"path": "AGENTS.md"}), cwd).header();
    assert!(header[0].starts_with("read resource AGENTS.md ("), "{header:?}");
    let header = Call::new("read", json!({"path": "/skills/deploy/SKILL.md"}), cwd).header();
    assert!(header[0].starts_with("[skill] deploy ("), "{header:?}");
}

#[tokio::test]
async fn read_keeps_a_text_only_models_image_warning_out_of_what_the_model_gets() {
    use base64::Engine;
    let png_1x1 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAX+XDSwAAAABJRU5ErkJggg==";
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("text-model.png");
    std::fs::write(&file, base64::engine::general_purpose::STANDARD.decode(png_1x1).unwrap()).unwrap();
    let model = pi_ai::Model { id: "text-only".into(), input: vec!["text".into()], ..Default::default() };
    let context = pi_agent::ToolContext::new("test-call-img-text-model").with_model(Some(std::sync::Arc::new(model)));
    let args = json!({ "path": file.display().to_string() });
    let tool = crate::tools::ReadTool::new(dir.path().to_path_buf());
    let result = pi_agent::AgentTool::execute_with_context(
        &tool,
        &context,
        args.clone(),
        tokio_util::sync::CancellationToken::new(),
        std::sync::Arc::new(|_| {}),
    )
    .await
    .unwrap();

    // The result is replayed after a switch to a vision model, so it keeps the image and no note saying the model
    // cannot see it; pi-ai replaces the image per request instead.
    let texts: Vec<&str> = result.content.iter().filter_map(ContentBlock::as_text).collect();
    assert_eq!(texts, [format!("Read image file {} [image/png]", file.display())]);
    assert!(result.content.iter().any(|block| matches!(block, ContentBlock::Image { .. })));

    // The user still sees the warning, collapsed and expanded.
    let view = ToolResultView { content: result.content.clone(), details: result.details.clone(), ..output("") };
    let warning = "[text-only does not support images; it saw a placeholder instead]";
    let mut call = Call::new("read", args, dir.path());
    assert!(call.result(&view).iter().any(|line| line.contains(warning)), "{:?}", call.result(&view));
    call.expanded = true;
    assert!(call.result(&view).iter().any(|line| line.contains(warning)), "{:?}", call.result(&view));
}

#[test]
fn read_results_show_only_when_expanded_or_failed() {
    let cwd = Path::new("/work");
    let mut call = Call::new("read", json!({"path": "notes.txt"}), cwd);
    assert!(call.result(&output("one\ntwo")).is_empty());
    call.expanded = true;
    assert_eq!(call.result(&output("one\ntwo\n\n")), ["", "one", "two"]);
    let mut failed = Call::new("read", json!({"path": "missing.txt"}), cwd);
    let error = ToolResultView { is_error: true, ..output("ENOENT") };
    assert_eq!(failed.result(&error), ["", "ENOENT"]);
}

#[test]
fn search_tools_cut_output_and_warn_about_limits() {
    let cwd = Path::new("/work");
    assert_eq!(
        Call::new("grep", json!({"pattern": "fn", "glob": "*.rs", "limit": 5}), cwd).header(),
        ["grep /fn/ in . (*.rs) limit 5"]
    );
    assert_eq!(Call::new("find", json!({"pattern": "*.md", "path": "docs"}), cwd).header(), ["find *.md in docs"]);
    assert_eq!(Call::new("ls", json!({}), cwd).header(), ["ls ."]);
    let mut grep = Call::new("grep", json!({"pattern": "x"}), cwd);
    let lines: Vec<String> = (1..=20).map(|n| format!("a.rs:{n}: x")).collect();
    let result = ToolResultView {
        details: Some(json!({"matchLimitReached": 100, "linesTruncated": true})),
        ..output(&lines.join("\n"))
    };
    let rendered = grep.result(&result);
    assert_eq!(rendered.len(), 1 + 15 + 1 + 1, "{rendered:?}");
    assert!(rendered[16].starts_with("... (5 more lines,"));
    assert_eq!(rendered[17], "[Truncated: 100 matches limit, some lines truncated]");
}

#[test]
fn write_headers_show_content_and_invalid_args() {
    let cwd = Path::new("/work");
    let lines = Call::new("write", json!({"path": "a.txt", "content": "hello\nworld\n"}), cwd).header();
    assert_eq!(lines, ["write a.txt", "", "hello", "world"]);
    let lines = Call::new("write", json!({"path": "a.txt", "content": 3}), cwd).header();
    assert_eq!(lines, ["write a.txt", "", "[invalid content arg - expected string]"]);
}

#[test]
fn edit_previews_the_diff_and_reports_errors() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("a.txt"), "one\ntwo\nthree\n").unwrap();
    let args = json!({"path": "a.txt", "edits": [{"oldText": "two", "newText": "TWO"}]});
    let mut call = Call::new("edit", args, root.path());
    let header = call.header();
    assert!(header.iter().any(|line| line.contains("edit a.txt")), "{header:?}");
    assert!(header.iter().any(|line| line.contains("-2 two")) && header.iter().any(|line| line.contains("+2 TWO")));

    let missing = json!({"path": "nope.txt", "oldText": "a", "newText": "b"});
    let header = Call::new("edit", missing, root.path()).header();
    assert!(
        header.iter().any(|line| line.contains("Could not edit file: nope.txt. Error code: ENOENT.")),
        "{header:?}"
    );
}

// Upstream `tools.test.ts` "an existing entry named as written wins over other spellings": a folder, for the preview.
#[test]
fn edit_preview_reports_a_folder_named_as_written_instead_of_using_another_spelling() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("my 10.00 AM.md")).unwrap();
    std::fs::write(root.path().join("my 10.00\u{202F}AM.md"), "before: sibling").unwrap();
    let edits = [crate::tools::edit_diff::Edit { old_text: "before".into(), new_text: "after".into() }];
    let preview = edit::compute_edits_diff("my 10.00 AM.md", &edits, root.path());
    assert!(matches!(preview, edit::EditPreview::Error(_)));
}

// The preview finds the file as the edit tool does, and names the spelling found.
#[test]
fn edit_preview_names_the_file_found_by_another_spelling() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("meeting notes.md"), "before").unwrap();
    let edits = [crate::tools::edit_diff::Edit { old_text: "before".into(), new_text: "after".into() }];
    let edit::EditPreview::Diff { diff, .. } = edit::compute_edits_diff("meeting\u{3000}notes.md", &edits, root.path())
    else {
        panic!("diff");
    };
    assert!(diff.contains("after"), "{diff}");
}

#[test]
fn pending_edit_previews_yield_to_new_arguments_and_applied_results() {
    let runtime = tokio::runtime::Builder::new_current_thread().max_blocking_threads(1).build().unwrap();
    runtime.block_on(async {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("f"), "one\ntwo\n").unwrap();
        let edit = |old, new| json!({"path": "f", "oldText": old, "newText": new});
        let mut updated = Call::new("edit", edit("one", "ONE"), root.path());
        let ready = std::sync::Arc::new(tokio::sync::Notify::new());
        let notify = ready.clone();
        updated.state = RendererState::live(move || notify.notify_one());
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let occupied = tokio::task::spawn_blocking(move || gate.recv());
        let pending = ["", " edit f", ""];
        assert_eq!(updated.header(), pending);
        updated.args = edit("two", "TWO");
        assert_eq!(updated.header(), pending);

        let mut applied = Call::new("edit", updated.args.clone(), root.path());
        applied.state = RendererState::live(|| {});
        assert_eq!(applied.header(), pending);
        let result = ToolResultView { details: Some(json!({"diff": "+1 applied"})), ..Default::default() };
        applied.result(&result);
        release.send(()).unwrap();
        occupied.await.unwrap().unwrap();
        ready.notified().await;
        assert_eq!(updated.header(), Call::new("edit", updated.args.clone(), root.path()).header());
        assert!(applied.header().iter().any(|line| line.trim() == "+1 applied"));
    });
}

#[test]
fn generic_headers_list_arguments() {
    let collapsed = format_tool_call_with_args("mcp_tool", &json!({"query": "rust", "limit": 3}), false);
    assert_eq!(pi_tui::strip_terminal_sequences(&collapsed), "mcp_tool query=\"rust\" limit=3");
    let expanded = format_tool_call_with_args("mcp_tool", &json!({"text": "a\nb"}), true);
    assert_eq!(pi_tui::strip_terminal_sequences(&expanded), "mcp_tool\n  text: a\n    b");
    let long = format_tool_call_with_args("t", &json!({"v": "x".repeat(200)}), false);
    assert!(pi_tui::strip_terminal_sequences(&long).ends_with("..."));
}

#[test]
fn mcp_results_preview_five_lines_and_name_the_full_output() {
    let cwd = Path::new("/work");
    let renderer = Rc::new(McpRenderer::from_tool_name("mcp__github__search").unwrap());
    let mut call = Call::with(renderer, json!({"q": "pi"}), cwd);
    assert_eq!(call.header(), ["github/search q=\"pi\""]);
    let lines: Vec<String> = (1..=8).map(|n| format!("row {n}")).collect();
    let result =
        ToolResultView { details: Some(json!({"fullOutputPath": "/tmp/mcp.txt"})), ..output(&lines.join("\n")) };
    let rendered = call.result(&result);
    assert_eq!(rendered[..6], ["", "row 1", "row 2", "row 3", "row 4", "row 5"], "{rendered:?}");
    assert!(rendered[6].starts_with("... (3 more lines,"), "{rendered:?}");
    assert_eq!(rendered[7], "Full output: /tmp/mcp.txt");
    call.expanded = true;
    assert_eq!(call.result(&result).len(), 9);
}

#[test]
fn codemode_lists_nested_calls_and_drops_the_script_header() {
    let cwd = Path::new("/work");
    let mut call = Call::new("codemode", json!({"code": "const a = 1;\nreturn a;"}), cwd);
    assert_eq!(call.header(), ["codemode", "const a = 1;", "return a;"]);
    let calls = json!([
        {"id": "c/1", "name": "read", "args": "{\"path\":\"a\"}", "status": "ok", "durationMs": 12.0},
        {"id": "c/2", "name": "models.complete", "args": "", "status": "ok", "durationMs": 1500.0, "cost": 0.02},
        {"id": "c/3", "name": "models.complete", "args": "", "status": "error", "cost": 0.0012, "error": "boom"}
    ]);
    let result = ToolResultView {
        content: vec![
            ContentBlock::text("Script completed\nWall time 0.5 seconds\nOutput:\n"),
            ContentBlock::text("done"),
        ],
        details: Some(json!({"calls": calls})),
        ..ToolResultView::default()
    };
    let rendered = call.result(&result);
    assert_eq!(
        rendered,
        [
            "",
            "✓ read {\"path\":\"a\"} 12ms",
            "✓ models.complete 1.5s $0.02",
            "✗ models.complete $0.0012",
            "Model calls: $0.02",
            "",
            "done",
            "",
            "Took 1.5s"
        ]
    );
    call.expanded = true;
    assert!(call.result(&result).contains(&"    boom".to_string()));
}

// Upstream #10708: codemode rows show `Elapsed` while the script runs and `Took` when it ended.
#[test]
fn codemode_rows_show_elapsed_while_running_and_took_when_finished() {
    let cwd = Path::new("/work");
    let mut call = Call::new("codemode", json!({"code": ""}), cwd);
    call.header();
    let running = ToolResultView { details: Some(json!({"calls": []})), ..ToolResultView::default() };
    let lines = call.partial(&running);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[1].starts_with("Elapsed ") && lines[1].ends_with('s'), "{lines:?}");

    let lines = call.result(&running);
    assert_eq!(lines, ["", "Took 1.5s"]);
}

// Upstream #10971: a running codemode row highlights its script once across progress, timer
// ticks, expanding and completion.
#[test]
fn codemode_highlights_the_script_once_across_redraws() {
    let _state = crate::theme::tests::global_state();
    let cwd = Path::new("/work");
    let calls = crate::theme::tests::with_stable_theme(|| {
        let mut call = Call::new("codemode", json!({"code": "await tools.read({});"}), cwd);
        let calls = crate::highlight::highlight_calls();
        call.header();
        let running = ToolResultView { details: Some(json!({"calls": []})), ..ToolResultView::default() };
        call.partial(&running);
        call.header();
        call.expanded = true;
        call.header();
        call.result(&ToolResultView { details: Some(json!({"calls": []})), ..output("done") });
        call.header();
        crate::highlight::highlight_calls() - calls
    });
    assert_eq!(calls, 1);
}

// Upstream #10971: a streamed write highlights only its changed lines, and a complete one its
// file once across updates and expand toggles.
#[test]
fn write_highlights_unchanged_first_lines_and_a_complete_file_only_once() {
    let _state = crate::theme::tests::global_state();
    let cwd = Path::new("/work");
    let content: Vec<String> = (0..60).map(|i| format!("const v{i} = {i};")).collect();
    let content = content.join("\n");
    let (streamed, complete, expanded) = crate::theme::tests::with_stable_theme(|| {
        let mut call = Call::new("write", json!({"path": "a.ts", "content": content}), cwd);
        call.args_complete = false;
        call.header();
        call.args = json!({"path": "a.ts", "content": format!("{content} //")});
        call.header();
        let calls = crate::highlight::highlight_calls();
        // Only the changed last line is highlighted again.
        call.args = json!({"path": "a.ts", "content": format!("{content} // more")});
        call.header();
        let streamed = crate::highlight::highlight_calls() - calls;

        call.args_complete = true;
        call.header();
        call.expanded = true;
        let expanded = call.header();
        call.expanded = false;
        call.header();
        (streamed, crate::highlight::highlight_calls() - calls, expanded)
    });
    assert_eq!(streamed, 1);
    assert_eq!(complete, 2);
    assert_eq!(expanded.len(), 62, "{expanded:?}");
    assert_eq!(expanded[61], "const v59 = 59; // more");
}

// Rust-only: upstream keeps a streamed write's old colors after a theme switch.
#[test]
fn write_rehighlights_a_streamed_file_after_a_theme_switch() {
    let _state = crate::theme::tests::global_state();
    let cwd = Path::new("/work");
    let content: Vec<String> = (0..60).map(|i| format!("const v{i} = {i};")).collect();
    let content = content.join("\n");
    let ansi_header = |call: &mut Call<'_>| {
        let renderer = call.renderer.clone();
        let component = renderer.render_call(&mut call.context(false, false));
        component.borrow_mut().render(80)
    };
    let streamed = |args: &Value| {
        let mut call = Call::new("write", args.clone(), cwd);
        call.args_complete = false;
        call.expanded = true;
        call
    };
    let args = json!({"path": "a.ts", "content": content});
    let mut call = streamed(&args);
    let dark = ansi_header(&mut call);

    crate::theme::init_theme(Some("light"), false);
    let light = ansi_header(&mut call);
    assert_ne!(light, dark);
    assert_eq!(light, ansi_header(&mut streamed(&args)));
    let longer = json!({"path": "a.ts", "content": format!("{content} //")});
    call.args = longer.clone();
    assert_eq!(ansi_header(&mut call), ansi_header(&mut streamed(&longer)));
}
