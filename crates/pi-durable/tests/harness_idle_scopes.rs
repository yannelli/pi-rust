//! Port of upstream `test/harness-idle-scopes.test.ts` (`35dfa7573`): idle checks without per-commit scans. A task
//! change settles only the conversations above it (idle waiters and kept context ranges), expiry runs oldest first
//! from an ordered index, and `wake()` reads only sleeping tasks while work is active. Every case checks the
//! incremental idle state against a full recompute (`Harness::scheduler_idle_state`).
//!
//! Not ported: upstream's two cases where an entry commit drops an expired kept range or one it cannot extend. pi-rust
//! does not extend kept ranges at entry commits; a later read scans the new entries instead.

use crate::support;

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use pi_chord::Json;
use pi_durable::harness::*;
use pi_durable::session::Tx;
use pi_durable::storage::MemoryStorage;
use pi_durable::tasks::TaskOptions;
use pi_durable::timers::{Disarm, TimerCallback, TimerOptions, native_timer};
use pi_durable::*;
use serde_json::{Value, json};
use support::task_support::{aborted, completed, eventually, open_tasks, open_tasks_with};
use support::{ControlledStorage, Deferred, context, flush};
use tokio::task::JoinHandle;

/// Named gates that end `Work` tasks, and signals that their context reads returned. Each test has its own.
#[derive(Default)]
struct Gates {
    gates: Mutex<HashMap<String, Deferred>>,
    reads: Mutex<HashMap<String, Deferred>>,
}

impl Gates {
    fn gate(&self, name: &str) -> Deferred {
        self.gates.lock().unwrap().entry(name.into()).or_default().clone()
    }

    fn read(&self, name: &str) -> Deferred {
        self.reads.lock().unwrap().entry(name.into()).or_default().clone()
    }

    fn open_all(&self) {
        for gate in self.gates.lock().unwrap().values() {
            gate.resolve();
        }
    }
}

const KEEPER: &str = "keeper";

/// Reads the context of conversation `read` (when given), then holds until its gate opens and completes.
fn work_task(gates: Arc<Gates>) -> Task {
    define_task(
        TaskDefinition::new("test.idle.work", 1, |_| Ok(Json::from(json!({ "phase": "run" }))))
            .phase("run", move |task, runtime, context| {
                let gates = gates.clone();
                async move {
                    let name = task.input.get("name").and_then(Json::as_str).unwrap().to_string();
                    if let Some(read) = task.input.get("read").and_then(Json::as_u64) {
                        runtime.context(ConversationId::new(read), &context, None).await?;
                        gates.read(&name).resolve();
                    }
                    let gate = gates.gate(&name);
                    tokio::select! {
                        () = gate.wait() => {}
                        () = aborted(runtime.signal()) => return Ok(()),
                    }
                    runtime.commit(|_, _| async { Ok(completed(Value::Null)) }, &context).await
                }
            })
            .abort(|_, _, _| async { Ok(()) }),
    )
}

fn input(name: &str, read: Option<ConversationId>) -> Json {
    let mut input = json!({ "name": name });
    if let Some(read) = read {
        input["read"] = json!(read.get());
    }
    Json::from(input)
}

/// Background timers declined, as Cloudflare Workers do; foreground ones on Tokio.
fn decline_background(callback: TimerCallback, delay_ms: f64, options: TimerOptions) -> Option<Disarm> {
    if options.background { None } else { native_timer(callback, delay_ms, options) }
}

#[derive(Default)]
struct Options {
    clock: Option<Arc<Mutex<f64>>>,
    retention: Option<Arc<Mutex<f64>>>,
    timers: bool,
}

struct Opened {
    harness: Harness,
    root: Conversation,
    storage: Arc<ControlledStorage>,
    gates: Arc<Gates>,
    work: Task,
}

