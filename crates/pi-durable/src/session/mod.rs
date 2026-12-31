//! The Session kernel (spec sections 3, 4, 9.1, 9.2, and 10.1): one mutation line, transactions over tables and
//! Chord-tracked documents, the loaded tracker cache, committed publication, states, and watches.

mod assemble;
mod cache;
mod core;
mod draft;
mod forks;
mod guarded;
mod holds;
mod line;
mod observation;
mod observe;
mod observer;
mod plans;
mod reads;
mod tx;
mod tx_docs;
mod tx_writes;
mod watch;

use std::sync::Arc;

use async_trait::async_trait;
use pi_chord::Context;

use self::core::Settings;
pub use self::core::{OnLineDocument, Session};
pub use cache::{DEFAULT_DOCUMENT_RETENTION_MS, DocumentCacheSizes, document_retention};
pub use draft::{Draft, DraftCore};
pub use forks::{ForkDocumentCopy, prepare_fork_document_copies};
pub use holds::{DEFAULT_PERSIST_WITHIN_MS, persist_within};
pub use line::SharedResult;
pub use observation::{CommittedObserver, CommittedStateSource, Release, retirement_operations};
pub(crate) use observer::GuardedObserver;
pub use observer::{Observation, Observer};
pub use pi_chord::WatchHandle;
pub use tx::{TransactionScope, Tx, TxFuture};
pub use watch::DocumentWatch;

use crate::errors::{DurableError, DurableResult};
use crate::types::{CommitChange, CommitPublication, ConversationRecord, ReportInfo, Storage};

/// A document state: hydrated, read-only, and bound to one committed incarnation. Retirement publishes `null`. Upstream
/// removed document states; pi-rust keeps them for its experimental server stack.
pub type DocumentState = pi_chord::state::AttachedReplicatedState;

/// How the Session ended, by `kind`: `closed`, or `failed` with the error that failed it.
#[derive(Clone, Debug)]
pub enum SessionEnd {
    Closed,
    Failed(DurableError),
}

impl SessionEnd {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::Failed(_) => "failed",
        }
    }
}

/// Why a watch ended (spec section 9.1): Chord's `WatchEnd` with the Session's error type.
pub type WatchEnd = pi_chord::WatchEnd<DurableError>;

/// One call of a JSON watch or observer: Chord's `WatchCall` with the Session's error type.
pub type WatchCall = pi_chord::WatchCall<pi_chord::Json, DurableError>;

/// How a Session's close ends what follows it, made once per close: an app's watch `Ended`; a synchronous observer (an
/// adapter following the Session, which may open it again) `Failed` with "session closed", so it follows the next
/// Session; `Ended` stays for an observed owner that ended (a task document's task). A failed Session ends both
/// `Failed` with its error.
#[derive(Clone, Debug)]
pub struct CloseEnds {
    pub watch: WatchEnd,
    pub observer: WatchEnd,
}

pub(crate) fn close_ends(failure: Option<DurableError>) -> CloseEnds {
    match failure {
        Some(error) => CloseEnds { watch: WatchEnd::Failed(error.clone()), observer: WatchEnd::Failed(error) },
        None => CloseEnds { watch: WatchEnd::Ended, observer: WatchEnd::Failed(DurableError::error("session closed")) },
    }
}

/// A synchronous observer of stored commits (`Session::observe_commits()`): `advance` gets each stored commit, `end`
/// the Session's close. Neither may block or call Session operations.
pub trait CommitObserver: Send + Sync {
    /// An error is reported as `ListenerError`, detaches the observer, and ends it `ListenerError`.
    fn advance(&self, publication: &CommitPublication, context: &Context) -> DurableResult<()>;
    /// Called once after the last publication at close: `Failed` with "session closed", or with the error that failed
    /// the Session; never after detach.
    fn end(&self, end: WatchEnd);
}

/// An attached [`CommitObserver`]. `detach()` is idempotent; no `advance` or `end` follows it.
pub struct CommitObservation(pub(crate) pi_chord::Unsubscribe);

impl CommitObservation {
    pub fn detach(&self) {
        self.0.unsubscribe();
    }
}

