//! Non-interactive mode (upstream `modes/print-mode.ts`): run the prompts, then print the
//! final response (text), or the session header and every session event as JSON lines (json).

use std::sync::{Arc, Mutex};

use pi_ai::{AssistantMessage, ContentBlock, Message, StopReason};
use serde_json::Value;

use crate::agent_session::{AgentSession, AgentSessionRuntime, PromptOptions, RUN_LIMIT_EXIT_CODE};
use crate::cli::OutputMode;
use crate::extension_ui::ExtensionMode;
use crate::extensions::ExtensionBindings;
use crate::messages::{CustomMessage, CustomRole};
use crate::output_schema::{OUTPUT_SCHEMA_EXIT_CODE, OutputSchema, correction_prompt};
use crate::session::EntryData;

/// One JSON line on the real stdout, which the stdout guard keeps for protocol output.
fn write_line(line: &str) {
    let _ = crate::diagnostics::write_raw_stdout(&format!("{line}\n"));
}

/// The session that prints events, with its listener id.
type Subscribed = Option<(Arc<AgentSession>, u64)>;

/// Subscribe the active session to stdout; the runtime rebinds it after session switches.
fn bind_json_output(runtime: &AgentSessionRuntime) {
    let current: Arc<Mutex<Subscribed>> = Arc::new(Mutex::new(None));
    let bind = move |session: &Arc<AgentSession>| {
        let mut current = current.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((previous, id)) = current.take() {
            previous.unsubscribe(id);
        }
        let id = session.subscribe(|event| {
            if event.is_json_event() {
                let _ = crate::diagnostics::write_raw_stdout(&event.to_json_line());
            }
        });
        *current = Some((session.clone(), id));
    };
    bind(&runtime.session());
    runtime.set_rebind_session(Some(Arc::new(bind)));
}

/// The append-only session log before the last prompt, not the projected transcript that
/// recovery and compaction can shorten.
struct PromptStart {
    generation: u64,
    entries: usize,
}

impl PromptStart {
    fn capture(session: &AgentSession) -> Self {
        let manager = session.session_manager();
        Self { generation: manager.generation(), entries: manager.entry_count() }
    }

    fn has_reply(&self, session: &AgentSession) -> bool {
        // A command can switch sessions. A replacement that only loaded history has no new reply.
        if session.runs_started() == 0 {
            return false;
        }
        let manager = session.session_manager();
        let start = if manager.generation() == self.generation { self.entries } else { 0 };
        let entries = &manager.entries()[start..];
        let Some(index) = entries.iter().rposition(|entry| entry.is_message_role("assistant")) else {
            return false;
        };
        // The trigger itself can be a custom message. If recovery omitted its reply, skipping
        // custom messages in the projection would reveal the previous turn's answer.
        let id = entries[index].id();
        let edit = entries[index + 1..].iter().rev().find_map(|entry| match entry.data() {
            EntryData::ContextEdit { target_id, replacement } if target_id == id => Some(replacement),
            _ => None,
        });
        edit.is_none_or(Option::is_some)
    }
}

/// What `--output-schema` made of the final response.
enum Outcome {
    /// No schema, or a run limit stopped the run.
    Plain(PromptStart),
    Valid(Value),
    Invalid(Vec<String>),
    /// The last response is an error or aborted.
    Failed(String),
}