/// A resumed Harness running `Work` over storage that counts the entry rows each scan returns, with `clock` as its
/// time, the retention `retention` holds, and background timers declined unless `timers`.
async fn open(options: Options) -> Opened {
    let storage = Arc::new(ControlledStorage::default());
    let gates = Arc::new(Gates::default());
    let work = work_task(gates.clone());
    let retention = options.retention.unwrap_or_else(|| Arc::new(Mutex::new(600_000.0)));
    let Options { clock, timers, .. } = options;
    let configure = move |mut harness: HarnessOptions| {
        harness.settings = Some(Arc::new(move || {
            Ok(HarnessSettings { context_retention_ms: Some(*retention.lock().unwrap()), ..HarnessSettings::default() })
        }));
        if let Some(clock) = clock {
            harness = harness.with_now(move || *clock.lock().unwrap());
        }
        if !timers {
            harness = harness.with_set_timer(decline_background);
        }
        harness
    };
    let opened = open_tasks_with(storage.clone(), vec![work.clone()], Arc::new(create_registry()), configure).await;
    let harness = opened.harness;
    harness.resume().unwrap();
    let root = harness.root(&context(), CreateOptions::default()).await.unwrap();
    Opened { harness, root, storage, gates, work }
}

impl Opened {
    /// A new ownerless conversation with `entries` entries.
    async fn conversation(&self, entries: usize) -> Conversation {
        let options = CreateOptions::owned(ConversationOwnership::Ownerless);
        let created = self.harness.create_conversation(options, &context()).await.unwrap();
        for index in 0..entries {
            append_note(&created, json!({ "index": index })).await;
        }
        created
    }

    /// Start `Work` named `name` in `into`, reading conversation `read`, and wait for its read.
    async fn work(&self, name: &str, into: &Conversation, read: Option<ConversationId>) -> TaskId {
        let (work, input, id) = (self.work.clone(), input(name, read), into.id);
        let create = move |tx: Tx| async move { tx.create_task(work, input, TaskOptions::conversation(id)).await };
        let task = into.commit(create, &context()).await.unwrap();
        if read.is_some() {
            self.gates.read(name).wait().await;
        }
        task
    }

    /// Open the gate of `name` and wait for its task, `id`, to end.
    async fn end(&self, name: &str, id: TaskId) {
        self.gates.gate(name).resolve();
        self.harness.wait_for_task(id, &context()).await.unwrap();
    }

    /// `work`, then `end`.
    async fn run(&self, name: &str, into: &Conversation, read: Option<ConversationId>) {
        let id = self.work(name, into, read).await;
        self.end(name, id).await;
    }

    /// Hold a task in `into`, so its chain stays loaded: pi-rust loads the chain of a task a host creates only after
    /// its commit (upstream loads it before, `#membershipKeys`), and a task whose chain is not loaded settles every
    /// scope. End it with `end(KEEPER, id)`.
    async fn keep(&self, into: &Conversation) -> TaskId {
        let id = self.work(KEEPER, into, None).await;
        quiet().await;
        id
    }

    /// The entry rows a read of `read` from a new task in `into` scans.
    async fn rows_of(&self, name: &str, into: &Conversation, read: ConversationId) -> usize {
        let before = self.storage.scanned_rows.load(Ordering::SeqCst);
        let id = self.work(name, into, Some(read)).await;
        let rows = self.storage.scanned_rows.load(Ordering::SeqCst) - before;
        self.end(name, id).await;
        rows
    }

    fn idle(&self) -> IdleState {
        self.harness.scheduler_idle_state()
    }

    async fn task_status(&self, id: TaskId) -> TaskStatus {
        self.harness.get_task(id, &context()).await.unwrap().unwrap().status()
    }
}

async fn append_note(conversation: &Conversation, data: Value) -> EntryRecord {
    let (id, draft) = (conversation.id, EntryDraft { data: Some(Json::from(data)), ..EntryDraft::new("note") });
    conversation.commit(move |tx: Tx| async move { tx.append_entry(id, draft).await }, &context()).await.unwrap()
}

/// `wait_for_idle` of `conversation`, running.
fn idle_wait(conversation: &Conversation) -> JoinHandle<DurableResult<()>> {
    let conversation = conversation.clone();
    tokio::spawn(async move { conversation.wait_for_idle(&context()).await })
}

