//! Message port endpoints shared by every runtime in the process, for `MessageChannel`,
//! `BroadcastChannel`, and workers. A post queues serialized bytes on the peer endpoint and
//! wakes the thread that owns it. Also holds the environment stores behind `SHARE_ENV`.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard};
use std::time::Duration;

use rquickjs::{Array, Context, Ctx, Function, Object, Persistent, TypedArray, Value};

use super::set_fn;
use super::shared::SharedBlock;
use crate::runtime::convert::{bytes_of, bytes_to_js};
use crate::runtime::state::{Message, state};
use crate::runtime::{UncaughtKind, report_error};

/// One message: the serialized value, transferred `ArrayBuffer` contents, port ids, and the
/// memory of each SharedArrayBuffer in it.
#[derive(Clone)]
struct Envelope {
    data: Vec<u8>,
    buffers: Vec<Vec<u8>>,
    ports: Vec<u64>,
    shared: Vec<SharedBlock>,
}

#[derive(Default)]
struct Endpoint {
    peer: Option<u64>,
    peer_closed: bool,
    listening: bool,
    scheduled: bool,
    waiter: Option<Arc<Condvar>>,
    turn: u64,
    remaining: usize,
    queue: VecDeque<Envelope>,
    owner: Option<std::sync::mpsc::Sender<Message>>,
    /// The `BroadcastChannel` name this endpoint joined.
    group: Option<String>,
}

static PORTS: LazyLock<Mutex<HashMap<u64, Endpoint>>> = LazyLock::new(Default::default);
static ENVS: LazyLock<Mutex<HashMap<u64, BTreeMap<String, String>>>> = LazyLock::new(Default::default);
static NEXT: AtomicU64 = AtomicU64::new(1);

