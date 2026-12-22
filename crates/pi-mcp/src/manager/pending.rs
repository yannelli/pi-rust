//! Servers as pending namespaces (upstream `declarePending` in `extensions/mcp/index.ts`): a server with tools
//! not declared to the model is pending while it connects without tools registered, its first connection and a
//! reconnect or sign-in after a failure. Codemode scripts can call its tools before they are registered, and the
//! call waits. An idle `lazy` server without a tool cache is pending too, and waiting for it connects it.

use std::sync::Arc;

use futures::FutureExt;
use pi_agent::{PendingNamespace, PendingReady, PendingSettle};

use super::registry::server_namespace;
use super::status::first_line;
use super::{Inner, McpManager, Ready};
use crate::error::McpError;
use crate::runtime::{McpServerConnection, ServerState};
use crate::section::has_indirect_tools;

/// A declaration of the server's namespace as pending.
pub(super) struct PendingCell {
    settle: Arc<PendingSettle>,
    ready: PendingReady,
    /// Made for an idle `lazy` server; its next connection takes it over.
    idle: bool,
}

impl McpManager {
    /// The namespaces of the servers that are pending now.
    pub fn pending_namespaces(&self) -> Vec<PendingNamespace> {
        let mut state = self.inner.lock();
        let idle: Vec<u64> = state
            .servers
            .iter()
            .filter(|server| state.is_idle(server) && !server.cached && has_indirect_tools(&server.entry))
            .filter(|server| server.pending.as_ref().is_none_or(|cell| cell.settle.is_settled()))
            .map(|server| server.id)
            .collect();
        for id in idle {
            let weak = Arc::downgrade(&self.inner);
            let (settle, ready) = PendingReady::new();
            let ready = ready.with_start(move || {
                if let Some(inner) = weak.upgrade() {
                    inner.connect_idle(id);
                }
            });
            if let Some(server) = state.server_mut(id) {
                server.pending = Some(PendingCell { settle: Arc::new(settle), ready, idle: true });
            }
        }
        let servers = state.servers.iter().filter(|server| server.enabled() && has_indirect_tools(&server.entry));
        servers
            .filter_map(|server| {
                let cell = server.pending.as_ref().filter(|cell| !cell.settle.is_settled())?;
                Some(PendingNamespace { namespace: server_namespace(&server.entry, None), ready: cell.ready.clone() })
            })
            .collect()
    }
}

impl Inner {
    /// Make the server's namespace pending until `attempt` settles, when some of its tools are not declared to the
    /// model. It is ready once its tools are registered; it fails with why they will not come: the attempt failed,
    /// or the server needs a sign-in.
    pub(super) fn declare_pending(self: &Arc<Self>, id: u64, attempt: Ready) {
        let settle = {
            let mut state = self.lock();
            let Some(server) = state.server_mut(id).filter(|server| has_indirect_tools(&server.entry)) else { return };
            match server.pending.as_mut().filter(|cell| cell.idle && !cell.settle.is_settled()) {
                Some(cell) => {
                    cell.idle = false;
                    cell.settle.clone()
                }
                None => {
                    let (settle, ready) = PendingReady::new();
                    let settle = Arc::new(settle);
                    server.pending = Some(PendingCell { settle: settle.clone(), ready, idle: false });
                    settle
                }
            }
        };
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            attempt.await;
            settle.settle(weak.upgrade().map_or(Ok(()), |inner| inner.attempt_outcome(id)));
        });
    }

    /// A reconnect is pending like a first connect while the server has no tools registered, such as after a
    /// failure.
    pub(super) fn declare_pending_reconnect(self: &Arc<Self>, id: u64, attempt: Ready) {
        let without_tools = {
            let state = self.lock();
            let tools = state.server(id).and_then(|server| state.registry.server_tools(&server.entry.name));
            tools.is_none_or(<[String]>::is_empty)
        };
        if without_tools {
            self.declare_pending(id, attempt);
        }
    }

    /// Why the server's tools will not come after a connection attempt, if they will not.
    fn attempt_outcome(&self, id: u64) -> Result<(), String> {
        let state = self.lock();
        let Some(server) = state.server(id) else { return Ok(()) };
        let Some(connection) = &server.connection else { return Ok(()) };
        match connection.state() {
            ServerState::Failed => {
                let error = connection.error().unwrap_or_else(|| "unknown error".into());
                Err(first_line(&error).to_string())
            }
            ServerState::NeedsAuth => Err(format!("it needs a sign-in (/mcp login {})", server.entry.name)),
            _ => Ok(()),
        }
    }

    /// The server's tools are registered, which ends its pending connection attempt.
    pub(super) fn tools_arrived(&self, name: &str) {
        let settle = {
            let state = self.lock();
            let cell = state.named(name).and_then(|server| server.pending.as_ref()).filter(|cell| !cell.idle);
            cell.map(|cell| cell.settle.clone())
        };
        if let Some(settle) = settle {
            settle.settle(Ok(()));
        }
    }

    /// Reconnect `connection`; its server is pending meanwhile while it has no tools registered.
    pub(super) async fn reconnect_pending(self: &Arc<Self>, connection: &McpServerConnection) -> Result<(), McpError> {
        let (done, finished) = tokio::sync::oneshot::channel::<()>();
        let attempt: Ready = async move {
            let _ = finished.await;
        }
        .boxed()
        .shared();
        let id = self.lock().named(connection.name()).map(|server| server.id);
        if let Some(id) = id {
            self.declare_pending_reconnect(id, attempt);
        }
        let result = connection.reconnect().await;
        drop(done);
        result
    }
}