fn harness_idle_wait(harness: &Harness) -> JoinHandle<DurableResult<()>> {
    let harness = harness.clone();
    tokio::spawn(async move { harness.wait_for_idle(&context()).await })
}

/// Whether a wait settled after the pending work ran.
async fn settled(wait: &JoinHandle<DurableResult<()>>) -> bool {
    quiet().await;
    wait.is_finished()
}

/// Flush until scheduler passes started by the last changes settled.
async fn quiet() {
    for _ in 0..4 {
        flush().await;
    }
}

fn state(contexts: usize, idle_contexts: usize) -> (usize, usize, usize) {
    (contexts, idle_contexts, 0)
}

fn counts(idle: IdleState) -> (usize, usize, usize) {
    (idle.contexts, idle.idle_contexts, idle.idle_mismatches)
}

fn clock(at: f64) -> Arc<Mutex<f64>> {
    Arc::new(Mutex::new(at))
}

fn set(value: &Arc<Mutex<f64>>, to: f64) {
    *value.lock().unwrap() = to;
}

// ─── idle waiters by scope ──────────────────────────────────────────────────

#[tokio::test]
async fn idle_waiters_resolve_through_owner_chains_owned_conversations_and_ended_tasks_ignoring_background_work() {
    let opened = open(Options::default()).await;
    let (work, root_id) = (opened.work.clone(), opened.root.id);
    let tree = move |tx: Tx| async move {
        let p = tx.create_task(work.clone(), input("p", None), TaskOptions::conversation(root_id)).await?;
        let b = tx.create_task(work.clone(), input("b", None), TaskOptions::owned_by(p)).await?;
        let a = tx.create_task(work.clone(), input("a", None), TaskOptions::owned_by(b)).await?;
        let c = tx.create_conversation(ConversationOwnership::Task { task_id: a }).await?.id;
        tx.create_task(work.clone(), input("d", None), TaskOptions::conversation(c)).await?;
        let background = TaskOptions { background: true, ..TaskOptions::conversation(c) };
        let g = tx.create_task(work, input("g", None), background).await?;
        Ok((p, b, c, g))
    };
    let (_, b, c, g) = opened.root.commit(tree, &context()).await.unwrap();
    let c = opened.harness.conversation(c, &context()).await.unwrap().unwrap();
    let (idle_c, idle_root, idle_all) = (idle_wait(&c), idle_wait(&opened.root), harness_idle_wait(&opened.harness));
    // The owners A and B hold for D: live, though their handlers returned.
    opened.gates.gate("a").resolve();
    opened.gates.gate("b").resolve();
    eventually(|| async { opened.task_status(b).await == TaskStatus::Completing }).await;
    assert_eq!([settled(&idle_c).await, settled(&idle_root).await, settled(&idle_all).await], [false; 3]);
    // D ends: C is idle (G is background); A and B finalize; P still holds the root.
    opened.gates.gate("d").resolve();
    idle_c.await.unwrap().unwrap();
    opened.harness.wait_for_task(b, &context()).await.unwrap();
    assert_eq!([settled(&idle_root).await, settled(&idle_all).await], [false; 2]);
    opened.gates.gate("p").resolve();
    idle_root.await.unwrap().unwrap();
    idle_all.await.unwrap().unwrap();
    assert_ne!(opened.task_status(g).await, TaskStatus::Terminal);
    opened.gates.open_all();
    opened.harness.close(&context()).await.unwrap();
}