thread_local! {
    /// Callback id of this JavaScript thread's port dispatcher.
    static DISPATCHER: Cell<u64> = const { Cell::new(0) };
    static OWNED: RefCell<HashSet<u64>> = RefCell::default();
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

impl Endpoint {
    fn dequeue(&mut self, id: u64) -> Option<Envelope> {
        let message = self.queue.pop_front()?;
        // Decoding can fail or be interrupted before JS constructs the new ports.
        if !message.ports.is_empty() {
            OWNED.with_borrow_mut(|owned| owned.extend(&message.ports));
        }
        self.notify(id);
        Some(message)
    }

    fn notify(&mut self, id: u64) {
        if let Some(waiter) = &self.waiter {
            waiter.notify_one();
        }
        if self.scheduled {
            return;
        }
        let ready = if self.queue.is_empty() { self.peer_closed } else { self.listening };
        if ready && let Some(owner) = &self.owner {
            self.scheduled = owner.send(Message::Port(id)).is_ok();
        }
    }
}

/// Drain one port with a tick and promise checkpoint between callbacks. Return true
/// when more work remains for the next turn.
pub(crate) fn dispatch(context: &Context, id: u64, turn: u64, mut checkpoint: impl FnMut() -> bool) -> bool {
    // The callback can close the port or transfer it to another thread.
    while OWNED.with_borrow(|owned| owned.contains(&id)) {
        let message = {
            let mut ports = lock(&PORTS);
            let Some(endpoint) = ports.get_mut(&id) else { break };
            if endpoint.queue.is_empty() || !endpoint.listening {
                endpoint.scheduled = false;
                if !endpoint.queue.is_empty() || !endpoint.peer_closed {
                    break;
                }
                None
            } else {
                // Node gives each port the larger of its initial backlog and 1000 messages.
                if endpoint.turn != turn {
                    endpoint.turn = turn;
                    endpoint.remaining = endpoint.queue.len().max(1000);
                }
                if endpoint.remaining == 0 {
                    return true;
                }
                endpoint.remaining -= 1;
                endpoint.dequeue(id)
            }
        };
        let closing = message.is_none();
        context.with(|ctx| deliver(&ctx, id, message));
        if !checkpoint() || closing {
            break;
        }
    }
    false
}

fn deliver(ctx: &Ctx<'_>, id: u64, message: Option<Envelope>) {
    let callback = state().callbacks.borrow().get(&DISPATCHER.get()).cloned();
    let Some(function) = callback.and_then(|callback| callback.restore(ctx).ok()) else { return };
    let result = match message {
        Some(message) => to_js(ctx.clone(), message).and_then(|value| function.call::<_, ()>((id, value))),
        None => function.call::<_, ()>((id,)),
    };
    if let Err(error) = result {
        report_error(ctx, UncaughtKind::Exception, error);
    }
}

fn channel() -> (u64, u64) {
    let first = NEXT.fetch_add(2, Ordering::Relaxed);
    let mut ports = lock(&PORTS);
    ports.insert(first, Endpoint { peer: Some(first + 1), ..Default::default() });
    ports.insert(first + 1, Endpoint { peer: Some(first), ..Default::default() });
    OWNED.with_borrow_mut(|owned| owned.extend([first, first + 1]));
    (first, first + 1)
}

fn queue(ports: &mut HashMap<u64, Endpoint>, target: u64, envelope: Envelope) {
    if let Some(endpoint) = ports.get_mut(&target) {
        endpoint.queue.push_back(envelope);
        endpoint.notify(target);
    }
}

fn relinquish(ids: &[u64]) {
    if !ids.is_empty() {
        OWNED.with_borrow_mut(|owned| {
            for id in ids {
                owned.remove(id);
            }
        });
    }
}

/// Return true when the destination was posted to itself and Node would warn.
fn post_envelope(id: u64, envelope: Envelope) -> bool {
    let mut ports = lock(&PORTS);
    relinquish(&envelope.ports);
    let Some(peer) = ports.get(&id).and_then(|endpoint| endpoint.peer) else {
        close_all(&mut ports, envelope.ports);
        return false;
    };
    if envelope.ports.contains(&peer) {
        close_all(&mut ports, envelope.ports);
        return true;
    }
    queue(&mut ports, peer, envelope);
    false
}

fn broadcast(id: u64, envelope: Envelope) {
    let mut ports = lock(&PORTS);
    let Some(group) = ports.get(&id).and_then(|endpoint| endpoint.group.clone()) else { return };
    let targets: Vec<u64> = ports
        .iter()
        .filter(|(other, endpoint)| **other != id && endpoint.group.as_ref() == Some(&group))
        .map(|(other, _)| *other)
        .collect();
    for target in targets {
        queue(&mut ports, target, envelope.clone());
    }
}

fn close_all(ports: &mut HashMap<u64, Endpoint>, mut ids: Vec<u64>) {
    while let Some(id) = ids.pop() {
        let Some(endpoint) = ports.remove(&id) else { continue };
        if let Some(peer_id) = endpoint.peer
            && let Some(peer) = ports.get_mut(&peer_id)
        {
            peer.peer = None;
            peer.peer_closed = true;
            peer.notify(peer_id);
        }
        // A discarded message owns any ports transferred into it.
        for message in endpoint.queue {
            ids.extend(message.ports);
        }
    }
}

fn close(id: u64) {
    OWNED.with_borrow_mut(|owned| owned.remove(&id));
    close_all(&mut lock(&PORTS), vec![id]);
}

/// Until the worker thread takes ownership, its startup message can still hold transferred ports.
pub(super) struct StartupPorts(Option<[u64; 2]>);

impl StartupPorts {
    pub(super) fn take(ids: [u64; 2]) -> Self {
        relinquish(&ids);
        Self(Some(ids))
    }

    pub(super) fn claim(mut self) {
        if let Some(ids) = self.0.take() {
            OWNED.with_borrow_mut(|owned| owned.extend(ids));
        }
    }
}

impl Drop for StartupPorts {
    fn drop(&mut self) {
        if let Some(ids) = self.0 {
            close_all(&mut lock(&PORTS), ids.to_vec());
        }
    }
}

pub(crate) fn close_owned() {
    OWNED.with_borrow_mut(|owned| {
        if !owned.is_empty() {
            close_all(&mut lock(&PORTS), owned.drain().collect());
        }
    });
}

/// Detach stops delivery. Ownership changes only when the queue takes the transfer.
fn attach(id: u64, attach: bool) {
    let mut ports = lock(&PORTS);
    let Some(endpoint) = ports.get_mut(&id) else { return };
    endpoint.owner = attach.then(|| state().sender.clone());
    endpoint.listening = false;
    endpoint.scheduled = false;
    endpoint.turn = 0;
    endpoint.notify(id);
}

fn listen(id: u64, listening: bool) {
    if let Some(endpoint) = lock(&PORTS).get_mut(&id) {
        endpoint.listening = listening;
        endpoint.notify(id);
    }
}

fn receive<'js>(ctx: Ctx<'js>, id: u64) -> rquickjs::Result<Value<'js>> {
    let envelope = lock(&PORTS).get_mut(&id).and_then(|endpoint| endpoint.dequeue(id));
    let Some(envelope) = envelope else { return Ok(Value::new_undefined(ctx)) };
    to_js(ctx, envelope)
}

