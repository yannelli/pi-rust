//! Shared snapshots of a streaming assistant message.

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use serde::{Serialize, Serializer};

use crate::streaming_json::ArgumentsEdit;
use crate::types::{AssistantMessage, JsonObject, Message};

/// How a tool delta changed its partial arguments. Some providers supply their own
/// parsed object instead of streaming JSON.
#[derive(Clone)]
pub enum ArgumentDelta {
    Changes(Arc<ArgumentsEdit>),
    Replacement(Arc<JsonObject>),
}

/// A snapshot of an assistant message while it streams. A snapshot never changes, and cloning
/// one shares it: handing the same partial to every consumer of an event copies nothing.
#[derive(Clone)]
pub struct Partial(Arc<Message>, u64, Option<ArgumentDelta>);

impl Partial {
    pub fn new(message: AssistantMessage) -> Self {
        Self(Arc::new(Message::Assistant(message)), 0, None)
    }

    /// The run of deltas the snapshot belongs to: between two snapshots of one run, the message
    /// changed only by the deltas of the events in between. `None` outside a run.
    pub fn delta_run(&self) -> Option<u64> {
        (self.1 != 0).then_some(self.1)
    }

    /// The edit for a tool call delta within a run, without scanning the accumulated arguments.
    pub fn argument_delta(&self) -> Option<&ArgumentDelta> {
        self.2.as_ref()
    }

    /// The snapshot as a transcript message, shared rather than copied.
    pub fn message(&self) -> &Arc<Message> {
        &self.0
    }

    /// The message, copied only when the snapshot is still shared.
    pub fn into_message(self) -> AssistantMessage {
        match Arc::unwrap_or_clone(self.0) {
            Message::Assistant(message) => message,
            _ => unreachable!("a partial holds an assistant message"),
        }
    }

    /// Whether both are the same snapshot, without comparing contents.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(super) fn from_shared(message: Arc<Message>, run: u64, arguments: Option<ArgumentDelta>) -> Self {
        debug_assert!(matches!(*message, Message::Assistant(_)));
        Self(message, run, arguments)
    }
}

impl Deref for Partial {
    type Target = AssistantMessage;

    fn deref(&self) -> &AssistantMessage {
        match &*self.0 {
            Message::Assistant(message) => message,
            _ => unreachable!("a partial holds an assistant message"),
        }
    }
}

impl From<AssistantMessage> for Partial {
    fn from(message: AssistantMessage) -> Self {
        Self::new(message)
    }
}

impl Default for Partial {
    fn default() -> Self {
        Self::new(AssistantMessage::default())
    }
}

impl PartialEq for Partial {
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other) || **self == **other
    }
}

impl PartialEq<AssistantMessage> for Partial {
    fn eq(&self, other: &AssistantMessage) -> bool {
        **self == *other
    }
}

impl PartialEq<Partial> for AssistantMessage {
    fn eq(&self, other: &Partial) -> bool {
        *self == **other
    }
}

impl fmt::Debug for Partial {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(formatter)
    }
}

impl Serialize for Partial {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (**self).serialize(serializer)
    }
}
