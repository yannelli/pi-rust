//! Port of upstream `test/harness-turn-limit.test.ts`: per-conversation turn limits (`AgentState::max_turns`) and
//! continuing a run that reached one (upstream issue 11043).

use crate::support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use pi_ai::UserContent;
use pi_durable::entries::RESET_ENTRY;
use pi_durable::harness::generation::{GenerationHooks, generation_task};
use pi_durable::harness::live::LIVE_DOC;
use pi_durable::harness::tool::{ToolHookCall, ToolHooks, tool_task};
use pi_durable::harness::*;
use pi_durable::session::Tx;
use pi_durable::storage::MemoryStorage;
use pi_durable::storage::sqlite::open_sqlite_storage;
use pi_durable::testing::faux::{FauxMessageOptions, FauxResponseStep, faux_assistant_message};
use pi_durable::{ConversationId, ConversationOwnership, DurableError, SubmissionRecord, SubmissionStatus, TaskState};
use serde_json::{Value, json};
use support::Deferred;
use support::chat::{add_tool, answer, call, no_parameters};
use support::harness_support::*;
use support::task_support::aborted;

fn noop() -> ToolRegistration {
    define_tool("noop", "noop", no_parameters(), |_, _, _| async { Ok(empty()) })
}

fn empty() -> ToolExecutionResult {
    ToolExecutionResult { output: Some(Vec::new()), ..ToolExecutionResult::default() }
}

/// A tool-calling answer with one `noop` call.
fn round(id: &str) -> FauxResponseStep {
    call("noop", id)
}

fn done() -> FauxResponseStep {
    answer("done")
}

fn max_turns(value: Option<u64>) -> AgentChange {
    AgentChange { max_turns: value.map_or(Change::Clear, Change::Set), ..AgentChange::default() }
}

/// A chat with a `noop` tool and the given turn limit.
async fn limited(limit: Option<u64>, configure: impl FnOnce(&ChatSetup)) -> (ChatSetup, Harness, Conversation) {
    let setup = chat_setup(Default::default());
    add_tool(&setup, noop());
    configure(&setup);
    let (harness, root) = open_chat(Arc::new(MemoryStorage::new()), &setup).await;
    if limit.is_some() {
        root.configure(max_turns(limit), &ctx()).await.unwrap();
    }
    (setup, harness, root)
}

async fn live(harness: &Harness, root: &Conversation) -> Value {
    let value = harness.snapshot(&LIVE_DOC, root.id, &ctx()).await.unwrap();
    value.map(|value| value.to_serde()).unwrap_or_else(|| json!({}))
}

async fn submit(root: &Conversation, draft: SubmissionDraft) -> Submission {
    root.submit(draft, &ctx()).await.unwrap()
}

async fn settle(root: &Conversation, text: &str) -> SubmissionRecord {
    submit(root, SubmissionDraft::input(text)).await.wait(&ctx()).await.unwrap()
}

fn assert_turn_limit(record: &SubmissionRecord, detail: Option<&str>) {
    assert_eq!((record.status, record.reason.as_deref()), (SubmissionStatus::Unanswered, Some("turn_limit")));
    if let Some(detail) = detail {
        assert_eq!(record.detail.as_ref().map(|detail| detail.to_serde()), Some(json!(detail)));
    }
}

fn add_generation_hooks(setup: &ChatSetup, hooks: GenerationHooks) {
    setup.registry.install(Extension::new("hooks").hook(hook(&generation_task(), hooks))).unwrap();
}

