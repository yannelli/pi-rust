//! Namespaces whose tools are still coming (upstream `PendingNamespace`), such as the tools of an MCP
//! server that is still connecting. A tool provider declares one before its tools exist; codemode scripts
//! may call its tools before they are registered, and the call waits for them.

use std::sync::Arc;

use tokio::sync::watch;

use crate::tool_model::ToolNamespace;

type Outcome = Option<Result<(), String>>;

/// A namespace whose tools are still coming, named `<namespace.name>__<tool>`.
#[derive(Clone, Debug)]
pub struct PendingNamespace {
    pub namespace: ToolNamespace,
    pub ready: PendingReady,
}

/// When a pending namespace stops being pending: `Ok` once its tools are registered, `Err` with why they will
/// not come. Clones share one outcome, set by the [`PendingSettle`] made with it.
#[derive(Clone)]
pub struct PendingReady {
    outcome: watch::Receiver<Outcome>,
    start: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// Settles a [`PendingReady`]. Dropping it unsettled ends the wait without a reason, as for a provider that
/// went away.
pub struct PendingSettle(watch::Sender<Outcome>);

impl PendingReady {
    pub fn new() -> (PendingSettle, Self) {
        let (sender, outcome) = watch::channel(None);
        (PendingSettle(sender), Self { outcome, start: None })
    }

    /// Run `start` when something waits for the namespace: for tools that come only once they are used, as those
    /// of an MCP server that connects on first use (pi-rust).
    pub fn with_start(mut self, start: impl Fn() + Send + Sync + 'static) -> Self {
        self.start = Some(Arc::new(start));
        self
    }

    /// The outcome, once settled. Looking does not start anything.
    pub fn outcome(&self) -> Option<Result<(), String>> {
        let settled = self.outcome.borrow().clone();
        match settled {
            Some(outcome) => Some(outcome),
            None if self.outcome.has_changed().is_err() => Some(Ok(())),
            None => None,
        }
    }

    /// Wait until the namespace stops being pending.
    pub async fn wait(&self) -> Result<(), String> {
        if let Some(start) = &self.start {
            start();
        }
        let mut outcome = self.outcome.clone();
        match outcome.wait_for(Option::is_some).await {
            Ok(settled) => settled.clone().unwrap_or(Ok(())),
            Err(_) => Ok(()),
        }
    }
}

impl std::fmt::Debug for PendingReady {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingReady").field("outcome", &self.outcome()).finish_non_exhaustive()
    }
}

impl PendingSettle {
    /// Settle the namespace. Only the first outcome counts; returns whether this one did.
    pub fn settle(&self, outcome: Result<(), String>) -> bool {
        self.0.send_if_modified(|current| {
            if current.is_some() {
                return false;
            }
            *current = Some(outcome);
            true
        })
    }

    pub fn is_settled(&self) -> bool {
        self.0.borrow().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn settles_once_and_reports_a_dropped_settle_as_ready() {
        let (settle, ready) = PendingReady::new();
        assert_eq!(ready.outcome(), None);
        let waiting = tokio::spawn({
            let ready = ready.clone();
            async move { ready.wait().await }
        });
        assert!(settle.settle(Err("refused".into())));
        assert!(!settle.settle(Ok(())));
        assert_eq!(waiting.await.unwrap(), Err("refused".into()));
        assert_eq!(ready.outcome(), Some(Err("refused".into())));

        let (settle, ready) = PendingReady::new();
        drop(settle);
        assert_eq!(ready.outcome(), Some(Ok(())));
        assert_eq!(ready.wait().await, Ok(()));
    }

    #[tokio::test]
    async fn starts_what_it_waits_for_only_when_waited_for() {
        let started = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (settle, ready) = PendingReady::new();
        let counter = started.clone();
        let ready = ready.with_start(move || {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        assert_eq!(ready.outcome(), None);
        assert_eq!(started.load(std::sync::atomic::Ordering::SeqCst), 0);
        settle.settle(Ok(()));
        assert_eq!(ready.wait().await, Ok(()));
        assert_eq!(started.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}
