//! Snapshots of a run: the deltas appended between two edits of a streaming message. Each delta
//! becomes an edit in a short log, and each snapshot is a replica of the message at one point of
//! it. A replica nobody else holds catches up by applying the edits it missed, so a consumer that
//! keeps only recent snapshots pays for each delta rather than for the message so far. A snapshot
//! someone holds is never written again; when every replica is held, the next one is a copy.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::Partial;
use crate::streaming_json::ArgumentsEdit;
use crate::types::{AssistantMessage, ContentBlock, JsonObject, Message};

/// Replicas kept for reuse: the snapshot the consumer holds last, the one catching up, and spares
/// for consumers that keep a few more for a while, such as a render queue.
const REPLICAS: usize = 4;

/// A held replica further behind than this leaves the pool, so the log stays short.
const MAX_LAG: u64 = 4096;

/// One delta of a run.
pub(super) enum Edit {
    Text(usize, String),
    Thinking(usize, String),
    Arguments(usize, ArgumentsEdit),
    /// The call's whole arguments, from a stream that parses them itself.
    SetArguments(usize, JsonObject),
}

impl Edit {
    pub(super) fn apply(&self, content: &mut [ContentBlock]) {
        match self {
            Self::Text(index, delta) => {
                if let Some(ContentBlock::Text { text, .. }) = content.get_mut(*index) {
                    text.push_str(delta);
                }
            }
            Self::Thinking(index, delta) => {
                if let Some(ContentBlock::Thinking { thinking, .. }) = content.get_mut(*index) {
                    thinking.push_str(delta);
                }
            }
            Self::Arguments(index, edit) => {
                if let Some(ContentBlock::ToolCall(call)) = content.get_mut(*index) {
                    edit.apply(&mut call.arguments);
                }
            }
            Self::SetArguments(index, arguments) => {
                if let Some(ContentBlock::ToolCall(call)) = content.get_mut(*index) {
                    call.arguments.clone_from(arguments);
                }
            }
        }
    }
}

struct Replica {
    message: Arc<Message>,
    /// How many edits of the run it has applied.
    version: u64,
}

/// Run ids, unique in the process; 0 marks a snapshot outside any run.
static RUNS: AtomicU64 = AtomicU64::new(1);

pub(super) struct Replay {
    id: u64,
    /// The content when the run started, until the first replica takes it.
    initial: Option<Vec<ContentBlock>>,
    replicas: Vec<Replica>,
    /// The edits some replica still lacks: `log[i]` makes version `first + i + 1`.
    log: VecDeque<Edit>,
    first: u64,
    version: u64,
}

impl Replay {
    pub(super) fn new(content: Vec<ContentBlock>) -> Self {
        let id = RUNS.fetch_add(1, Ordering::Relaxed);
        Self { id, initial: Some(content), replicas: Vec::new(), log: VecDeque::new(), first: 0, version: 0 }
    }

    /// Apply the next delta. Returns the message after it, with `meta`'s fields around the content.
    pub(super) fn advance(&mut self, edit: Edit, meta: AssistantMessage) -> Partial {
        self.log.push_back(edit);
        self.version += 1;
        let free = self
            .replicas
            .iter()
            .enumerate()
            .filter(|(_, replica)| Arc::strong_count(&replica.message) == 1)
            .max_by_key(|(_, replica)| replica.version)
            .map(|(index, _)| index);
        let index = match free {
            Some(index) => index,
            None => self.add_replica(),
        };
        let Self { id, replicas, log, first, version, .. } = self;
        let replica = &mut replicas[index];
        let Some(Message::Assistant(message)) = Arc::get_mut(&mut replica.message) else {
            unreachable!("a free replica has one owner and holds an assistant message")
        };
        let mut content = std::mem::take(&mut message.content);
        for edit in log.range((replica.version - *first) as usize..) {
            edit.apply(&mut content);
        }
        *message = meta;
        message.content = content;
        replica.version = *version;
        let partial = Partial::from_shared(Arc::clone(&replica.message), *id);

        let newest = *version;
        replicas.retain(|replica| newest - replica.version <= MAX_LAG);
        let oldest = replicas.iter().map(|replica| replica.version).min().unwrap_or(newest);
        while *first < oldest {
            log.pop_front();
            *first += 1;
        }
        partial
    }

    /// How many replicas exist, none before anyone resolves a snapshot.
    #[cfg(test)]
    pub(super) fn replicas(&self) -> usize {
        self.replicas.len()
    }

    /// A copy of the newest replica, or of the starting content. The oldest held replica makes room.
    fn add_replica(&mut self) -> usize {
        let replica = match self.replicas.iter().max_by_key(|replica| replica.version) {
            Some(newest) => Replica { message: Arc::new((*newest.message).clone()), version: newest.version },
            None => {
                let content = self.initial.take().unwrap_or_default();
                let message = Message::Assistant(AssistantMessage { content, ..AssistantMessage::default() });
                Replica { message: Arc::new(message), version: self.first }
            }
        };
        if self.replicas.len() == REPLICAS
            && let Some(oldest) = (0..self.replicas.len()).min_by_key(|&index| self.replicas[index].version)
        {
            self.replicas.swap_remove(oldest);
        }
        self.replicas.push(replica);
        self.replicas.len() - 1
    }
}