#[tokio::test]
async fn idle_waiters_count_work_whose_chain_is_not_loaded_yet_as_inside_until_the_open_reconcile_loads_it() {
    let storage = Arc::new(ControlledStorage::default());
    let gates = Arc::new(Gates::default());
    let work = work_task(gates.clone());
    let first = open_tasks(storage.clone(), vec![work.clone()]).await.harness;
    let first_root = first.root(&context(), CreateOptions::default()).await.unwrap();
    let (task, root_id) = (work.clone(), first_root.id);
    let tree = move |tx: Tx| async move {
        let p = tx.create_task(task.clone(), input("p", None), TaskOptions::conversation(root_id)).await?;
        let c = tx.create_conversation(ConversationOwnership::Task { task_id: p }).await?.id;
        let d = tx.create_task(task, input("d", None), TaskOptions::conversation(c)).await?;
        let other = tx.create_conversation(ConversationOwnership::Ownerless).await?.id;
        Ok((p, d, other))
    };
    let (p, d, other) = first_root.commit(tree, &context()).await.unwrap();
    first.close(&context()).await.unwrap();
    // Reopened, no chain is loaded: P and D count as inside every scope until the reconcile pass loads theirs.
    storage.reopen();
    let harness = open_tasks(storage.clone(), vec![work]).await.harness;
    let idle_other = idle_wait(&harness.conversation(other, &context()).await.unwrap().unwrap());
    let idle_root = idle_wait(&harness.root(&context(), CreateOptions::default()).await.unwrap());
    idle_other.await.unwrap().unwrap();
    assert!(!settled(&idle_root).await);
    harness.resume().unwrap();
    gates.gate("d").resolve();
    harness.wait_for_task(d, &context()).await.unwrap();
    assert!(!settled(&idle_root).await);
    gates.gate("p").resolve();
    harness.wait_for_task(p, &context()).await.unwrap();
    idle_root.await.unwrap().unwrap();
    harness.close(&context()).await.unwrap();
}

#[tokio::test]
async fn idle_waiters_resolve_a_waiter_on_an_unrelated_conversation_without_settling_the_busy_one() {
    let opened = open(Options::default()).await;
    let (busy, other) = (opened.conversation(0).await, opened.conversation(0).await);
    let held = opened.work("held", &busy, None).await;
    let quick = opened.work("quick", &other, None).await;
    let (idle_busy, idle_other) = (idle_wait(&busy), idle_wait(&other));
    opened.end("quick", quick).await;
    idle_other.await.unwrap().unwrap();
    assert!(!settled(&idle_busy).await);
    opened.end("held", held).await;
    idle_busy.await.unwrap().unwrap();
    opened.harness.close(&context()).await.unwrap();
}

#[tokio::test]
async fn checks_every_scope_once_for_a_loaded_chain_not_at_every_later_reconcile() {
    let gates = Arc::new(Gates::default());
    let work = work_task(gates.clone());
    // A paused Harness: nothing runs, so no later task change clears what the chain load left.
    let harness = open_tasks(Arc::new(ControlledStorage::default()), vec![work.clone()]).await.harness;
    let root = harness.root(&context(), CreateOptions::default()).await.unwrap();
    // pi-rust loads the chain of a host-created task after its commit, which settles every scope once.
    let id = root.id;
    let create =
        move |tx: Tx| async move { tx.create_task(work, input("held", None), TaskOptions::conversation(id)).await };
    root.commit(create, &context()).await.unwrap();
    quiet().await;
    let mut checks = vec![harness.scheduler_idle_state().full_idle_checks];
    for _ in 0..2 {
        let wait = idle_wait(&root);
        assert!(!settled(&wait).await);
        wait.abort();
        checks.push(harness.scheduler_idle_state().full_idle_checks);
    }
    assert_eq!(checks, [checks[0]; 3]);
    gates.open_all();
    harness.close(&context()).await.unwrap();
}

// ─── kept context ranges ────────────────────────────────────────────────────

#[tokio::test]
async fn settles_a_run_end_whose_sweep_drops_the_chain_without_a_check_of_every_scope() {
    let opened = open(Options::default()).await;
    let (work, root_id) = (opened.work.clone(), opened.root.id);
    let tree = move |tx: Tx| async move {
        let p = tx.create_task(work.clone(), input("p", None), TaskOptions::conversation(root_id)).await?;
        let t = tx.create_task(work, input("t", None), TaskOptions::owned_by(p)).await?;
        let c = tx.create_conversation(ConversationOwnership::Task { task_id: t }).await?.id;
        // A context range keeps entries: an empty conversation has none to keep.
        tx.append_entry(c, EntryDraft::new("note")).await?;
        Ok((p, t, c))
    };
    let (p, t, c) = opened.root.commit(tree, &context()).await.unwrap();
    let c = opened.harness.conversation(c, &context()).await.unwrap().unwrap();
    let d = opened.work("d", &c, Some(c.id)).await;
    opened.gates.gate("t").resolve();
    eventually(|| async { opened.task_status(t).await == TaskStatus::Completing }).await;
    quiet().await;
    let before = opened.idle();
    assert_eq!(counts(before), state(1, 0));
    // D's end makes C idle, T finalizes, and the sweep forgets C's chain: none of it checks every scope.
    opened.end("d", d).await;
    opened.harness.wait_for_task(t, &context()).await.unwrap();
    quiet().await;
    assert_eq!(opened.idle(), IdleState { idle_contexts: 1, ..before });
    opened.end("p", p).await;
    opened.harness.close(&context()).await.unwrap();
}