#[tokio::test]
async fn ends_a_run_after_the_tool_round_that_reaches_the_limit_like_a_failure() {
    let (setup, harness, root) = limited(Some(1), |_| {}).await;
    setup.faux.set_responses([round("c1"), done()]);
    let submission = submit(&root, SubmissionDraft::input("go")).await;
    assert_turn_limit(&submission.wait(&ctx()).await.unwrap(), Some("1 turn"));
    assert_eq!(setup.faux.state().call_count, 1);
    // The transcript ends with the round's results; the generation completed, so nothing is reported.
    assert_eq!(all_entries(&root).await.last().map(|entry| entry.kind.as_str()), Some("pi.tool-result"));
    let failure = live(&harness, &root).await["runFailure"].clone();
    assert_eq!((&failure["reason"], &failure["inputs"]), (&json!("turn_limit"), &json!([submission.id])));
    let tasks = conversation_tasks(&harness, &root).await;
    let generation = tasks.iter().find(|task| task.kind == "pi.generation").unwrap();
    assert!(
        matches!(&generation.state, TaskState::Terminal { outcome } if outcome.status() == "completed"),
        "{:?}",
        generation.state
    );
    assert!(setup.reports.lock().unwrap().is_empty());
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn counts_tool_rounds_only_and_an_answer_at_the_limit_settles_done() {
    let (setup, harness, root) = limited(Some(2), |_| {}).await;
    setup.faux.set_responses([round("c1"), done(), round("c2"), round("c3"), done()]);
    assert_eq!(settle(&root, "one").await.status, SubmissionStatus::Done);
    // A new run starts with a fresh budget.
    assert_turn_limit(&settle(&root, "two").await, Some("2 turns"));
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn runs_on_yield_at_the_limit_and_a_continuation_starts_the_count_over() {
    let yields = Arc::new(AtomicUsize::new(0));
    let counter = yields.clone();
    let (setup, harness, root) = limited(Some(2), move |setup| {
        let hooks = GenerationHooks {
            on_yield: Some(Arc::new(move |_, _, _| {
                let first = counter.fetch_add(1, Ordering::SeqCst) == 0;
                Box::pin(async move { Ok(first.then(|| UserContent::Text("keep going".into()))) })
            })),
            ..GenerationHooks::default()
        };
        add_generation_hooks(setup, hooks);
    })
    .await;
    // Round (1 turn), answer: the continuation resets the count; then two rounds reach the limit.
    setup.faux.set_responses([round("c1"), done(), round("c2"), round("c3"), done()]);
    assert_turn_limit(&settle(&root, "go").await, None);
    assert_eq!(yields.load(Ordering::SeqCst), 1);
    assert_eq!(setup.faux.state().call_count, 4);
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn settles_a_steer_that_joined_the_run_at_an_earlier_round_with_turn_limit_too() {
    let (gate, started) = (Deferred::default(), Deferred::default());
    let setup = chat_setup(Default::default());
    let calls = Arc::new(AtomicUsize::new(0));
    let (held, entered) = (gate.clone(), started.clone());
    add_tool(
        &setup,
        define_tool("noop", "noop", no_parameters(), move |_, _, _| {
            let (held, entered, first) = (held.clone(), entered.clone(), calls.fetch_add(1, Ordering::SeqCst) == 0);
            async move {
                if first {
                    entered.resolve();
                    held.wait().await;
                }
                Ok(empty())
            }
        }),
    );
    let (harness, root) = open_chat(Arc::new(MemoryStorage::new()), &setup).await;
    root.configure(max_turns(Some(2)), &ctx()).await.unwrap();
    setup.faux.set_responses([round("c1"), round("c2"), done()]);
    let first = submit(&root, SubmissionDraft::input("go")).await;
    started.wait().await;
    let steer = submit(&root, SubmissionDraft::input("also this").with_when_busy(WhenBusy::Steer)).await;
    gate.resolve();
    for submission in [&first, &steer] {
        assert_turn_limit(&submission.wait(&ctx()).await.unwrap(), Some("2 turns"));
    }
    assert_eq!(live(&harness, &root).await["runFailure"]["inputs"], json!([first.id, steer.id]));
    assert_eq!(setup.faux.state().call_count, 2);
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn leaves_items_queued_during_the_last_round_to_after_failed_run() {
    for policy in [AfterFailedRun::Keep, AfterFailedRun::Continue, AfterFailedRun::Withdraw] {
        let (gate, started) = (Deferred::default(), Deferred::default());
        let setup = chat_setup(Default::default());
        setup.settings.lock().unwrap().after_failed_run = Some(policy);
        let (held, entered) = (gate.clone(), started.clone());
        add_tool(
            &setup,
            define_tool("noop", "noop", no_parameters(), move |_, _, _| {
                let (held, entered) = (held.clone(), entered.clone());
                async move {
                    entered.resolve();
                    held.wait().await;
                    Ok(empty())
                }
            }),
        );
        setup.faux.set_responses([round("c1"), done()]);
        let (harness, root) = open_chat(Arc::new(MemoryStorage::new()), &setup).await;
        root.configure(max_turns(Some(1)), &ctx()).await.unwrap();
        let first = submit(&root, SubmissionDraft::input("go")).await;
        started.wait().await;
        let queued = submit(&root, SubmissionDraft::input("also").with_when_busy(WhenBusy::FollowUp)).await;
        gate.resolve();
        assert_eq!(first.wait(&ctx()).await.unwrap().status, SubmissionStatus::Unanswered);
        harness.wait_for_idle(&ctx()).await.unwrap();
        let status = queued.status(&ctx()).await.unwrap();
        match policy {
            AfterFailedRun::Keep => assert_eq!(status.status, SubmissionStatus::Queued),
            AfterFailedRun::Continue => assert_eq!(status.status, SubmissionStatus::Done),
            AfterFailedRun::Withdraw => assert_eq!(
                (status.status, status.reason.as_deref()),
                (SubmissionStatus::Unanswered, Some("run_failed"))
            ),
        }
        harness.close(&ctx()).await.unwrap();
    }
}

#[tokio::test]
async fn applies_a_changed_limit_at_the_end_of_the_round_and_clear_removes_it() {
    let setup = chat_setup(Default::default());
    let root_id: Arc<Mutex<Option<ConversationId>>> = Arc::default();
    let rounds = Arc::new(AtomicUsize::new(0));
    let target = root_id.clone();
    add_tool(
        &setup,
        define_tool("noop", "noop", no_parameters(), move |_, api, context| {
            let (target, second) = (target.clone(), rounds.fetch_add(1, Ordering::SeqCst) == 1);
            async move {
                // Lowered during the second round: that round ends the run.
                if second {
                    let id = target.lock().unwrap().expect("the root");
                    let change = move |tx: Tx| async move { configure(&tx, id, &max_turns(Some(1))).await };
                    api.commit(change, &context).await?;
                }
                Ok(empty())
            }
        }),
    );
    setup.faux.set_responses([round("c1"), round("c2"), round("c3"), done()]);
    let (harness, root) = open_chat(Arc::new(MemoryStorage::new()), &setup).await;
    *root_id.lock().unwrap() = Some(root.id);
    root.configure(max_turns(Some(5)), &ctx()).await.unwrap();
    assert_turn_limit(&settle(&root, "go").await, Some("2 turns"));
    root.configure(max_turns(None), &ctx()).await.unwrap();
    assert_eq!(root.agent(&ctx()).await.unwrap().max_turns, None);
    setup.faux.set_responses([round("c4"), round("c5"), done()]);
    assert_eq!(settle(&root, "again").await.status, SubmissionStatus::Done);
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn rejects_a_limit_below_1() {
    let (_setup, harness, root) = limited(None, |_| {}).await;
    let error = root.configure(max_turns(Some(0)), &ctx()).await.unwrap_err();
    assert!(
        matches!(&error, DurableError::Error(message) if message == "maxTurns must be an integer 1 or more, got 0")
    );
    root.configure(max_turns(Some(3)), &ctx()).await.unwrap();
    assert_eq!(root.agent(&ctx()).await.unwrap().max_turns, Some(3));
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn rejects_a_limit_above_the_largest_safe_integer_and_keeps_the_previous_one() {
    const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;
    let (_setup, harness, root) = limited(Some(3), |_| {}).await;
    for limit in [MAX_SAFE_INTEGER + 1, u64::MAX] {
        let error = root.configure(max_turns(Some(limit)), &ctx()).await.unwrap_err();
        let expected = format!("maxTurns must be an integer 1 or more, got {limit}");
        assert!(matches!(&error, DurableError::Error(message) if *message == expected));
        assert_eq!(root.agent(&ctx()).await.unwrap().max_turns, Some(3));
    }
    root.configure(max_turns(Some(MAX_SAFE_INTEGER)), &ctx()).await.unwrap();
    assert_eq!(root.agent(&ctx()).await.unwrap().max_turns, Some(MAX_SAFE_INTEGER));
    root.configure(max_turns(None), &ctx()).await.unwrap();
    assert_eq!(root.agent(&ctx()).await.unwrap().max_turns, None);
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn lets_terminate_settle_done_at_the_limit_and_writes_a_handoffs_reset_before_ending() {
    let (setup, harness, root) = limited(Some(1), |setup| {
        let after_tool = Arc::new(|(call, result): (ToolHookCall, ToolExecutionResult), _, _| {
            let control = if call.call.id == "t" {
                ToolControl { terminate: Some(true), ..ToolControl::default() }
            } else {
                ToolControl { handoff: Some("fresh".into()), ..ToolControl::default() }
            };
            let replaced = ToolExecutionResult { control: Some(control), ..result };
            Box::pin(async move { Ok(Some(replaced)) }) as _
        });
        let hooks = ToolHooks { before_tool: None, after_tool: Some(after_tool) };
        setup.registry.install(Extension::new("hooks").hook(hook(&tool_task(), hooks))).unwrap();
    })
    .await;
    setup.faux.set_responses([round("t"), round("h"), done()]);
    assert_eq!(settle(&root, "one").await.status, SubmissionStatus::Done);
    assert_turn_limit(&settle(&root, "two").await, None);
    let resets: Vec<Option<String>> = all_entries(&root)
        .await
        .iter()
        .filter(|entry| entry.kind == RESET_ENTRY.kind())
        .map(|entry| text_of(entry.model.as_ref().and_then(|model| model.first())))
        .collect();
    assert_eq!(resets, [Some("fresh".to_owned())]);
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn is_resumed_by_a_continue_with_a_fresh_budget_on_the_rounds_results() {
    let (setup, harness, root) = limited(Some(1), |_| {}).await;
    let continued: Arc<Mutex<Option<String>>> = Arc::default();
    let seen = continued.clone();
    let finish = FauxResponseStep::factory(move |request, _, _, _| {
        *seen.lock().unwrap() = request.messages.last().map(|message| message.role().to_owned());
        faux_assistant_message("finished", FauxMessageOptions::default())
    });
    setup.faux.set_responses([round("c1"), finish]);
    settle(&root, "go").await;
    let resumed = submit(&root, SubmissionDraft::continue_run()).await;
    assert_eq!(live(&harness, &root).await["run"]["turns"], json!(0));
    let settled = resumed.wait(&ctx()).await.unwrap();
    assert_eq!(settled.status, SubmissionStatus::Done);
    let entries = all_entries(&root).await;
    let answer = entries.iter().find(|entry| Some(entry.id) == settled.answer).unwrap();
    assert_eq!(text_of(answer.model.as_ref().and_then(|model| model.first())).as_deref(), Some("finished"));
    assert_eq!(continued.lock().unwrap().as_deref(), Some("toolResult"));
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn is_inherited_by_forks_and_children_which_may_set_their_own() {
    let setup = chat_setup(Default::default());
    let child: Arc<Mutex<Option<ConversationId>>> = Arc::default();
    let sink = child.clone();
    add_tool(
        &setup,
        define_tool("spawn", "spawn", no_parameters(), move |_, api, context| {
            let sink = sink.clone();
            async move {
                let owner = api.task_id;
                let create = move |tx: Tx| async move {
                    Ok(tx.create_conversation(ConversationOwnership::Task { task_id: owner }).await?.id)
                };
                *sink.lock().unwrap() = Some(api.commit(create, &context).await?);
                Ok(empty())
            }
        }),
    );
    setup.faux.set_responses([call("spawn", "c1"), done()]);
    let (harness, root) = open_chat(Arc::new(MemoryStorage::new()), &setup).await;
    root.configure(max_turns(Some(4)), &ctx()).await.unwrap();
    settle(&root, "go").await;
    let child = child.lock().unwrap().expect("the spawned child");
    let spawned = harness.conversation(child, &ctx()).await.unwrap().unwrap();
    assert_eq!(spawned.agent(&ctx()).await.unwrap().max_turns, Some(4));
    let at = all_entries(&root).await.last().unwrap().id;
    let ownerless = || CreateOptions { ownership: ConversationOwnership::Ownerless, ..CreateOptions::default() };
    let fork = root.fork(at, ownerless(), &ctx()).await.unwrap();
    assert_eq!(fork.agent(&ctx()).await.unwrap().max_turns, Some(4));
    let own = CreateOptions { agent: Some(max_turns(Some(2))), ..ownerless() };
    let own = harness.create_conversation(own, &ctx()).await.unwrap();
    assert_eq!(own.agent(&ctx()).await.unwrap().max_turns, Some(2));
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn keeps_the_stored_count_across_a_restart() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("session.sqlite").to_string_lossy().into_owned();
    let setup = chat_setup(Default::default());
    let started = Deferred::default();
    let runs = Arc::new(AtomicUsize::new(0));
    let (entered, count) = (started.clone(), runs.clone());
    let tool = define_tool("noop", "noop", no_parameters(), move |_, _, context| {
        let (entered, second) = (entered.clone(), count.fetch_add(1, Ordering::SeqCst) == 1);
        async move {
            if second {
                entered.resolve();
                aborted(context.abort_signal().unwrap()).await;
            }
            Ok(empty())
        }
    })
    .with_replay(ToolReplay::Safe);
    add_tool(&setup, tool);
    setup.faux.set_responses([round("c1"), round("c2"), done()]);
    let (harness, root) = open_chat(Arc::new(open_sqlite_storage(&path).await.unwrap()), &setup).await;
    root.configure(max_turns(Some(2)), &ctx()).await.unwrap();
    let id = submit(&root, SubmissionDraft::input("go")).await.id;
    started.wait().await;
    assert_eq!(live(&harness, &root).await["run"]["turns"], json!(2));
    harness.close(&ctx()).await.unwrap();

    // The replay-safe call runs again after reopen; the stored count still ends the run at this round.
    runs.store(0, Ordering::SeqCst);
    let (harness, root) = open_chat(Arc::new(open_sqlite_storage(&path).await.unwrap()), &setup).await;
    assert_eq!(live(&harness, &root).await["run"]["turns"], json!(2));
    harness.resume().unwrap();
    let settled = harness.submission(id, &ctx()).await.unwrap().unwrap().wait(&ctx()).await.unwrap();
    assert_turn_limit(&settled, Some("2 turns"));
    harness.close(&ctx()).await.unwrap();
}