pub(crate) type CommitListener = Arc<dyn CommitObserver>;

/// What the Session's own components observe of one commit (`follow_commits()`): a stored commit with its own changes,
/// or a deferred one adopted in memory only ([`crate::CommitPersistence`]), which changes documents only. Memory is
/// never behind: a later store of held changes is not observed again.
#[derive(Clone, Debug, PartialEq)]
pub enum ObservedCommit {
    Stored(CommitPublication),
    Memory(Vec<CommitChange>),
}

impl ObservedCommit {
    pub fn changes(&self) -> &[CommitChange] {
        match self {
            Self::Stored(publication) => &publication.changes,
            Self::Memory(changes) => changes,
        }
    }

    /// A commit held in memory: it changes documents only.
    pub fn is_memory(&self) -> bool {
        matches!(self, Self::Memory(_))
    }
}

/// The Session's own commit observer; an error fails the Session.
pub type ObservedCommitListener = Arc<dyn Fn(&ObservedCommit, &Context) -> DurableResult<()> + Send + Sync>;

/// Extension points a layer above the Session (the Harness) supplies; upstream subclasses `SessionImpl`.
#[async_trait]
pub trait SessionHooks: Send + Sync {
    /// Runs inside every transaction that creates or forks a conversation, after its record is staged.
    async fn conversation_created(&self, _tx: &Tx, _record: &ConversationRecord) -> DurableResult<()> {
        Ok(())
    }

    /// Runs after close seals admission and before the line closes Storage.
    async fn before_close(&self) {}

    /// How long a loaded document that nothing observes stays cached after its last use, read at each use; `None`:
    /// the default. See [`document_retention`] for what a value means.
    fn document_retention_ms(&self) -> Option<f64> {
        None
    }

    /// The default window of a deferred commit, read at each use; `None`: the default. See [`persist_within`].
    fn persist_within_ms(&self) -> Option<f64> {
        None
    }

    /// The Session's failure, and errors of listeners, which never fail what ran them, with what each is about and,
    /// when known, the context of the operation that raised it.
    fn report(&self, _error: &DurableError, _info: &ReportInfo, _context: Option<&Context>) {}
}

struct NoHooks;

impl SessionHooks for NoHooks {}

/// Options of [`create_session`].
#[derive(Clone, Default)]
pub struct SessionOptions {
    /// Wall clock in milliseconds for task times; default the system clock.
    pub now: Option<Arc<dyn Fn() -> f64 + Send + Sync>>,
    pub hooks: Option<Arc<dyn SessionHooks>>,
    /// How long a loaded document nothing observes stays cached after its last use: default ten minutes, `0` drops it
    /// right after use, `f64::INFINITY` keeps documents; anything else that is not a count of milliseconds means the
    /// default.
    pub document_retention_ms: Option<f64>,
    /// Refuse every commit with writes with `ReadOnlySession` before it reaches Storage (`HarnessOptions::read_only`).
    pub read_only: bool,
    /// Default `within_ms` of a deferred commit ([`crate::CommitPersistence`]); default 1,000.
    pub persist_within_ms: Option<f64>,
    /// Arms the Session's foreground timers, such as the store of held documents; default a Tokio timer.
    pub set_timer: Option<crate::timers::SetTimer>,
}

/// Open a Session kernel over one storage backend. The first error a Storage method returns fails the Session.
pub fn create_session(storage: Arc<dyn Storage>, options: SessionOptions) -> Session {
    let hooks = options.hooks.unwrap_or_else(|| Arc::new(NoHooks));
    let now = options.now.unwrap_or_else(|| Arc::new(system_now));
    let (given, source) = (options.document_retention_ms, hooks.clone());
    let retention = Arc::new(move || given.or_else(|| source.document_retention_ms()));
    let (within, source) = (options.persist_within_ms, hooks.clone());
    let persist_within = Arc::new(move || within.or_else(|| source.persist_within_ms()));
    let settings = Settings { retention, persist_within, read_only: options.read_only, set_timer: options.set_timer };
    Session::open(storage, hooks, now, settings)
}

fn system_now() -> f64 {
    let elapsed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    elapsed.as_millis() as f64
}