#[tokio::test]
async fn drops_a_range_past_its_retention_when_a_task_change_makes_it_busy_again_with_background_timers_declined() {
    let now = clock(1_000.0);
    let retention = clock(1_000.0);
    let opened = open(Options { clock: Some(now.clone()), retention: Some(retention), timers: false }).await;
    let (x, z) = (opened.conversation(2).await, opened.conversation(0).await);
    opened.run("reader", &z, Some(x.id)).await;
    assert_eq!(counts(opened.idle()), state(1, 1));
    set(&now, 2_500.0);
    // No timer expired it; the task change that makes X busy checks expiry first.
    let busy = opened.work("busy", &x, None).await;
    quiet().await;
    assert_eq!(counts(opened.idle()), state(0, 0));
    opened.end("busy", busy).await;
    opened.harness.close(&context()).await.unwrap();
}

#[tokio::test]
async fn drops_a_range_past_its_retention_at_a_reconcile_pass_with_nothing_to_do_with_background_timers_declined() {
    let now = clock(1_000.0);
    let opened = open(Options { clock: Some(now.clone()), retention: Some(clock(1_000.0)), timers: false }).await;
    let (x, z) = (opened.conversation(2).await, opened.conversation(0).await);
    opened.run("reader", &z, Some(x.id)).await;
    let held = opened.work("held", &z, None).await;
    // Held runs: no task changes from here.
    quiet().await;
    assert_eq!(counts(opened.idle()), state(1, 1));
    set(&now, 2_500.0);
    // A wait on busy Z asks for a reconcile pass, which has no work and changes no task: it checks expiry.
    let idle = idle_wait(&z);
    quiet().await;
    assert_eq!(counts(opened.idle()), state(0, 0));
    opened.end("held", held).await;
    idle.await.unwrap().unwrap();
    opened.harness.close(&context()).await.unwrap();
}

#[tokio::test]
async fn expires_in_idle_order_when_the_clock_goes_back() {
    let now = clock(1_000.0);
    let opened = open(Options { clock: Some(now.clone()), retention: Some(clock(1_000.0)), timers: false }).await;
    let (a, b, z) = (opened.conversation(3).await, opened.conversation(5).await, opened.conversation(0).await);
    let keeper = opened.keep(&z).await;
    let fresh_a = opened.rows_of("read a", &z, a.id).await;
    set(&now, 500.0);
    let fresh_b = opened.rows_of("read b", &z, b.id).await;
    assert_eq!(counts(opened.idle()), state(2, 2));
    // B went idle at 500 and expires first, though it went idle last.
    set(&now, 1_600.0);
    opened.run("unrelated", &z, None).await;
    assert_eq!(counts(opened.idle()), state(1, 1));
    assert_eq!(opened.rows_of("again b", &z, b.id).await, fresh_b);
    assert!(opened.rows_of("again a", &z, a.id).await < fresh_a);
    opened.end(KEEPER, keeper).await;
    opened.harness.close(&context()).await.unwrap();
}