/// Registration and import.meta.resolve block the caller, but not the hook worker.
fn wait_for_reply<'js>(ctx: Ctx<'js>, id: u64) -> rquickjs::Result<Value<'js>> {
    let state = state();
    let ready = Arc::new(Condvar::new());
    let mut ports = lock(&PORTS);
    while let Some(endpoint) = ports.get_mut(&id) {
        if let Some(message) = endpoint.dequeue(id) {
            drop(ports);
            return to_js(ctx, message);
        }
        if endpoint.peer_closed
            || state.shared.shutdown_requested.load(Ordering::SeqCst)
            || state.shared.interrupt.load(Ordering::SeqCst)
            || super::vm::deadline_passed(&state.shared.vm_deadline)
        {
            break;
        }
        endpoint.waiter = Some(ready.clone());
        // Interrupts do not send port messages.
        (ports, _) = ready.wait_timeout(ports, Duration::from_millis(20)).unwrap_or_else(|poison| poison.into_inner());
    }
    drop(ports);
    Ok(Value::new_undefined(ctx))
}

fn to_js<'js>(ctx: Ctx<'js>, envelope: Envelope) -> rquickjs::Result<Value<'js>> {
    let result = Object::new(ctx.clone())?;
    result.set("data", bytes_to_js(&ctx, envelope.data)?)?;
    let buffers = Array::new(ctx.clone())?;
    for (index, bytes) in envelope.buffers.into_iter().enumerate() {
        buffers.set(index, bytes_to_js(&ctx, bytes)?)?;
    }
    result.set("buffers", buffers)?;
    result.set("ports", envelope.ports)?;
    let shared = Array::new(ctx.clone())?;
    for (index, block) in envelope.shared.iter().enumerate() {
        shared.set(index, block.adopt(&ctx)?)?;
    }
    result.set("shared", shared)?;
    Ok(result.into_value())
}

fn shared_blocks(ctx: &Ctx<'_>, buffers: &[Value<'_>]) -> rquickjs::Result<Vec<SharedBlock>> {
    buffers.iter().map(|buffer| SharedBlock::of(ctx, buffer)).collect()
}

fn post<'js>(
    ctx: Ctx<'js>,
    id: u64,
    data: TypedArray<'js, u8>,
    buffers: Vec<TypedArray<'js, u8>>,
    ports: Vec<u64>,
    shared: Vec<Value<'js>>,
) -> rquickjs::Result<bool> {
    let shared = shared_blocks(&ctx, &shared)?;
    let buffers = buffers.iter().map(bytes_of).collect();
    Ok(post_envelope(id, Envelope { data: bytes_of(&data), buffers, ports, shared }))
}

fn join(name: String) -> u64 {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    lock(&PORTS).insert(id, Endpoint { group: Some(name), ..Default::default() });
    OWNED.with_borrow_mut(|owned| owned.insert(id));
    id
}

fn env_natives(object: &Object<'_>) -> rquickjs::Result<()> {
    set_fn(object, "envCreate", |entries: HashMap<String, String>| {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        lock(&ENVS).insert(id, entries.into_iter().collect());
        id
    })?;
    set_fn(object, "envGet", |id: u64, key: String| lock(&ENVS).get(&id).and_then(|env| env.get(&key).cloned()))?;
    set_fn(object, "envSet", |id: u64, key: String, value: String| {
        lock(&ENVS).entry(id).or_default().insert(key, value);
    })?;
    set_fn(object, "envDelete", |id: u64, key: String| {
        lock(&ENVS).entry(id).or_default().remove(&key);
    })?;
    set_fn(object, "envKeys", |id: u64| lock(&ENVS).get(&id).map(|env| env.keys().cloned().collect::<Vec<_>>()))?;
    Ok(())
}

