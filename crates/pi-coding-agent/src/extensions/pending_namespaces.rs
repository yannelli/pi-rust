//! Namespaces extensions declare with `pi.registerPendingNamespace()` (upstream `pendingNamespaces` of the
//! extension runtime): each is pending until its `ready` promise settles, which JavaScript reports by id.

use std::collections::HashMap;
use std::sync::Mutex;

use pi_agent::{PendingNamespace, PendingReady, PendingSettle, ToolNamespace};

use crate::agent_session::lock;

#[derive(Default)]
pub(crate) struct DeclaredNamespaces {
    state: Mutex<Declared>,
}

#[derive(Default)]
struct Declared {
    next_id: u64,
    /// The pending ones by declaration id, one per name.
    pending: Vec<(u64, PendingNamespace)>,
    /// Settles of every declaration whose promise has not settled, also of replaced ones.
    settles: HashMap<u64, PendingSettle>,
}

impl DeclaredNamespaces {
    /// Declare `namespace` pending until [`Self::settle`] with the returned id. Declaring a name again replaces the
    /// earlier declaration.
    pub fn declare(&self, namespace: ToolNamespace) -> u64 {
        let mut state = lock(&self.state);
        state.next_id += 1;
        let id = state.next_id;
        let (settle, ready) = PendingReady::new();
        state.settles.insert(id, settle);
        let entry = PendingNamespace { namespace, ready };
        match state.pending.iter_mut().find(|(_, known)| known.namespace.name == entry.namespace.name) {
            Some(slot) => *slot = (id, entry),
            None => state.pending.push((id, entry)),
        }
        id
    }

    /// The declaration's promise settled: resolved (`None`) or rejected with `reason`.
    pub fn settle(&self, id: u64, reason: Option<String>) {
        let settle = {
            let mut state = lock(&self.state);
            state.pending.retain(|(known, _)| *known != id);
            state.settles.remove(&id)
        };
        if let Some(settle) = settle {
            settle.settle(reason.map_or(Ok(()), Err));
        }
    }

    pub fn list(&self) -> Vec<PendingNamespace> {
        lock(&self.state).pending.iter().map(|(_, entry)| entry.clone()).collect()
    }
}
