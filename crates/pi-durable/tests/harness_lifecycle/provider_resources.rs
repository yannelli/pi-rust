//! Close frees what pi-ai keeps per provider session. The tests use the record of rejected strict tools, which any
//! provider session can have.

use std::sync::Arc;

use pi_ai::providers::strict_tool_rejections::{have_strict_tools_been_rejected, mark_strict_tools_rejected};
use pi_durable::ConversationOwnership;
use pi_durable::harness::usage::PROVIDER_DOC;
use pi_durable::harness::*;
use pi_durable::session::SessionEnd;
use pi_durable::storage::MemoryStorage;
use pi_durable::testing::faux::{FauxMessageOptions, FauxResponseStep, faux_assistant_message, faux_text};
use pi_durable::{DurableError, EntryDraft, Storage};

use super::support::harness_support::{chat_setup, faux_model, open_chat};
use super::support::{ControlledStorage, Deferred, context};
use super::{closing, one_step, settled, start, storage_open, stubborn};

/// An answer whose request leaves a resource behind for its provider session.
fn allocating(text: &'static str) -> FauxResponseStep {
    FauxResponseStep::factory(move |_, options, _, _| {
        assert!(options.session_id.is_some(), "the request has no session ID");
        mark_strict_tools_rejected(options.session_id.as_deref());
        faux_assistant_message(vec![faux_text(text)], FauxMessageOptions::default())
    })
}

fn live(session_id: &str) -> bool {
    have_strict_tools_been_rejected(Some(session_id))
}

async fn session_id(conversation: &Conversation, harness: &Harness) -> String {
    let state = harness.snapshot(&PROVIDER_DOC, conversation.id, &context()).await.unwrap().unwrap();
    PROVIDER_DOC.decode(&state).unwrap().session_id
}

/// Run one request in `conversation` and return its provider session, which now has a resource.
async fn allocate(conversation: &Conversation, harness: &Harness) -> String {
    let submission = conversation.submit(SubmissionDraft::input("allocate"), &context()).await.unwrap();
    submission.wait(&context()).await.unwrap();
    let id = session_id(conversation, harness).await;
    assert!(live(&id));
    id
}

#[tokio::test]
async fn cleans_up_provider_session_resources_after_running_tasks_join() {
    let setup = chat_setup(Default::default());
    setup.faux.set_responses([allocating("ok")]);
    let storage = Arc::new(MemoryStorage::new());
    let (reached, gate, read) = (Deferred::default(), Deferred::default(), Arc::default());
    let task = one_step("test.provider-cleanup-order", stubborn(storage.clone(), &reached, &gate, &read));
    setup.registry.install(Extension::new("stubborn").task(task.clone())).unwrap();
    let (harness, root) = open_chat(storage.clone(), &setup).await;
    let id = allocate(&root, &harness).await;
    start(&root, &task, false).await;
    harness.resume().unwrap();
    reached.wait().await;
    let mut close = closing(&harness);
    assert!(!settled(&mut close).await);
    assert!(live(&id));
    gate.resolve();
    close.await.unwrap().unwrap();
    assert!(!live(&id));
    assert!(!storage_open(storage.as_ref()).await);
}

#[tokio::test]
async fn cleans_up_provider_session_resources_when_the_harness_fails() {
    let setup = chat_setup(Default::default());
    setup.faux.set_responses([allocating("ok")]);
    let storage = Arc::new(ControlledStorage::default());
    let (harness, root) = open_chat(storage.clone(), &setup).await;
    let id = allocate(&root, &harness).await;
    storage.fail_next_commit(DurableError::storage("disk gone"));
    let closed = harness.closed();
    let root_id = root.id;
    let note =
        move |tx: pi_durable::session::Tx| async move { tx.append_entry(root_id, EntryDraft::new("note")).await };
    assert_eq!(root.commit(note, &context()).await.unwrap_err().to_string(), "disk gone");
    // The cleanup does not depend on a Harness handle that outlives the failure.
    drop((root, harness));
    assert!(matches!(closed.await, SessionEnd::Failed(error) if error.to_string() == "disk gone"));
    assert!(!live(&id));
}

#[tokio::test]
async fn does_not_clean_up_provider_session_resources_owned_by_another_harness() {
    let (first_setup, second_setup) = (chat_setup(Default::default()), chat_setup(Default::default()));
    first_setup.faux.set_responses([allocating("first root"), allocating("first child")]);
    second_setup.faux.set_responses([allocating("second")]);
    let (first, first_root) = open_chat(Arc::new(MemoryStorage::new()) as Arc<dyn Storage>, &first_setup).await;
    let ownerless = CreateOptions { ownership: ConversationOwnership::Ownerless, ..CreateOptions::default() }
        .with_agent(AgentChange::model(faux_model()));
    let first_child = first.create_conversation(ownerless, &context()).await.unwrap();
    let (second, second_root) = open_chat(Arc::new(MemoryStorage::new()) as Arc<dyn Storage>, &second_setup).await;
    let first_ids = [allocate(&first_root, &first).await, allocate(&first_child, &first).await];
    let second_id = allocate(&second_root, &second).await;
    assert_ne!(first_ids[0], first_ids[1]);
    first.close(&context()).await.unwrap();
    assert!(!live(&first_ids[0]) && !live(&first_ids[1]));
    assert!(live(&second_id));
    second.close(&context()).await.unwrap();
    assert!(!live(&second_id));
}
