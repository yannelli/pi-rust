//! Port of upstream `test/harness-submit-in-commit.test.ts` as of `cc9c52310`: admission for hosts that must not
//! start runs, `WhenIdle::Reject`, and `submit_in(tx, draft)` inside the caller's commit (#11149).

use crate::support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use pi_ai::{AssistantMessage, StopReason};
use pi_chord::{AbortController, ChordError, Json, with_abort_signal, with_telemetry};
use pi_durable::documents::{DocSpec, DocToken, LatestConversation, LatestFork, define_doc};
use pi_durable::harness::inbox::INBOX_DOC;
use pi_durable::harness::live::LIVE_DOC;
use pi_durable::harness::*;
use pi_durable::session::Tx;
use pi_durable::storage::MemoryStorage;
use pi_durable::tasks::TaskOptions;
use pi_durable::testing::faux::{
    FauxMessageOptions, FauxResponseStep, RegisterFauxProviderOptions, faux_assistant_message, faux_text,
    faux_tool_call_with_id,
};
use pi_durable::{
    ConversationId, ConversationOwnership, DurableError, EntryDraft, StorageWrite, SubmissionId, SubmissionRecord,
    SubmissionStatus, SubmissionType, TaskOutcome, TaskState,
};
use pi_telemetry::{
    AttributeValue, InMemoryTelemetryContext, RecordedTelemetrySpan, SpanOptions, SpanOutcome, TelemetryContext,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use support::chat::{add_tool, answer, call, no_parameters};
use support::harness_support::*;
use support::task_support::completed;
use support::{ControlledStorage, Deferred};
use tokio::sync::Notify;

fn setup() -> ChatSetup {
    chat_setup(RegisterFauxProviderOptions::default())
}

fn steer_unless_idle(text: &str) -> SubmissionDraft {
    SubmissionDraft::input(text).with_when_busy(WhenBusy::Steer).with_when_idle(WhenIdle::Reject)
}

async fn run_of(harness: &Harness, id: ConversationId) -> Option<Value> {
    let live = harness.snapshot(&LIVE_DOC, id, &ctx()).await.unwrap();
    live.and_then(|live| live.get("run").map(|run| run.to_serde()))
}

#[tokio::test]
async fn rejects_input_to_an_idle_conversation_without_writing() {
    let storage = Arc::new(ControlledStorage::default());
    let (harness, root) = open_chat(storage.clone(), &setup()).await;
    let commits = storage.commit_count();
    let error = root.submit(steer_unless_idle("hi"), &ctx()).await.err().unwrap();
    assert!(matches!(error, DurableError::ConversationIdle(id) if id == root.id), "{error:?}");
    assert_eq!((error.name(), error.to_string()), ("ConversationIdle", format!("Conversation {} is idle", root.id)));
    assert_eq!(storage.commit_count(), commits);
    assert_eq!(run_of(&harness, root.id).await, None);
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn rejects_input_to_an_idle_conversation_that_keeps_queued_items_after_a_failed_run() {
    let setup = setup();
    let (requested, failing) = (Arc::new(Notify::new()), Deferred::default());
    let (notify, held) = (requested.clone(), failing.clone());
    let failure = FauxResponseStep::async_factory(move |_, _, _, _| {
        let (notify, held) = (notify.clone(), held.clone());
        Box::pin(async move {
            notify.notify_one();
            held.wait().await;
            let options = FauxMessageOptions {
                stop_reason: Some(StopReason::Error),
                error_message: Some("Invalid request".into()),
                ..FauxMessageOptions::default()
            };
            Ok(faux_assistant_message(Vec::new(), options))
        })
    });
    setup.faux.set_responses([failure]);
    let (harness, root) = open_chat(Arc::new(ControlledStorage::default()), &setup).await;
    let first = root.submit(SubmissionDraft::input("first"), &ctx()).await.unwrap();
    requested.notified().await;
    let queued = root.submit(SubmissionDraft::input("queued"), &ctx()).await.unwrap();
    failing.resolve();
    let settled = first.wait(&ctx()).await.unwrap();
    assert_eq!((settled.status, settled.reason.as_deref()), (SubmissionStatus::Unanswered, Some("model_error")));
    harness.wait_for_idle(&ctx()).await.unwrap();
    let error = root.submit(steer_unless_idle("steer"), &ctx()).await.err().unwrap();
    assert!(matches!(error, DurableError::ConversationIdle(_)), "{error:?}");
    assert_eq!(queued.status(&ctx()).await.unwrap().status, SubmissionStatus::Queued);
    assert_eq!(run_of(&harness, root.id).await, None);
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn steers_a_working_run() {
    let setup = setup();
    let (step, reached) = unanswered();
    setup.faux.set_responses([step]);
    let (harness, root) = open_chat(Arc::new(ControlledStorage::default()), &setup).await;
    let first = root.submit(SubmissionDraft::input("work"), &ctx()).await.unwrap();
    reached.notified().await;
    let steer = root.submit(steer_unless_idle("also this"), &ctx()).await.unwrap();
    let record = steer.status(&ctx()).await.unwrap();
    assert_eq!((record.kind, record.status), (SubmissionType::Input, SubmissionStatus::Queued));
    let inbox = harness.snapshot(&INBOX_DOC, root.id, &ctx()).await.unwrap().unwrap().to_serde();
    assert_eq!(inbox["items"], json!([{ "id": steer.id, "mode": "steer", "content": "also this" }]));
    assert_eq!(run_of(&harness, root.id).await.unwrap()["inputs"], json!([first.id]));
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn returns_the_submission_of_a_known_request_id_also_once_idle() {
    let setup = setup();
    setup.faux.set_responses([answer("done")]);
    let (harness, root) = open_chat(Arc::new(ControlledStorage::default()), &setup).await;
    let first = root.submit(SubmissionDraft::input("work").with_request_id("r1"), &ctx()).await.unwrap();
    first.wait(&ctx()).await.unwrap();
    let again = root.submit(steer_unless_idle("work").with_request_id("r1"), &ctx()).await.unwrap();
    assert_eq!(again.id, first.id);
    // Deduplication runs before the idle rejection in the caller's commit too.
    let draft = steer_unless_idle("work").with_request_id("r1");
    assert_eq!(commit_submit(&harness, &root, draft, &ctx()).await.unwrap(), first.id);
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn rejects_through_a_tool_s_conversation_handle() {
    let setup = setup();
    let other = Arc::new(Mutex::new(None::<ConversationId>));
    let rejection = Arc::new(Mutex::new(None::<DurableError>));
    let (target, sink) = (other.clone(), rejection.clone());
    let nudge = define_tool("nudge", "Steers another conversation", no_parameters(), move |_, api, context| {
        let (target, sink) = (target.clone(), sink.clone());
        async move {
            let id = target.lock().unwrap().unwrap();
            let handle = api.conversation(id, &context).await?.unwrap();
            let error = handle.submit(steer_unless_idle("nudge"), &context).await.err();
            *sink.lock().unwrap() = error;
            Ok(ToolExecutionResult::text("nudged"))
        }
    });
    add_tool(&setup, nudge);
    setup.faux.set_responses([call("nudge", "c1"), answer("ok")]);
    let (harness, root) = open_chat(Arc::new(ControlledStorage::default()), &setup).await;
    let options = CreateOptions::owned(ConversationOwnership::Ownerless).with_agent(AgentChange::model(faux_model()));
    let created = harness.create_conversation(options, &ctx()).await.unwrap();
    *other.lock().unwrap() = Some(created.id);
    root.submit(SubmissionDraft::input("go"), &ctx()).await.unwrap().wait(&ctx()).await.unwrap();
    let error = rejection.lock().unwrap().take();
    assert!(matches!(error, Some(DurableError::ConversationIdle(id)) if id == created.id), "{error:?}");
    assert_eq!(run_of(&harness, created.id).await, None);
    harness.close(&ctx()).await.unwrap();
}

#[test]
fn a_write_draft_takes_no_idle_policy() {
    let write = SubmissionDraft::write(pi_durable::EntryDraft::new("note")).with_when_idle(WhenIdle::Reject);
    assert!(matches!(write, SubmissionDraft::Write { .. }));
    assert_eq!(serde_json::to_value(WhenIdle::Reject).unwrap(), json!("reject"));
}

// ─── submit inside the caller's commit ──────────────────────────────────────

/// A host's own conversation document.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Sent {
    ids: Vec<SubmissionId>,
}

static SENT_DOC: LazyLock<DocToken<Sent, LatestConversation>> = LazyLock::new(|| {
    define_doc(DocSpec::new("test.sent", 1, LatestConversation(LatestFork::Initial), Sent::default, |_, _, _| {
        Ok(false)
    }))
    .unwrap()
});

fn failure() -> FauxResponseStep {
    let options = FauxMessageOptions {
        stop_reason: Some(StopReason::Error),
        error_message: Some("Invalid request".into()),
        ..FauxMessageOptions::default()
    };
    faux_assistant_message(Vec::new(), options).into()
}

fn steer(text: &str) -> SubmissionDraft {
    SubmissionDraft::input(text).with_when_busy(WhenBusy::Steer)
}

fn data_entry(kind: &str, data: Value) -> EntryDraft {
    EntryDraft { data: Some(Json::from(data)), ..EntryDraft::new(kind) }
}

/// Open a chat whose run hangs until aborted, and wait until it works on its first input.
async fn open_busy(storage: Arc<ControlledStorage>) -> (Harness, Conversation, Submission) {
    let setup = setup();
    let (step, reached) = unanswered();
    setup.faux.set_responses([step]);
    let (harness, root) = open_chat(storage, &setup).await;
    let first = root.submit(SubmissionDraft::input("work"), &ctx()).await.unwrap();
    reached.notified().await;
    (harness, root, first)
}

/// Open a chat whose Harness records telemetry.
async fn open_traced(setup: &ChatSetup, telemetry: &InMemoryTelemetryContext) -> (Harness, Conversation) {
    let options = setup.options().with_telemetry(Arc::new(telemetry.clone()));
    open_chat_with(Arc::new(MemoryStorage::new()), setup, options).await
}

/// `conversation.submit_in(tx, draft)` in a Harness commit of its own.
async fn commit_submit(
    harness: &Harness,
    conversation: &Conversation,
    draft: SubmissionDraft,
    context: &pi_chord::Context,
) -> Result<SubmissionId, DurableError> {
    let conversation = conversation.clone();
    harness.commit(move |tx: Tx| async move { conversation.submit_in(&tx, draft).await }, context).await
}

/// Install tool `hold`, which reports its call and waits for `release`.
fn add_hold(setup: &ChatSetup) -> (Deferred, Deferred) {
    let (reached, release) = (Deferred::default(), Deferred::default());
    let (entered, held) = (reached.clone(), release.clone());
    let hold = define_tool("hold", "Holds until released", no_parameters(), move |_, _, _| {
        let (entered, held) = (entered.clone(), held.clone());
        async move {
            entered.resolve();
            held.wait().await;
            Ok(ToolExecutionResult::text("held"))
        }
    });
    add_tool(setup, hold);
    (reached, release)
}

/// Settled record of submission `id`, polled without asking for progress (`Submission::wait()` would).
async fn settled_status(harness: &Harness, id: SubmissionId) -> SubmissionRecord {
    let submission = harness.submission(id, &ctx()).await.unwrap().unwrap();
    wait_for(|| {
        let submission = submission.clone();
        async move { submission.status(&ctx()).await.unwrap().status.is_settled() }
    })
    .await;
    submission.status(&ctx()).await.unwrap()
}

async fn inbox_ids(harness: &Harness, id: ConversationId) -> Value {
    let inbox = harness.snapshot(&INBOX_DOC, id, &ctx()).await.unwrap().unwrap().to_serde();
    Value::Array(inbox["items"].as_array().unwrap().iter().map(|item| item["id"].clone()).collect())
}

fn submit_span(spans: &[RecordedTelemetrySpan], id: SubmissionId) -> &RecordedTelemetrySpan {
    let id = AttributeValue::from(id.get());
    spans
        .iter()
        .find(|span| span.name == "pi.durable.submit" && span.attributes.get("submission.id") == Some(&id))
        .unwrap()
}

fn named<'a>(spans: &'a [RecordedTelemetrySpan], name: &str) -> &'a RecordedTelemetrySpan {
    spans.iter().find(|span| span.name == name).unwrap()
}

async fn generation(harness: &Harness) -> pi_durable::TaskRecord {
    let tasks = harness.inspect(&ctx()).await.unwrap().tasks;
    tasks.into_iter().find(|task| task.record.kind == "pi.generation").unwrap().record
}

#[tokio::test]
async fn admits_with_the_host_s_own_check_and_writes_in_one_commit() {
    let storage = Arc::new(ControlledStorage::default());
    let (harness, root, first) = open_busy(storage.clone()).await;
    let commits = storage.commit_count();
    let (target, conversation) = (root.clone(), root.id);
    let change = move |tx: Tx| async move {
        if tx.doc(&LIVE_DOC, conversation).await?.get()?.run.is_none() {
            return Err(DurableError::error("not working"));
        }
        // The host's own document write may come before the admission.
        let sent = tx.doc(&SENT_DOC, conversation).await?;
        let admitted = target.submit_in(&tx, steer("steer")).await?;
        sent.edit(|state| state.ids.push(admitted))?;
        // The host's own table write comes after it.
        tx.append_entry(conversation, data_entry("app.sent", json!({ "submission": admitted }))).await?;
        Ok(admitted)
    };
    let id = harness.commit(change, &ctx()).await.unwrap();
    assert_eq!(storage.commit_count(), commits + 1);
    let writes = storage.last_commit();
    assert!(writes.iter().any(|write| matches!(write, StorageWrite::Submission { value } if value.id == id)));
    assert!(writes.iter().any(|write| matches!(write, StorageWrite::Entry { value } if value.kind == "app.sent")));
    let sent = harness.snapshot(&SENT_DOC, root.id, &ctx()).await.unwrap().unwrap().to_serde();
    assert_eq!(sent["ids"], json!([id]));
    let inbox = harness.snapshot(&INBOX_DOC, root.id, &ctx()).await.unwrap().unwrap().to_serde();
    assert_eq!(inbox["items"], json!([{ "id": id, "mode": "steer", "content": "steer" }]));
    assert_eq!(run_of(&harness, root.id).await.unwrap()["inputs"], json!([first.id]));
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn is_rolled_back_with_the_commit_when_the_callback_fails_later() {
    let storage = Arc::new(ControlledStorage::default());
    let (harness, root) = open_chat(storage.clone(), &setup()).await;
    let commits = storage.commit_count();
    let target = root.clone();
    let change = move |tx: Tx| async move {
        target.submit_in(&tx, SubmissionDraft::input("hi").with_request_id("r1")).await?;
        Err::<(), _>(DurableError::error("host check failed"))
    };
    let error = harness.commit(change, &ctx()).await.unwrap_err();
    assert_eq!(error.to_string(), "host check failed");
    assert_eq!(storage.commit_count(), commits);
    assert_eq!(run_of(&harness, root.id).await, None);
    let id = root.id;
    let found = harness.commit(move |tx: Tx| async move { tx.submission_by_request(id, "r1").await }, &ctx());
    assert_eq!(found.await.unwrap(), None);
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn leaves_no_submission_and_no_run_when_storage_fails_the_commit_also_after_reopening() {
    let storage = Arc::new(ControlledStorage::default());
    let setup = setup();
    let (harness, root) = open_chat(storage.clone(), &setup).await;
    storage.fail_next_commit(DurableError::error("disk full"));
    let (target, id) = (root.clone(), root.id);
    let change = move |tx: Tx| async move {
        target.submit_in(&tx, SubmissionDraft::input("hi").with_request_id("r1")).await?;
        tx.append_entry(id, EntryDraft::new("app.sent")).await?;
        Ok(())
    };
    let error = harness.commit(change, &ctx()).await.unwrap_err();
    assert!(error.to_string().contains("disk full"), "{error}");
    harness.closed().await;
    storage.reopen();
    let (reopened, again) = open_chat(storage.clone(), &setup).await;
    assert_eq!(again.id, root.id);
    let found = reopened.commit(move |tx: Tx| async move { tx.submission_by_request(id, "r1").await }, &ctx());
    assert_eq!(found.await.unwrap(), None);
    assert_eq!(conversation_tasks(&reopened, &again).await, []);
    assert_eq!(all_entries(&again).await, []);
    assert_eq!(run_of(&reopened, root.id).await, None);
    reopened.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn starts_the_run_of_an_idle_input_once_the_commit_is_stored() {
    let setup = setup();
    setup.faux.set_responses([answer("answer")]);
    // No `resume()`: the admission asks for progress itself.
    let (harness, root) = open_chat(Arc::new(ControlledStorage::default()), &setup).await;
    let id = commit_submit(&harness, &root, SubmissionDraft::input("hi"), &ctx()).await.unwrap();
    let record = settled_status(&harness, id).await;
    assert_eq!((record.kind, record.status), (SubmissionType::Input, SubmissionStatus::Done));
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn queues_a_model_visible_write_while_busy_and_places_it_at_the_next_boundary() {
    let setup = setup();
    let (reached, release) = add_hold(&setup);
    setup.faux.set_responses([call("hold", "c1"), answer("answer")]);
    let (harness, root) = open_chat(Arc::new(ControlledStorage::default()), &setup).await;
    let first = root.submit(SubmissionDraft::input("work"), &ctx()).await.unwrap();
    reached.wait().await;
    let note = SubmissionDraft::write(queued_note("a note the model sees"));
    let id = commit_submit(&harness, &root, note, &ctx()).await.unwrap();
    assert_eq!(inbox_ids(&harness, root.id).await, json!([id]));
    release.resolve();
    assert_eq!(first.wait(&ctx()).await.unwrap().status, SubmissionStatus::Done);
    let record = settled_status(&harness, id).await;
    assert_eq!((record.kind, record.status), (SubmissionType::Write, SubmissionStatus::Done));
    assert!(record.entry.is_some());
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn deduplicates_request_ids() {
    let storage = Arc::new(ControlledStorage::default());
    let (harness, root, _) = open_busy(storage.clone()).await;
    let draft = || steer("steer").with_request_id("r1");
    let first = commit_submit(&harness, &root, draft(), &ctx()).await.unwrap();
    let commits = storage.commit_count();
    assert_eq!(commit_submit(&harness, &root, draft(), &ctx()).await.unwrap(), first);
    assert_eq!(storage.commit_count(), commits);
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn rejects_before_any_write_so_the_callback_may_handle_the_rejection() {
    let storage = Arc::new(ControlledStorage::default());
    let (harness, root) = open_chat(storage.clone(), &setup()).await;
    let commits = storage.commit_count();
    let target = root.clone();
    let change = move |tx: Tx| async move {
        Ok(match target.submit_in(&tx, steer_unless_idle("hi")).await {
            Ok(_) => "admitted",
            Err(DurableError::ConversationIdle(_)) => "idle",
            Err(_) => "other",
        })
    };
    assert_eq!(harness.commit(change, &ctx()).await.unwrap(), "idle");
    assert_eq!(storage.commit_count(), commits);
    assert_eq!(run_of(&harness, root.id).await, None);
    harness.close(&ctx()).await.unwrap();
}

/// A commit that appends an entry, then admits `draft`.
async fn admit_after_append(harness: &Harness, conversation: &Conversation, draft: SubmissionDraft) -> DurableError {
    let (target, id) = (conversation.clone(), conversation.id);
    let change = move |tx: Tx| async move {
        tx.append_entry(id, EntryDraft::new("app.note")).await?;
        target.submit_in(&tx, draft).await?;
        Ok(())
    };
    harness.commit(change, &ctx()).await.unwrap_err()
}

#[tokio::test]
async fn fails_with_read_after_write_after_a_table_write_of_the_commit_on_every_path() {
    let (harness, root, _) = open_busy(Arc::new(ControlledStorage::default())).await;
    // A busy input without request ID or trace reads no table, and is still refused.
    let error = admit_after_append(&harness, &root, steer("steer")).await;
    assert!(matches!(error, DurableError::ReadAfterWrite(_)), "{error:?}");
    assert_eq!(error.to_string(), "submit(tx, draft) cannot read tables after the first table write");
    let target = root.clone();
    let twice = move |tx: Tx| async move {
        target.submit_in(&tx, steer("one")).await?;
        target.submit_in(&tx, steer("two")).await?;
        Ok(())
    };
    let error = harness.commit(twice, &ctx()).await.unwrap_err();
    assert!(matches!(error, DurableError::ReadAfterWrite(_)), "{error:?}");
    assert_eq!(inbox_ids(&harness, root.id).await, json!([]));

    let (idle, idle_root) = open_chat(Arc::new(ControlledStorage::default()), &setup()).await;
    let error = admit_after_append(&idle, &idle_root, SubmissionDraft::input("hi")).await;
    assert!(matches!(error, DurableError::ReadAfterWrite(_)), "{error:?}");
    idle.close(&ctx()).await.unwrap();
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn refuses_a_second_admission_while_one_runs_in_the_same_commit() {
    let storage = Arc::new(ControlledStorage::default());
    let setup = setup();
    let (first, _) = open_chat(storage.clone(), &setup).await;
    first.close(&ctx()).await.unwrap();
    storage.reopen();
    // A cold inbox: the first admission waits on its document read, before any table write.
    let (harness, root) = open_chat(storage.clone(), &setup).await;
    let (commits, gate) = (storage.commit_count(), storage.hold_find_document());
    let target = root.clone();
    let joined = move |tx: Tx| async move {
        let one = SubmissionDraft::write(data_entry("app.one", json!({})));
        let two = SubmissionDraft::write(data_entry("app.two", json!({})));
        let release = async {
            gate.entered().await;
            gate.release();
        };
        let (one, two, ()) = tokio::join!(target.submit_in(&tx, one), target.submit_in(&tx, two), release);
        Ok((one?, two?))
    };
    let error = harness.commit(joined, &ctx()).await.unwrap_err();
    assert!(matches!(error, DurableError::ReadAfterWrite(_)), "{error:?}");
    assert_eq!(error.to_string(), "submit(tx, draft) cannot read tables after the first table write");
    assert_eq!(storage.commit_count(), commits);
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn a_dropped_admission_never_stores_a_placed_input_without_its_run() {
    let storage = Arc::new(ControlledStorage::default());
    let (harness, root) = open_chat(storage.clone(), &setup()).await;
    let (reached, release, mints) = (Deferred::default(), Deferred::default(), Arc::new(AtomicUsize::new(0)));
    let (entered, held) = (reached.clone(), release.clone());
    *storage.call_hook.lock().unwrap() = Some(Arc::new(move |call: support::StorageCall| {
        // Hold the admission's second id, between placing its entry and starting its run.
        let hold = call.method == "mint_id" && mints.fetch_add(1, Ordering::SeqCst) == 1;
        let (entered, held) = (entered.clone(), held.clone());
        Box::pin(async move {
            if hold {
                entered.resolve();
                held.wait().await;
            }
            Ok(())
        })
    }));
    let target = root.clone();
    let dropping = move |tx: Tx| async move {
        tokio::select! {
            biased;
            _ = reached.wait() => {}
            admitted = target.submit_in(&tx, SubmissionDraft::input("hi").with_request_id("r1")) => {
                panic!("the admission passed the held id: {admitted:?}");
            }
        }
        release.resolve();
        tokio::task::yield_now().await;
        tokio::task::yield_now().await;
        Ok(())
    };
    let committed = harness.commit(dropping, &ctx()).await;
    *storage.call_hook.lock().unwrap() = None;
    let id = root.id;
    let found = harness.commit(move |tx: Tx| async move { tx.submission_by_request(id, "r1").await }, &ctx());
    match (committed, found.await.unwrap()) {
        (Err(error), found) => {
            assert_eq!(error.to_string(), "Session commit callback settled before its pending Tx operations");
            assert_eq!(found, None);
        }
        (Ok(()), Some(record)) => assert!(
            record.status != SubmissionStatus::Placed || run_of(&harness, root.id).await.is_some(),
            "placed input without a run: {record:?}"
        ),
        (Ok(()), None) => panic!("the commit stored no admission"),
    }
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn an_admission_that_fails_after_its_first_write_fails_the_commit_also_when_the_callback_goes_on() {
    let storage = Arc::new(ControlledStorage::default());
    let (harness, root) = open_chat(storage.clone(), &setup()).await;
    let commits = storage.commit_count();
    let caller = AbortController::new();
    let context = with_abort_signal(&caller.signal(), &ctx());
    let (reached, release, failed) = (Deferred::default(), Deferred::default(), Deferred::default());
    let (entered, held, reported, mints) = (reached.clone(), release.clone(), failed.clone(), AtomicUsize::new(0));
    *storage.call_hook.lock().unwrap() = Some(Arc::new(move |call: support::StorageCall| {
        // Hold the admission's second id, then fail its next conversation read, as a caller that gave up would.
        let hold = call.method == "mint_id" && mints.fetch_add(1, Ordering::SeqCst) == 1;
        let fail = call.method == "conversation" && mints.load(Ordering::SeqCst) == 2;
        let (entered, held, reported, caller) = (entered.clone(), held.clone(), reported.clone(), caller.clone());
        Box::pin(async move {
            if hold {
                entered.resolve();
                held.wait().await;
            }
            if !fail {
                return Ok(());
            }
            caller.abort(Some(ChordError::error("caller gave up")));
            reported.resolve();
            Err(DurableError::error("caller gave up"))
        })
    }));
    let target = root.clone();
    let dropping = move |tx: Tx| async move {
        tokio::select! {
            biased;
            _ = reached.wait() => {}
            admitted = target.submit_in(&tx, SubmissionDraft::input("hi").with_request_id("r1")) => {
                panic!("the admission passed the held id: {admitted:?}");
            }
        }
        release.resolve();
        failed.wait().await;
        tokio::task::yield_now().await;
        tokio::task::yield_now().await;
        Ok(())
    };
    let committed = harness.commit(dropping, &context).await;
    *storage.call_hook.lock().unwrap() = None;
    assert!(committed.is_err(), "{committed:?}");
    assert_eq!(storage.commit_count(), commits);
    let id = root.id;
    let found = harness.commit(move |tx: Tx| async move { tx.submission_by_request(id, "r1").await }, &ctx());
    assert_eq!(found.await.unwrap(), None);
    assert_eq!(run_of(&harness, root.id).await, None);
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn a_rejection_stays_catchable_when_the_callback_writes_while_the_admission_runs() {
    let storage = Arc::new(ControlledStorage::default());
    let setup = setup();
    let (first, _) = open_chat(storage.clone(), &setup).await;
    first.close(&ctx()).await.unwrap();
    storage.reopen();
    // A cold live document: the admission waits on its read while the callback appends an entry of its own.
    let (harness, root) = open_chat(storage.clone(), &setup).await;
    let gate = storage.hold_find_document();
    let target = root.clone();
    let change = move |tx: Tx| async move {
        let append = async {
            gate.entered().await;
            let note = tx.append_entry(target.id, EntryDraft::new("app.note")).await;
            gate.release();
            note
        };
        let (admission, note) = tokio::join!(target.submit_in(&tx, steer_unless_idle("hi")), append);
        assert!(matches!(admission, Err(DurableError::ConversationIdle(_))), "{admission:?}");
        Ok(note?.id)
    };
    let note = harness.commit(change, &ctx()).await.unwrap();
    assert_eq!(all_entries(&root).await.iter().map(|entry| entry.id).collect::<Vec<_>>(), [note]);
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn continues_a_failed_run_and_must_precede_the_commit_s_table_writes() {
    let setup = setup();
    setup.faux.set_responses([failure(), answer("recovered")]);
    let (harness, root) = open_chat(Arc::new(ControlledStorage::default()), &setup).await;
    let first = root.submit(SubmissionDraft::input("Analyze this"), &ctx()).await.unwrap();
    let settled = first.wait(&ctx()).await.unwrap();
    assert_eq!((settled.status, settled.reason.as_deref()), (SubmissionStatus::Unanswered, Some("model_error")));

    let error = admit_after_append(&harness, &root, SubmissionDraft::continue_run()).await;
    assert!(matches!(error, DurableError::ReadAfterWrite(_)), "{error:?}");

    let (target, id) = (root.clone(), root.id);
    let change = move |tx: Tx| async move {
        let continued = target.submit_in(&tx, SubmissionDraft::continue_run()).await?;
        tx.append_entry(id, EntryDraft::new("app.note")).await?;
        Ok(continued)
    };
    let id = harness.commit(change, &ctx()).await.unwrap();
    let record = settled_status(&harness, id).await;
    assert_eq!((record.kind, record.status), (SubmissionType::Continue, SubmissionStatus::Done));
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn rejects_a_busy_continue_and_steers_with_when_idle_inside_the_commit() {
    let (harness, root, _) = open_busy(Arc::new(ControlledStorage::default())).await;
    let error = commit_submit(&harness, &root, SubmissionDraft::continue_run(), &ctx()).await.unwrap_err();
    assert!(matches!(error, DurableError::ConversationBusy(_)), "{error:?}");
    let steered = commit_submit(&harness, &root, steer_unless_idle("steer"), &ctx()).await.unwrap();
    assert_eq!(inbox_ids(&harness, root.id).await, json!([steered]));
    harness.close(&ctx()).await.unwrap();
}

// Upstream also refuses a proxy of a transaction and an object that only looks like one. A Rust `Tx` can be neither.
#[tokio::test]
async fn fails_for_a_transaction_of_another_session() {
    let (a, a_root) = open_chat(Arc::new(ControlledStorage::default()), &setup()).await;
    let (b, _) = open_chat(Arc::new(ControlledStorage::default()), &setup()).await;
    let error = commit_submit(&b, &a_root, SubmissionDraft::input("hi"), &ctx()).await.unwrap_err();
    assert_eq!(error.to_string(), "The transaction belongs to another Session");
    assert_eq!(run_of(&a, a_root.id).await, None);
    a.close(&ctx()).await.unwrap();
    b.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn records_the_trace_carrier_and_links_a_steer_to_its_caller_and_the_running_trace() {
    let setup = setup();
    let telemetry = InMemoryTelemetryContext::new();
    let (step, reached) = unanswered();
    setup.faux.set_responses([step]);
    let (harness, root) = open_traced(&setup, &telemetry).await;
    root.submit(SubmissionDraft::input("work"), &ctx()).await.unwrap();
    reached.notified().await;
    let run = generation(&harness).await;
    let caller = telemetry.open_span(SpanOptions::new("caller"));
    let id = commit_submit(&harness, &root, steer("steer"), &with_telemetry(caller.clone(), &ctx())).await.unwrap();
    caller.end(SpanOutcome::Ok);
    let spans = telemetry.get_spans();
    let submit = submit_span(&spans, id);
    assert_eq!(submit.parent_id, None);
    assert_eq!(submit.attributes.get("result"), Some(&AttributeValue::from("queued")));
    let links: Vec<_> = submit.links.iter().map(|link| &link.context).collect();
    assert_eq!(links, [&named(&spans, "caller").context, run.trace.as_ref().unwrap()]);
    let record = harness.submission(id, &ctx()).await.unwrap().unwrap().status(&ctx()).await.unwrap();
    assert_eq!(record.trace.as_ref(), Some(&submit.context));
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn starts_an_idle_input_s_run_in_the_admission_s_trace() {
    let setup = setup();
    let telemetry = InMemoryTelemetryContext::new();
    let (step, reached) = unanswered();
    setup.faux.set_responses([step]);
    let (harness, root) = open_traced(&setup, &telemetry).await;
    let caller = telemetry.open_span(SpanOptions::new("caller"));
    let input = SubmissionDraft::input("hi");
    let id = commit_submit(&harness, &root, input, &with_telemetry(caller.clone(), &ctx())).await.unwrap();
    caller.end(SpanOutcome::Ok);
    reached.notified().await;
    let spans = telemetry.get_spans();
    let submit = submit_span(&spans, id);
    let record = harness.submission(id, &ctx()).await.unwrap().unwrap().status(&ctx()).await.unwrap();
    assert_eq!(record.trace.as_ref(), Some(&submit.context));
    assert_eq!(generation(&harness).await.trace, record.trace);
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn makes_a_write_a_child_of_its_caller_and_leaves_the_commit_s_events_to_the_caller_s_commit() {
    let setup = setup();
    let telemetry = InMemoryTelemetryContext::new();
    let (harness, root) = open_traced(&setup, &telemetry).await;
    let caller = telemetry.open_span(SpanOptions::new("caller"));
    let write = SubmissionDraft::write(EntryDraft::new("app.note"));
    let id = commit_submit(&harness, &root, write, &with_telemetry(caller.clone(), &ctx())).await.unwrap();
    caller.end(SpanOutcome::Ok);
    let spans = telemetry.get_spans();
    let (caller, submit) = (named(&spans, "caller"), named(&spans, "pi.durable.submit"));
    assert_eq!(submit.parent_context.as_ref(), Some(&caller.context));
    assert!(submit.settled);
    assert_eq!(submit.attributes.get("submission.id"), Some(&AttributeValue::from(id.get())));
    assert_eq!(submit.attributes.get("result"), Some(&AttributeValue::from("done")));
    assert_eq!(submit.events, []);
    let events: Vec<_> = caller.events.iter().map(|event| event.name.as_str()).collect();
    assert_eq!(events, ["pi.durable.entry", "pi.durable.submission"]);
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn ends_its_span_before_the_commit_and_a_later_failure_leaves_no_submission() {
    let setup = setup();
    let telemetry = InMemoryTelemetryContext::new();
    let (harness, root) = open_traced(&setup, &telemetry).await;
    let caller = telemetry.open_span(SpanOptions::new("caller"));
    let target = root.clone();
    let change = move |tx: Tx| async move {
        target.submit_in(&tx, SubmissionDraft::write(EntryDraft::new("app.note"))).await?;
        Err::<(), _>(DurableError::error("later"))
    };
    let error = harness.commit(change, &with_telemetry(caller.clone(), &ctx())).await.unwrap_err();
    assert_eq!(error.to_string(), "later");
    caller.end(SpanOutcome::Ok);
    let spans = telemetry.get_spans();
    let submit = named(&spans, "pi.durable.submit");
    // The span reported an admission the commit then discarded.
    assert!(submit.settled);
    assert_eq!(submit.attributes.get("result"), Some(&AttributeValue::from("done")));
    let Some(AttributeValue::Number(id)) = submit.attributes.get("submission.id") else { panic!("no submission.id") };
    assert!(harness.submission(SubmissionId::new(*id as u64), &ctx()).await.unwrap().is_none());
    assert_eq!(named(&spans, "caller").events, []);
    harness.close(&ctx()).await.unwrap();
}

/// A conversation of its own, with the faux model.
async fn other_conversation(harness: &Harness) -> Conversation {
    let options = CreateOptions::owned(ConversationOwnership::Ownerless).with_agent(AgentChange::model(faux_model()));
    harness.create_conversation(options, &ctx()).await.unwrap()
}

fn delegate_reply() -> FauxResponseStep {
    FauxResponseStep::factory(|context, _, _, _| {
        let delegate = matches!(
            context.messages.last(),
            Some(pi_ai::Message::User(user)) if matches!(&user.content, pi_ai::UserContent::Text(text) if text == "delegate")
        );
        let message: AssistantMessage = if delegate {
            let call = faux_tool_call_with_id("delegate", json!({}), "c1");
            faux_assistant_message(vec![call], FauxMessageOptions::stop_reason(StopReason::ToolUse))
        } else {
            faux_assistant_message(vec![faux_text("ok")], FauxMessageOptions::default())
        };
        message
    })
}

#[tokio::test]
async fn admits_atomically_from_a_tool_s_commit_through_its_conversation_handle() {
    let setup = setup();
    let other = Arc::new(Mutex::new(None::<ConversationId>));
    let tool_task = Arc::new(Mutex::new(None));
    let (target, task_sink) = (other.clone(), tool_task.clone());
    let delegate =
        define_tool("delegate", "Delegates to another conversation", no_parameters(), move |_, api, context| {
            let (target, task_sink) = (target.clone(), task_sink.clone());
            async move {
                *task_sink.lock().unwrap() = Some(api.task_id);
                let other = target.lock().unwrap().unwrap();
                let handle = api.conversation(other, &context).await?.unwrap();
                let change = move |tx: Tx| async move {
                    let admitted = handle.submit_in(&tx, SubmissionDraft::input("from the tool")).await?;
                    tx.append_entry(other, data_entry("app.delegated", json!({ "submission": admitted }))).await?;
                    Ok(admitted)
                };
                let id = api.commit(change, &context).await?;
                Ok(ToolExecutionResult::text(format!("submitted {id}")))
            }
        });
    add_tool(&setup, delegate);
    setup.faux.set_responses([delegate_reply(), delegate_reply(), delegate_reply()]);
    let (harness, root) = open_chat(Arc::new(ControlledStorage::default()), &setup).await;
    let created = other_conversation(&harness).await;
    *other.lock().unwrap() = Some(created.id);
    let run = root.submit(SubmissionDraft::input("delegate"), &ctx()).await.unwrap();
    assert_eq!(run.wait(&ctx()).await.unwrap().status, SubmissionStatus::Done);
    harness.wait_for_idle(&ctx()).await.unwrap();
    let entries = all_entries(&created).await;
    let delegated = entries.iter().find(|entry| entry.kind == "app.delegated").unwrap();
    let submission: SubmissionId =
        serde_json::from_value(delegated.data.as_ref().unwrap().to_serde()["submission"].clone()).unwrap();
    let record = settled_status(&harness, submission).await;
    assert_eq!((record.kind, record.status), (SubmissionType::Input, SubmissionStatus::Done));
    // The placed input carries the tool task's `by_task_id`, as the commit's own appends do.
    let entry = record.entry.unwrap();
    let user = created.commit(move |tx: Tx| async move { tx.entry(entry).await }, &ctx()).await.unwrap().unwrap();
    assert_eq!(user.kind, "pi.user");
    assert_eq!(user.by_task_id, *tool_task.lock().unwrap());
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn admits_inside_a_task_s_terminal_commit() {
    let setup = setup();
    setup.faux.set_responses([answer("answer")]);
    let admitting = define_task(
        TaskDefinition::new("test.admitting", 1, |_| Ok(Json::from(json!({ "phase": "run" }))))
            .phase("run", |_, runtime, context| async move {
                let handle = runtime.conversation(runtime.conversation_id(), &context).await?.unwrap();
                let change = move |tx: Tx, _| async move {
                    let id = handle.submit_in(&tx, SubmissionDraft::input("from the task")).await?;
                    Ok(completed(json!(id)))
                };
                runtime.commit(change, &context).await
            })
            .abort(|_, _, _| async { Ok(()) }),
    );
    setup.registry.install(Extension::new("tasks").task(admitting.clone())).unwrap();
    let (harness, root) = open_chat(Arc::new(ControlledStorage::default()), &setup).await;
    let id = root.id;
    let create =
        move |tx: Tx| async move { tx.create_task(admitting, Json::Null, TaskOptions::conversation(id)).await };
    let task = root.commit(create, &ctx()).await.unwrap();
    harness.resume().unwrap();
    let settled = harness.wait_for_task(task, &ctx()).await.unwrap();
    let TaskState::Terminal { outcome: TaskOutcome::Completed { result: Some(result) } } = settled.state else {
        panic!("{:?}", settled.state)
    };
    let submission: SubmissionId = serde_json::from_value(result.to_serde()).unwrap();
    let record = settled_status(&harness, submission).await;
    assert_eq!((record.kind, record.status), (SubmissionType::Input, SubmissionStatus::Done));
    let entry = record.entry.unwrap();
    let user = root.commit(move |tx: Tx| async move { tx.entry(entry).await }, &ctx()).await.unwrap().unwrap();
    assert_eq!(user.by_task_id, Some(task));
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn rejects_through_a_handle_once_its_invocation_is_aborted_and_once_it_ended() {
    let setup = setup();
    let other = Arc::new(Mutex::new(None::<ConversationId>));
    let handle = Arc::new(Mutex::new(None::<ConversationHandle>));
    let (started, abort_seen, release) = (Deferred::default(), Deferred::default(), Deferred::default());
    let (target, sink) = (other.clone(), handle.clone());
    let (entered, aborted, held) = (started.clone(), abort_seen.clone(), release.clone());
    let hold =
        define_tool("hold", "Holds until released, also when aborted", no_parameters(), move |_, api, context| {
            let (target, sink) = (target.clone(), sink.clone());
            let (entered, aborted, held) = (entered.clone(), aborted.clone(), held.clone());
            async move {
                let id = target.lock().unwrap().unwrap();
                *sink.lock().unwrap() = api.conversation(id, &context).await?;
                let signal = context.abort_signal().unwrap();
                tokio::spawn(async move {
                    signal.cancelled().await;
                    aborted.resolve();
                });
                entered.resolve();
                held.wait().await;
                Ok(ToolExecutionResult::text("held"))
            }
        });
    add_tool(&setup, hold);
    setup.faux.set_responses([call("hold", "c1"), answer("ok")]);
    let (harness, root) = open_chat(Arc::new(ControlledStorage::default()), &setup).await;
    let created = other_conversation(&harness).await;
    *other.lock().unwrap() = Some(created.id);
    let run = root.submit(SubmissionDraft::input("go"), &ctx()).await.unwrap();
    started.wait().await;
    let tasks = harness.inspect(&ctx()).await.unwrap().tasks;
    let tool = tasks.into_iter().find(|task| task.record.kind == "pi.tool").unwrap().record;
    let aborter = harness.clone();
    let aborting = tokio::spawn(async move { aborter.abort_task(tool.id, &ctx()).await });
    abort_seen.wait().await;
    let handle = handle.lock().unwrap().clone().unwrap();
    assert!(handle.submit(SubmissionDraft::input("late"), &ctx()).await.is_err());
    let late = |handle: ConversationHandle| {
        let harness = harness.clone();
        async move {
            let change = move |tx: Tx| async move { handle.submit_in(&tx, SubmissionDraft::input("late")).await };
            harness.commit(change, &ctx()).await
        }
    };
    assert!(late(handle.clone()).await.is_err());
    assert_eq!(run_of(&harness, created.id).await, None);
    release.resolve();
    aborting.await.unwrap().unwrap();
    run.wait(&ctx()).await.unwrap();
    assert!(late(handle).await.is_err());
    assert_eq!(run_of(&harness, created.id).await, None);
    harness.close(&ctx()).await.unwrap();
}