/// Run `initial_message` with `initial_images`, then each of `messages`. Returns the exit code:
/// 1 when a prompt fails or the last response is an error or aborted (text mode or a schema),
/// [`RUN_LIMIT_EXIT_CODE`] for a run limit, and [`OUTPUT_SCHEMA_EXIT_CODE`] for a schema mismatch.
pub async fn run_print_mode(
    runtime: &Arc<AgentSessionRuntime>,
    mode: OutputMode,
    initial_message: Option<String>,
    initial_images: Vec<ContentBlock>,
    messages: Vec<String>,
    output_schema: Option<OutputSchema>,
) -> i32 {
    let json = mode == OutputMode::Json;
    if json {
        let header = serde_json::Value::Object(runtime.session().session_manager().header_raw().clone());
        write_line(&header.to_string());
        bind_json_output(runtime);
    }
    let bindings = ExtensionBindings {
        mode: if json { ExtensionMode::Json } else { ExtensionMode::Print },
        runtime: Some(Arc::downgrade(runtime)),
        on_error: Some(Arc::new(|error: &crate::extensions::ExtensionError| {
            eprintln!("Extension error ({}): {}", error.extension_path, error.error);
        })),
        ..ExtensionBindings::default()
    };
    // Binding runs inside the signal guard below: upstream installs its listeners first, so a
    // signal during `session_start` handlers still disposes the runtime.
    let result = async {
        let mut start = PromptStart::capture(&runtime.session());
        runtime.session().bind_extensions(bindings).await;
        if let Some(text) = initial_message {
            let options = PromptOptions { images: initial_images, ..PromptOptions::default() };
            runtime.session().prompt_with(&text, options).await?;
        }
        // Commands can start a turn in the background. Settle it before taking the next boundary.
        runtime.session().wait_for_idle().await;
        for message in &messages {
            let session = runtime.session();
            if session.run_limit_stop().is_some() {
                break;
            }
            start = PromptStart::capture(&session);
            session.prompt(message, Vec::new()).await?;
            runtime.session().wait_for_idle().await;
        }
        let session = runtime.session();
        let registered =
            |name: &str| session.extension_runner().is_some_and(|runner| runner.registry().flag(name).is_some());
        match output_schema.and_then(|schema| schema.unclaimed(registered)) {
            Some(schema) => structured_output(&session, &schema, start).await,
            None => anyhow::Ok(Outcome::Plain(start)),
        }
    };
    // SIGTERM and SIGHUP (Ctrl+Break and console close on Windows) and Ctrl+C stop the run. The
    // prompts keep running while the runtime is disposed, so the abort can settle the agent loop,
    // and a background response gets its cancel request out. A second Ctrl+C exits at once.
    let mut work = std::pin::pin!(result);
    let result = tokio::select! {
        biased;
        code = stop_signal() => {
            crate::signals::kill_tracked_detached_children();
            runtime.set_rebind_session(None);
            let cleanup = async {
                let mut dispose = std::pin::pin!(runtime.dispose());
                let mut work_done = false;
                loop {
                    tokio::select! {
                        () = &mut dispose => break,
                        _ = &mut work, if !work_done => work_done = true,
                    }
                }
                pi_ai::settle_background_responses(BACKGROUND_SETTLE_TIMEOUT).await;
            };
            tokio::select! {
                () = cleanup => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            let _ = crate::diagnostics::flush_raw_stdout();
            crate::signals::exit_process(code);
        }
        result = &mut work => result,
    };
    let app = crate::resources::brand::APP_NAME;
    let code = match (result, runtime.session().run_limit_stop()) {
        (_, Some(stop)) => {
            eprintln!("{app}: {}", stop.message());
            RUN_LIMIT_EXIT_CODE
        }
        (Err(error), None) => {
            eprintln!("{error:#}");
            1
        }
        (Ok(Outcome::Valid(value)), None) => {
            let line = if json { serde_json::json!({ "type": "output", "value": value }) } else { value };
            write_line(&line.to_string());
            0
        }
        (Ok(Outcome::Invalid(errors)), None) => {
            let list: String = errors.iter().map(|error| format!("\n  {error}")).collect();
            eprintln!("{app}: the final response does not match --output-schema:{list}");
            OUTPUT_SCHEMA_EXIT_CODE
        }
        (Ok(Outcome::Failed(message)), None) => {
            eprintln!("{message}");
            1
        }
        (Ok(Outcome::Plain(_)), None) if json => 0,
        (Ok(Outcome::Plain(start)), None) => print_final_response(&runtime.session(), &start),
    };
    runtime.set_rebind_session(None);
    runtime.dispose().await;
    let _ = crate::diagnostics::flush_raw_stdout();
    code
}

fn final_response(session: &AgentSession, start: &PromptStart) -> Option<AssistantMessage> {
    let has_reply = start.has_reply(session);
    session.with_state(|state| {
        let last = if has_reply {
            state.messages.iter().rfind(|message| message.role() != CustomMessage::ROLE)
        } else {
            state.messages.last()
        };
        match last {
            Some(Message::Assistant(last)) => Some(last.clone()),
            _ => None,
        }
    })
}

/// `--output-schema`: check the last response, sending corrective prompts with the errors while
/// retries remain.
async fn structured_output(
    session: &AgentSession,
    schema: &OutputSchema,
    mut start: PromptStart,
) -> anyhow::Result<Outcome> {
    let mut retries = schema.retries();
    loop {
        if session.run_limit_stop().is_some() {
            return Ok(Outcome::Plain(start));
        }
        let Some(last) = final_response(session, &start) else {
            return Ok(Outcome::Invalid(vec!["there is no response to check".into()]));
        };
        if let Some(message) = failure(&last) {
            return Ok(Outcome::Failed(message));
        }
        let text: Vec<&str> = last
            .content
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        match schema.check(&text.join("\n")) {
            Ok(value) => return Ok(Outcome::Valid(value)),
            Err(errors) if retries == 0 => return Ok(Outcome::Invalid(errors)),
            Err(errors) => {
                retries -= 1;
                start = PromptStart::capture(session);
                session.prompt(&correction_prompt(&errors), Vec::new()).await?;
                session.wait_for_idle().await;
            }
        }
    }
}

/// The message to report when `last` is an error or aborted.
fn failure(last: &AssistantMessage) -> Option<String> {
    let reason = match last.stop_reason {
        StopReason::Error => "error",
        StopReason::Aborted => "aborted",
        _ => return None,
    };
    let message = last.error_message.clone().filter(|message| !message.is_empty());
    Some(message.unwrap_or_else(|| format!("Request {reason}")))
}

fn print_final_response(session: &AgentSession, start: &PromptStart) -> i32 {
    let Some(last) = final_response(session, start) else { return 0 };
    if let Some(message) = failure(&last) {
        eprintln!("{message}");
        return 1;
    }
    for block in &last.content {
        if let ContentBlock::Text { text, .. } = block {
            let _ = crate::diagnostics::write_raw_stdout(&format!("{text}\n"));
        }
    }
    let _ = crate::diagnostics::flush_raw_stdout();
    if last.stop_reason == StopReason::Length {
        eprintln!("Response was truncated: the model reached its output token limit.");
        return 1;
    }
    0
}

/// Long enough for an aborted background response to be cancelled on the server.
const BACKGROUND_SETTLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// A stop signal and its exit code: SIGTERM, SIGHUP, or Ctrl+C (130).
async fn stop_signal() -> i32 {
    tokio::select! {
        code = crate::signals::termination_signal() => code,
        Ok(()) = tokio::signal::ctrl_c() => crate::signals::SIGINT_EXIT_CODE,
    }
}