pub(crate) fn natives<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    set_fn(&object, "setDispatcher", |ctx: Ctx<'js>, callback: Function<'js>| {
        let state = state();
        let id = state.next_id();
        state.callbacks.borrow_mut().insert(id, Persistent::save(&ctx, callback));
        DISPATCHER.set(id);
    })?;
    set_fn(&object, "channel", || {
        let (first, second) = channel();
        vec![first, second]
    })?;
    set_fn(&object, "attach", |id: u64| attach(id, true))?;
    set_fn(&object, "detach", |id: u64| attach(id, false))?;
    set_fn(&object, "onClose", |ctx: Ctx<'js>, callback: Function<'js>| {
        state().closing.borrow_mut().push(Persistent::save(&ctx, callback));
    })?;
    set_fn(&object, "listen", listen)?;
    set_fn(&object, "post", post)?;
    set_fn(&object, "receive", receive)?;
    set_fn(&object, "waitForReply", wait_for_reply)?;
    set_fn(&object, "close", close)?;
    set_fn(&object, "join", join)?;
    set_fn(&object, "broadcast", |ctx: Ctx<'js>, id: u64, data: TypedArray<'js, u8>, shared: Vec<Value<'js>>| {
        let shared = shared_blocks(&ctx, &shared)?;
        broadcast(id, Envelope { data: bytes_of(&data), buffers: Vec::new(), ports: Vec::new(), shared });
        Ok::<_, rquickjs::Error>(())
    })?;
    // A new SharedArrayBuffer over the same memory, for structuredClone in this thread.
    set_fn(&object, "cloneShared", |ctx: Ctx<'js>, buffer: Value<'js>| SharedBlock::of(&ctx, &buffer)?.adopt(&ctx))?;
    set_fn(&object, "busy", |busy: bool| if busy { state().add_busy() } else { state().remove_busy() })?;
    env_natives(&object)?;
    super::worker::natives(&object)?;
    Ok(object)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn late_idle_request_waits_for_referenced_work() {
        use crate::runtime::{JsRuntime, JsRuntimeOptions};
        use std::time::Duration;

        let dir = tempfile::tempdir().unwrap();
        let mut options = JsRuntimeOptions::new(dir.path());
        options.tokio = Some(tokio::runtime::Handle::current());
        let runtime = JsRuntime::new(options).unwrap();
        runtime.post(|_| state().worker_before_exit.set(true)).unwrap();

        // Delay the controller's idle request until the first batch has already yielded.
        let script = r#"
const { port1, port2 } = new MessageChannel();
let n = 0;
const seen = [];
port1.on("message", () => {
  if (++n === 1) port1.unref();
  if (n < 1001) port2.postMessage(n);
  else port1.close();
});
port2.postMessage(0);
process.on("beforeExit", () => {
  seen.push(n);
  if (n === 1000) port1.ref();
});
__pi_internal.workerBeforeExit = () => process.emit("beforeExit");
new Promise(resolve => __pi_internal.onIdle(resolve))
"#;
        let stage = dir.path().join("stage");
        tokio::time::timeout(Duration::from_secs(30), async {
            std::fs::write(&stage, "first batch").unwrap();
            runtime.eval(script).await.unwrap();
            std::fs::write(&stage, "late idle").unwrap();
            runtime.idle().await.unwrap();
            // Node 22.22.2 resumes the port when beforeExit references it again.
            assert_eq!(runtime.eval("seen").await.unwrap().into_json(), serde_json::json!([1000, 1001]));
        })
        .await
        .unwrap_or_else(|_| panic!("timed out at {}", std::fs::read_to_string(stage).unwrap()));
    }

    #[test]
    fn shutdown_closes_transfers_even_before_decoding() {
        let (sender, receiver) = channel();
        let (first, second) = channel();
        let (third, fourth) = channel();
        let envelope = Envelope { data: vec![], buffers: vec![], ports: vec![second, fourth], shared: vec![] };
        post_envelope(sender, envelope);
        relinquish(&[sender, first, third]);
        assert!(!OWNED.with_borrow(|owned| owned.contains(&second)));
        // Stop between popping the message and creating the first JS wrapper.
        lock(&PORTS).get_mut(&receiver).unwrap().dequeue(receiver).unwrap();
        close_owned();
        for peer in [sender, first, third] {
            assert!(lock(&PORTS)[&peer].peer_closed);
            close(peer);
        }
    }
}
