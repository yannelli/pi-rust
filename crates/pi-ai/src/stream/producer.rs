//! The task that sends a stream's events. A spawned producer and a reader on another task hand
//! over every event between threads: the reader drains the channel, parks, and the next event
//! wakes it again. Here the producer starts as a spawned task, so a request goes out at once and
//! runs on without a reader, and the reader takes it over on its first read and polls it itself.

use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError, TryLockError};
use std::task::{Context, Poll};

use futures::future::BoxFuture;

type Slot = Arc<Mutex<Option<BoxFuture<'static, ()>>>>;

#[derive(Default)]
pub(super) struct Producer(State);

#[derive(Default)]
enum State {
    #[default]
    None,
    /// Running as a spawned task until the reader takes it.
    Shared(Slot),
    /// Driven by the reader.
    Owned(BoxFuture<'static, ()>),
}

impl Producer {
    pub(super) fn start(task: impl Future<Output = ()> + Send + 'static) -> Self {
        let slot: Slot = Arc::new(Mutex::new(Some(Box::pin(task))));
        tokio::spawn(Starter(Arc::clone(&slot)));
        Self(State::Shared(slot))
    }

    /// Poll the producer on the reader's task, taking it over first. `false` when it was not
    /// polled: it ended, or its spawned task is polling it now and will wake the reader.
    pub(super) fn drive(&mut self, context: &mut Context<'_>) -> bool {
        if let State::Shared(slot) = &self.0 {
            let task = match slot.try_lock() {
                Ok(mut task) => task.take(),
                Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner().take(),
                Err(TryLockError::WouldBlock) => return false,
            };
            self.0 = task.map_or(State::None, State::Owned);
        }
        let State::Owned(task) = &mut self.0 else { return false };
        if poll_guarded(task, context).is_ready() {
            self.0 = State::None;
        }
        true
    }
}

impl Drop for Producer {
    fn drop(&mut self) {
        // A reader that stops early leaves the rest to Tokio, as before it took the producer.
        if let State::Owned(task) = std::mem::take(&mut self.0)
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(Starter(Arc::new(Mutex::new(Some(task)))));
        }
    }
}

/// The spawned task: polls the producer while it is in the slot.
struct Starter(Slot);

impl Future for Starter {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(task) = slot.as_mut() else { return Poll::Ready(()) };
        let polled = poll_guarded(task, context);
        if polled.is_ready() {
            *slot = None;
        }
        polled
    }
}

/// A producer that panics ends: dropping it drops its sender, which ends the stream, as a
/// panicking spawned task did. The panic hook has reported it.
fn poll_guarded(task: &mut BoxFuture<'static, ()>, context: &mut Context<'_>) -> Poll<()> {
    catch_unwind(AssertUnwindSafe(|| task.as_mut().poll(context))).unwrap_or(Poll::Ready(()))
}