#[tokio::test]
async fn drops_every_idle_range_when_retention_becomes_zero_also_one_that_went_idle_after_the_clock_s_now() {
    let (now, retention) = (clock(2_000.0), clock(1_000.0));
    let opened = open(Options { clock: Some(now.clone()), retention: Some(retention.clone()), timers: false }).await;
    let (a, z) = (opened.conversation(2).await, opened.conversation(0).await);
    opened.run("read", &z, Some(a.id)).await;
    assert_eq!(counts(opened.idle()), state(1, 1));
    // The clock goes back below A's idle start; then retention 0 and an unrelated task change.
    set(&now, 1_000.0);
    set(&retention, 0.0);
    opened.run("unrelated", &z, None).await;
    assert_eq!(counts(opened.idle()), state(0, 0));
    opened.harness.close(&context()).await.unwrap();
}

#[tokio::test]
async fn keeps_an_idle_range_s_expiry_when_another_task_reads_it_again() {
    let now = clock(1_000.0);
    let opened = open(Options { clock: Some(now.clone()), retention: Some(clock(1_000.0)), timers: false }).await;
    let (a, b, z) = (opened.conversation(3).await, opened.conversation(5).await, opened.conversation(0).await);
    let keeper = opened.keep(&z).await;
    let fresh_a = opened.rows_of("read a", &z, a.id).await;
    set(&now, 1_500.0);
    let fresh_b = opened.rows_of("read b", &z, b.id).await;
    set(&now, 1_800.0);
    assert!(opened.rows_of("again a", &z, a.id).await < fresh_a);
    set(&now, 2_100.0);
    opened.run("unrelated", &z, None).await;
    assert_eq!(counts(opened.idle()), state(1, 1));
    assert!(opened.rows_of("late b", &z, b.id).await < fresh_b);
    opened.end(KEEPER, keeper).await;
    opened.harness.close(&context()).await.unwrap();
}

#[tokio::test]
async fn applies_a_changed_retention_to_idle_ranges_at_an_unrelated_commit() {
    for (name, changed, kept) in [("shorter", 400.0, 0), ("longer", 10_000.0, 1), ("zero", 0.0, 0)] {
        let (now, retention) = (clock(1_000.0), clock(1_000.0));
        let opened =
            open(Options { clock: Some(now.clone()), retention: Some(retention.clone()), timers: false }).await;
        let (a, z) = (opened.conversation(2).await, opened.conversation(0).await);
        opened.run("read", &z, Some(a.id)).await;
        set(&now, 1_500.0);
        set(&retention, changed);
        opened.run("unrelated", &z, None).await;
        assert_eq!(counts(opened.idle()), state(kept, kept), "{name}");
        opened.harness.close(&context()).await.unwrap();
    }
}

#[tokio::test]
async fn drops_a_range_that_goes_idle_with_zero_retention() {
    let opened = open(Options { retention: Some(clock(0.0)), ..Options::default() }).await;
    let a = opened.conversation(2).await;
    let own = opened.work("own", &a, Some(a.id)).await;
    quiet().await;
    assert_eq!(counts(opened.idle()), state(1, 0));
    opened.end("own", own).await;
    quiet().await;
    assert_eq!(counts(opened.idle()), state(0, 0));
    opened.harness.close(&context()).await.unwrap();
}

#[tokio::test]
async fn expires_idle_ranges_on_the_background_timer() {
    let opened = open(Options { retention: Some(clock(50.0)), timers: true, ..Options::default() }).await;
    let (a, z) = (opened.conversation(2).await, opened.conversation(0).await);
    opened.run("read", &z, Some(a.id)).await;
    assert_eq!(counts(opened.idle()), state(1, 1));
    eventually(|| async { opened.idle().contexts == 0 }).await;
    assert_eq!(opened.idle().idle_mismatches, 0);
    opened.harness.close(&context()).await.unwrap();
}

// ─── incremental idle state ─────────────────────────────────────────────────

/// A random source with a fixed seed.
struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> f64 {
        self.0 = (self.0 * 1_103_515_245 + 12_345) % 2_147_483_648;
        self.0 as f64 / 2_147_483_648.0
    }

    fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        items[(self.next() * items.len() as f64) as usize].clone()
    }
}

