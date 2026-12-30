//! Port of upstream `test/harness-hook-reads.test.ts`: entry reads for hooks and tasks (#11141).

use crate::support;

use std::sync::{Arc, Mutex};

use pi_durable::entries::{ASSISTANT_ENTRY, USER_ENTRY};
use pi_durable::harness::generation::{GenerationHooks, generation_task};
use pi_durable::harness::*;
use pi_durable::session::Tx;
use pi_durable::storage::MemoryStorage;
use pi_durable::tasks::TaskOptions;
use pi_durable::testing::faux::RegisterFauxProviderOptions;
use pi_durable::{EntryId, EntryRecord, ScanOrder};
use serde_json::json;
use support::chat::answer;
use support::harness_support::*;
use support::task_support::completed;

/// What the hook saw: the kinds of the page it read, and the kind of its first entry read as a user entry.
type Seen = (Vec<String>, Option<String>);

fn ascending() -> EntryRange {
    EntryRange { order: Some(ScanOrder::Ascending), ..EntryRange::default() }
}

fn ids(entries: &[EntryRecord]) -> Vec<EntryId> {
    entries.iter().map(|entry| entry.id).collect()
}

#[tokio::test]
async fn reads_raw_history_and_single_entries_from_a_hook() {
    let setup = chat_setup(RegisterFauxProviderOptions::default());
    let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
    let sink = seen.clone();
    let hooks = GenerationHooks {
        on_yield: Some(Arc::new(move |_, api, context| {
            let sink = sink.clone();
            Box::pin(async move {
                let page = api.entries(ascending(), 10, None, &context).await?;
                let first = page.items[0].id;
                let user = api.typed_entry(&USER_ENTRY, first, &context).await?;
                sink.lock().unwrap().push((kinds(&page.items), user.map(|user| user.record.kind)));
                // Another kind: none.
                assert!(api.typed_entry(&ASSISTANT_ENTRY, first, &context).await?.is_none());
                Ok(None)
            })
        })),
        ..GenerationHooks::default()
    };
    setup.registry.install(Extension::new("reader").hook(hook(&generation_task(), hooks))).unwrap();
    setup.faux.set_responses([answer("done")]);
    let (harness, root) = open_chat(Arc::new(MemoryStorage::new()), &setup).await;
    root.submit(SubmissionDraft::input("go"), &ctx()).await.unwrap().wait(&ctx()).await.unwrap();
    // The answer is not committed yet when `on_yield` asks.
    assert_eq!(*seen.lock().unwrap(), [(vec!["pi.user".to_string()], Some("pi.user".to_string()))]);
    harness.close(&ctx()).await.unwrap();
}

#[tokio::test]
async fn pages_a_tasks_conversation_history_by_entry_id_range() {
    let setup = chat_setup(RegisterFauxProviderOptions::default());
    let pages: Arc<Mutex<Vec<Vec<EntryId>>>> = Arc::default();
    let sink = pages.clone();
    let reader = define_task(
        TaskDefinition::new("test.reader", 1, |_| Ok(json!({ "phase": "run" }).into()))
            .phase("run", move |_, runtime, context| {
                let sink = sink.clone();
                async move {
                    let all = runtime.entries(ascending(), 1, None, &context).await?;
                    sink.lock().unwrap().push(ids(&all.items));
                    let rest = runtime.entries(ascending(), 1, all.next, &context).await?;
                    sink.lock().unwrap().push(ids(&rest.items));
                    let only = rest.items[0].id;
                    let range = EntryRange { min_entry_id: Some(only), max_entry_id: Some(only), order: None };
                    let bounded = runtime.entries(range, 10, None, &context).await?;
                    sink.lock().unwrap().push(ids(&bounded.items));
                    runtime.commit(|_, _| async { Ok(completed(json!(null))) }, &context).await
                }
            })
            .abort(|_, _, _| async { Ok(()) }),
    );
    setup.registry.install(Extension::new("reader").task(reader.clone())).unwrap();
    setup.faux.set_responses([answer("done")]);
    let (harness, root) = open_chat(Arc::new(MemoryStorage::new()), &setup).await;
    root.submit(SubmissionDraft::input("go"), &ctx()).await.unwrap().wait(&ctx()).await.unwrap();
    let conversation = root.id;
    let create = move |tx: Tx| async move {
        tx.create_task(reader, json!(null).into(), TaskOptions::conversation(conversation)).await
    };
    let id = root.commit(create, &ctx()).await.unwrap();
    harness.wait_for_task(id, &ctx()).await.unwrap();
    let entries = all_entries(&root).await;
    assert_eq!(kinds(&entries), ["pi.user", "pi.assistant"]);
    assert_eq!(*pages.lock().unwrap(), [vec![entries[0].id], vec![entries[1].id], vec![entries[1].id]]);
    harness.close(&ctx()).await.unwrap();
}
