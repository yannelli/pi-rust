//! Opening a connection: one try per transport, retries after transient HTTP errors, and the
//! listeners that keep tools current.

use std::path::Path;
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

use super::{CONNECT_RETRY_DELAYS, Inner, McpServerConnection, ServerState, Status};
use crate::client::{McpClient, McpClientOptions, RequestOptions};
use crate::config::McpConfigScope;
use crate::elicitation::McpElicitation;
use crate::error::{McpError, OAuthError};
use crate::transport::SharedTransport;
use crate::types::{McpProtocolMode, ResourceTemplate, Root, STATELESS_PROTOCOL_VERSION, SubscriptionFilter, Tool};

const STDERR_TAIL_CHARS: usize = 2_000;
/// Delays before reopening the tool change subscription of a server on MCP 2026-07-28 after it ended,
/// by the number of ends in a row. A subscription open longer than the last delay resets the count;
/// after the last delay, tool changes are not followed until the next connection.
const LISTEN_RETRY_DELAYS: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(5), Duration::from_secs(30)];
/// Bounds `server/discover` of a stdio server started again after it rejected `initialize`. It already
/// answered once; a legacy server that ignores the request must not hold up the error.
const RESTART_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Servers that do not implement `resources/templates/list` have no templates.
pub(super) async fn list_templates(
    client: &McpClient,
    options: RequestOptions,
) -> Result<Vec<ResourceTemplate>, McpError> {
    match client.list_resource_templates(options).await {
        Err(error) if error.is_method_not_found() => Ok(Vec::new()),
        result => result,
    }
}

fn stderr_tail(transport: &SharedTransport) -> Option<String> {
    let stderr = transport.stderr()?;
    let trimmed = stderr.trim();
    // Counted in UTF-16 units, as upstream does.
    let mut units = 0;
    let kept = trimmed.char_indices().rev().take_while(|(_, character)| {
        units += character.len_utf16();
        units <= STDERR_TAIL_CHARS
    });
    kept.last().map(|(start, _)| trimmed[start..].to_string())
}

fn root(cwd: &Path) -> Root {
    let uri = url::Url::from_file_path(cwd).map_or_else(|()| format!("file://{}", cwd.display()), String::from);
    Root { uri, name: cwd.file_name().map(|name| name.to_string_lossy().into_owned()) }
}

struct Listed {
    tools: Vec<Tool>,
    has_resources: bool,
}

fn is_current(status: &Status, client: &McpClient) -> bool {
    status.client.as_ref().is_some_and(|current| current.same(client))
}

impl Inner {
    pub(super) fn lock(&self) -> MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn handle(self: &Arc<Self>) -> McpServerConnection {
        McpServerConnection { inner: self.clone() }
    }

    pub(super) fn changed(self: &Arc<Self>) {
        if let Some(on_change) = &self.options.on_change {
            on_change(&self.handle());
        }
    }

    fn tools_changed(self: &Arc<Self>) {
        if let Some(on_tools) = &self.options.on_tools {
            on_tools(&self.handle());
        }
    }

    /// Resolves once a connect in progress finished, whatever its result.
    pub(super) async fn settle_opening(&self) {
        let opening = self.opening.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        if let Some(opening) = opening {
            let _ = opening.await;
        }
    }

    pub(super) fn sign_in_required_message(&self) -> String {
        let entry = &self.options.entry;
        let command = match entry.config.auth_provider() {
            Some(provider) => format!("/login {provider}"),
            None => "/mcp".into(),
        };
        format!("MCP server \"{}\" requires sign-in. Run {command} to sign in.", entry.name)
    }

    /// Servers that still reject the request after a refresh need the user to sign in again.
    pub(super) fn needs_sign_in(&self, error: &McpError) -> bool {
        matches!(error, McpError::OAuth(OAuthError::AuthorizationRequired))
            || (self.auth.is_some() && matches!(error, McpError::AuthRequired { .. }))
    }

    pub(super) fn mark_needs_auth(self: &Arc<Self>) {
        {
            let mut status = self.lock();
            if self.shutdown.is_cancelled() {
                return;
            }
            status.state = ServerState::NeedsAuth;
            status.error = None;
        }
        self.changed();
    }

    pub(super) async fn drop_client(&self, client: &McpClient) {
        {
            let mut status = self.lock();
            if is_current(&status, client) {
                status.client = None;
            }
        }
        client.close().await;
    }