#[tokio::test]
async fn incremental_idle_state_equals_a_full_recompute_after_every_step_of_random_nested_work() {
    let mut random = Seeded(42);
    let opened = open(Options::default()).await;
    // A context range keeps entries: every conversation gets one.
    append_note(&opened.root, Value::Null).await;
    let mut conversations = vec![opened.root.id];
    let mut live: Vec<(String, TaskId, ConversationId)> = Vec::new();
    let handle = async |id: ConversationId| opened.harness.conversation(id, &context()).await.unwrap().unwrap();
    for (step, count) in (0..200).zip(0..) {
        let action = random.next();
        let name = format!("t{count}");
        if action < 0.1 {
            let created = opened.conversation(1).await;
            conversations.push(created.id);
        } else if action < 0.45 || live.is_empty() {
            // A task in any conversation, also one whose owner chain ended and was swept; it may read a context.
            let into = random.pick(&conversations);
            let read = if random.next() < 0.6 { Some(random.pick(&conversations)) } else { None };
            let background = random.next() < 0.15;
            let (work, task_input) = (opened.work.clone(), input(&name, read));
            let options = TaskOptions { background, ..TaskOptions::conversation(into) };
            let create = move |tx: Tx| async move { tx.create_task(work, task_input, options).await };
            let id = handle(into).await.commit(create, &context()).await.unwrap();
            live.push((name.clone(), id, into));
            if read.is_some() {
                opened.gates.read(&name).wait().await;
            }
        } else if action < 0.6 {
            // Work a live task owns: a child task, or an owned conversation with a task that reads it.
            let index = (random.next() * live.len() as f64) as usize;
            let (_, owner, owner_conversation) = live[index].clone();
            let status = opened.harness.get_task(owner, &context()).await.unwrap().map(|task| task.status());
            if matches!(status, None | Some(TaskStatus::Terminal | TaskStatus::Completing)) {
                live.remove(index);
                continue;
            }
            let conversation = random.next() < 0.5;
            let (work, task_name) = (opened.work.clone(), name.clone());
            let create = move |tx: Tx| async move {
                if !conversation {
                    let id = tx.create_task(work, input(&task_name, None), TaskOptions::owned_by(owner)).await?;
                    return Ok((id, owner_conversation, false));
                }
                let child = tx.create_conversation(ConversationOwnership::Task { task_id: owner }).await?.id;
                tx.append_entry(child, EntryDraft::new("note")).await?;
                let id = tx.create_task(work, input(&task_name, Some(child)), TaskOptions::conversation(child)).await?;
                Ok((id, child, true))
            };
            let (id, into, read) = handle(owner_conversation).await.commit(create, &context()).await.unwrap();
            if read {
                conversations.push(into);
            }
            live.push((name.clone(), id, into));
            if read {
                opened.gates.read(&name).wait().await;
            }
        } else {
            let index = (random.next() * live.len() as f64) as usize;
            let (ended, _, _) = live.remove(index);
            opened.gates.gate(&ended).resolve();
        }
        quiet().await;
        let idle = opened.idle();
        assert_eq!(idle.idle_mismatches, 0, "step {step}");
    }
    // Upstream also expects no idle check of every scope here. In pi-rust a task created in a conversation whose
    // chain the sweep dropped is loaded after its commit, and that settles every scope (see `Opened::keep`).
    let idle = opened.idle();
    assert!(idle.contexts > 5, "{idle:?}");
    assert!(idle.idle_contexts > 0, "{idle:?}");
    assert!(idle.idle_contexts < idle.contexts, "{idle:?}");
    opened.gates.open_all();
    opened.harness.close(&context()).await.unwrap();
}

// ─── wake() ─────────────────────────────────────────────────────────────────

fn record(id: u64, state: Value, extra: Value) -> StorageWrite {
    let mut value = json!({
        "id": id, "conversationId": ROOT_CONVERSATION_ID.get(), "kind": "test.idle.work", "version": 1,
        "input": { "name": format!("seeded{id}") }, "state": state, "background": false, "abortRequested": false,
    });
    for (key, field) in extra.as_object().unwrap() {
        value[key] = field.clone();
    }
    StorageWrite::Task { value: serde_json::from_value(value).unwrap() }
}

fn sleeping(until: f64) -> Value {
    json!({ "status": "sleeping", "checkpoint": { "phase": "run" }, "until": until })
}

fn sleeps() -> StorageWrite {
    record(10, sleeping(5_000.0), json!({}))
}

/// Storage holding the root conversation and `writes`.
async fn seeded_storage(writes: Vec<StorageWrite>) -> Arc<MemoryStorage> {
    let storage = Arc::new(MemoryStorage::new());
    let root = StorageWrite::Conversation { value: serde_json::from_value(json!({ "id": 0 })).unwrap() };
    let writes: Vec<StorageWrite> = std::iter::once(root).chain(writes).collect();
    storage.commit(&writes, &|_| {}, &context()).await.unwrap();
    storage
}

fn at_1000(options: HarnessOptions) -> HarnessOptions {
    options.with_now(|| 1_000.0)
}

#[tokio::test]
async fn wake_reads_the_sleeping_tasks_and_scans_live_tasks_only_while_nothing_runs() {
    let pending = json!({ "status": "pending", "checkpoint": { "phase": "run" } });
    let waiting = json!({ "status": "waiting", "checkpoint": { "phase": "run" }, "on": [10], "policy": "allSettled" });
    let completing = json!({ "status": "completing", "outcome": { "status": "completed", "result": null } });
    let cases: Vec<(&str, Vec<StorageWrite>, Wake)> = vec![
        ("a sleeping task", vec![sleeps()], Wake { active: false, at: Some(5_000.0) }),
        (
            "an abort-marked sleeping task, which runs its handler",
            vec![sleeps(), record(11, sleeping(3_000.0), json!({ "abortRequested": true }))],
            Wake { active: true, at: Some(5_000.0) },
        ),
        ("a sleeping task that is due", vec![record(11, sleeping(500.0), json!({}))], Wake { active: true, at: None }),
        (
            "a task waiting on a live one",
            vec![sleeps(), record(11, waiting, json!({}))],
            Wake { active: false, at: Some(5_000.0) },
        ),
        (
            "a completing task holding for a sleeping child",
            vec![record(11, completing, json!({})), record(10, sleeping(5_000.0), json!({ "owner": 11 }))],
            Wake { active: false, at: Some(5_000.0) },
        ),
        (
            "a task no definition can take",
            vec![sleeps(), record(11, pending.clone(), json!({ "kind": "test.idle.missing" }))],
            Wake { active: false, at: Some(5_000.0) },
        ),
        ("a pending task", vec![sleeps(), record(11, pending, json!({}))], Wake { active: true, at: Some(5_000.0) }),
    ];
    for (name, writes, expected) in cases {
        let storage = seeded_storage(writes).await;
        let work = work_task(Arc::new(Gates::default()));
        let harness = open_tasks_with(storage, vec![work], Arc::new(create_registry()), at_1000).await.harness;
        quiet().await;
        assert_eq!(harness.wake().unwrap(), expected, "{name}");
        harness.close(&context()).await.unwrap();
    }
}

#[tokio::test]
async fn wake_with_an_invocation_running_is_active_and_still_finds_the_earliest_sleep() {
    let storage = seeded_storage(vec![sleeps()]).await;
    let gates = Arc::new(Gates::default());
    let work = work_task(gates.clone());
    let harness = open_tasks_with(storage, vec![work.clone()], Arc::new(create_registry()), at_1000).await.harness;
    harness.resume().unwrap();
    let root = harness.root(&context(), CreateOptions::default()).await.unwrap();
    let id = root.id;
    let create =
        move |tx: Tx| async move { tx.create_task(work, input("running", None), TaskOptions::conversation(id)).await };
    let task = root.commit(create, &context()).await.unwrap();
    eventually(|| async { harness.get_task(task, &context()).await.unwrap().unwrap().status() == TaskStatus::Running })
        .await;
    assert_eq!(harness.wake().unwrap(), Wake { active: true, at: Some(5_000.0) });
    gates.gate("running").resolve();
    harness.wait_for_task(task, &context()).await.unwrap();
    quiet().await;
    assert_eq!(harness.wake().unwrap(), Wake { active: false, at: Some(5_000.0) });
    gates.open_all();
    harness.close(&context()).await.unwrap();
}