    pub(super) async fn open(self: Arc<Self>) -> Result<McpClient, McpError> {
        {
            let mut status = self.lock();
            // A `close` that ran before this task started did not wait for it.
            if self.shutdown.is_cancelled() {
                return Err(McpError::other(format!("MCP server \"{}\" is shut down", self.options.entry.name)));
            }
            status.state = ServerState::Connecting;
        }
        self.changed();
        let is_http = self.options.entry.config.is_http();
        let retries: &[Duration] = if is_http { &CONNECT_RETRY_DELAYS } else { &[] };
        let configured = self.options.entry.config.protocol;
        let mut protocol = configured.unwrap_or_default();
        // Set once a stdio server was started again with the stateless revision; reported if that fails too.
        let mut rejected: Option<McpError> = None;
        let mut retry = 0;
        loop {
            self.lock().stderr_tail = None;
            let connect_timeout = rejected.as_ref().map(|_| RESTART_CONNECT_TIMEOUT);
            let error = match self.connect_once(protocol, connect_timeout).await {
                Ok(client) => return Ok(client),
                Err(error) => error,
            };
            // A stdio server that only speaks the stateless revision may exit after rejecting `initialize`
            // (rmcp servers do), or refuse it on that process; start it once more with that revision.
            // Not after a timeout: that server ignores requests it does not know.
            let restart = configured.is_none()
                && rejected.is_none()
                && !is_http
                && matches!(&error, McpError::InitializeRejected { discover_error, .. }
                    if !matches!(**discover_error, McpError::Timeout(_)));
            if restart && !self.shutdown.is_cancelled() {
                rejected = Some(error);
                protocol = McpProtocolMode::Stateless;
                continue;
            }
            let delay = retries.get(retry).filter(|_| !self.shutdown.is_cancelled() && error.is_transient());
            let reported = rejected.clone().unwrap_or(error);
            let Some(delay) = delay else { return Err(self.connect_failed(reported)) };
            retry += 1;
            tokio::select! {
                () = tokio::time::sleep(*delay) => {}
                () = self.shutdown.cancelled() => return Err(self.connect_failed(reported)),
            }
        }
    }

    async fn connect_once(
        self: &Arc<Self>,
        protocol: McpProtocolMode,
        connect_timeout: Option<Duration>,
    ) -> Result<McpClient, McpError> {
        let options = &self.options;
        let timeout = self.handle().timeout();
        let mut client_options = McpClientOptions::new("pi", options.client_version.clone());
        client_options.protocol = Some(protocol);
        client_options.request_timeout = Some(timeout);
        client_options.connect_timeout = connect_timeout.map(|connect| connect.min(timeout));
        client_options.roots = Some(vec![root(&options.cwd)]);
        if options.elicitation.is_some() {
            client_options.capabilities.insert("elicitation".into(), McpElicitation::capability());
        }
        // Messages from servers an ACP client supplied are not written to the log file.
        let log = options.log.clone().filter(|_| options.entry.scope != Some(McpConfigScope::Client));
        // Servers on the stateless revision send log messages only for requests that ask for them.
        if log.is_some() {
            client_options.log_level = Some("info".into());
        }
        let client = McpClient::new(client_options);
        if let Some(elicitation) = &options.elicitation {
            elicitation.install(&client, &options.entry.name, log.clone());
        }
        if let Some(log) = log {
            let name = options.entry.name.clone();
            client.on_notification("notifications/message", move |params| log.write(&name, params));
        }
        let transport = match (options.create_transport)(&options.entry, &options.cwd, self.auth.clone()) {
            Ok(transport) => transport,
            Err(error) => {
                client.close().await;
                return Err(error);
            }
        };
        // Shutting down stops the connect: closing the client fails its pending requests.
        let result = tokio::select! {
            result = self.initialize(&client, &transport) => result,
            () = self.shutdown.cancelled() => Err(McpError::closed()),
        };
        let error = match result.and_then(|listed| self.publish(&client, listed)) {
            Ok(()) => {
                self.tools_changed();
                self.changed();
                let capabilities = client.server_capabilities().unwrap_or_default();
                let list_changed = capabilities.0.get("tools").and_then(|tools| tools.get("listChanged"));
                if client.protocol_version().as_deref() == Some(STATELESS_PROTOCOL_VERSION)
                    && list_changed == Some(&serde_json::Value::Bool(true))
                {
                    tokio::spawn(self.clone().watch_tool_changes(client.clone()));
                }
                return Ok(client);
            }
            Err(error) => error,
        };
        client.close().await;
        // Shutdown can win the select before `initialize` hands the transport to the client.
        transport.close().await;
        let tail = stderr_tail(&transport);
        self.lock().stderr_tail = tail;
        Err(error)
    }

    /// Install a connected client, unless `close` began: it cancels `shutdown` before it takes the
    /// status lock, so a client published under that lock is one `close` takes and closes.
    fn publish(&self, client: &McpClient, listed: Listed) -> Result<(), McpError> {
        let mut status = self.lock();
        if self.shutdown.is_cancelled() {
            return Err(McpError::other("shut down while connecting"));
        }
        if !client.is_connected() {
            return Err(McpError::other("connection closed during setup"));
        }
        status.client = Some(client.clone());
        status.tools = listed.tools;
        status.has_resources = listed.has_resources;
        status.instructions = client.instructions().map(|text| text.trim().to_string()).filter(|text| !text.is_empty());
        status.state = ServerState::Connected;
        status.error = None;
        Ok(())
    }

    async fn initialize(self: &Arc<Self>, client: &McpClient, transport: &SharedTransport) -> Result<Listed, McpError> {
        client.connect(transport.clone()).await?;
        let weak = Arc::downgrade(self);
        let (weak_tools, weak_client_tools) = (weak.clone(), client.downgrade());
        client.on_notification("notifications/tools/list_changed", move |_| {
            let (Some(inner), Some(client)) = (weak_tools.upgrade(), weak_client_tools.upgrade()) else { return };
            tokio::spawn(inner.refresh_tools(client));
        });
        let (weak_client, closed_transport) = (client.downgrade(), transport.clone());
        client.on_close(move || {
            if let (Some(inner), Some(client)) = (weak.upgrade(), weak_client.upgrade()) {
                inner.handle_client_close(&client, &closed_transport);
            }
        });
        // Servers without the tools capability (prompts or resources only) do not answer tools/list.
        // Resources are not listed here: listing every one can take long (a large drive, say), and the
        // resource tools list and read them on demand.
        let capabilities = client.server_capabilities().unwrap_or_default();
        let tools = if capabilities.tools() { client.list_tools(RequestOptions::default()).await? } else { Vec::new() };
        Ok(Listed { tools, has_resources: capabilities.resources() })
    }

    fn connect_failed(self: &Arc<Self>, error: McpError) -> McpError {
        let needs_sign_in = self.needs_sign_in(&error);
        let message = {
            let mut status = self.lock();
            let closed = self.shutdown.is_cancelled();
            if needs_sign_in && !closed {
                status.state = ServerState::NeedsAuth;
                status.error = None;
                None
            } else {
                status.state = if closed { ServerState::Closed } else { ServerState::Failed };
                let message = match &status.stderr_tail {
                    Some(tail) => format!("{error}\n{tail}"),
                    None => error.to_string(),
                };
                status.error = Some(message.clone());
                Some(message)
            }
        };
        self.changed();
        match message {
            None => McpError::Other(self.sign_in_required_message()),
            Some(message) => {
                McpError::Other(format!("MCP server \"{}\" failed to connect: {message}", self.options.entry.name))
            }
        }
    }

    /// The transport dropped. The next call reconnects; until then the status shows why.
    fn handle_client_close(self: &Arc<Self>, client: &McpClient, transport: &SharedTransport) {
        {
            let mut status = self.lock();
            if self.shutdown.is_cancelled() || !is_current(&status, client) {
                return;
            }
            status.client = None;
            status.state = ServerState::Disconnected;
            status.error = Some(match stderr_tail(transport) {
                Some(tail) => format!("Connection closed\n{tail}"),
                None => "Connection closed".into(),
            });
        }
        self.changed();
    }

    /// Servers on MCP 2026-07-28 send tool list changes only on a `subscriptions/listen` stream. Keep one
    /// open while `client` is the connection, reopen it when it ends, and refresh the tools after
    /// reopening: changes in between were missed.
    async fn watch_tool_changes(self: Arc<Self>, client: McpClient) {
        let current = |inner: &Self| {
            !inner.shutdown.is_cancelled() && is_current(&inner.lock(), &client) && client.is_connected()
        };
        let last_delay = LISTEN_RETRY_DELAYS[LISTEN_RETRY_DELAYS.len() - 1];
        let mut ends = 0;
        let mut opened = 0;
        while current(&self) {
            let opened_at = Instant::now();
            let filter = SubscriptionFilter { tools_list_changed: Some(true), ..SubscriptionFilter::default() };
            // A failed subscription is reopened below, like one that ended.
            if let Ok(subscription) = client.listen(filter, Some(self.shutdown.clone())).await {
                if subscription.notifications.tools_list_changed != Some(true) {
                    subscription.close();
                    return;
                }
                if opened > 0 {
                    tokio::spawn(self.clone().refresh_tools(client.clone()));
                }
                let _ = subscription.closed().await;
            }
            opened += 1;
            ends = if opened_at.elapsed() > last_delay { 1 } else { ends + 1 };
            let Some(delay) = LISTEN_RETRY_DELAYS.get(ends - 1) else { return };
            if !current(&self) {
                return;
            }
            tokio::select! {
                () = tokio::time::sleep(*delay) => {}
                () = self.shutdown.cancelled() => return,
            }
        }
    }

    async fn refresh_tools(self: Arc<Self>, client: McpClient) {
        match client.list_tools(RequestOptions::default()).await {
            Ok(tools) => {
                {
                    let mut status = self.lock();
                    if self.shutdown.is_cancelled() || !is_current(&status, &client) {
                        return;
                    }
                    status.tools = tools;
                }
                self.tools_changed();
            }
            Err(error) => self.lock().error = Some(format!("Failed to refresh tools: {error}")),
        }
        self.changed();
    }
}

#[cfg(test)]
mod tests;
