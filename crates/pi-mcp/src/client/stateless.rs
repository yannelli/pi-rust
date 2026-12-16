//! The stateless revision (MCP 2026-07-28): picking it after a rejected `initialize`, `server/discover`,
//! multi round-trip requests, and `subscriptions/listen`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures::FutureExt;
use futures::future::{BoxFuture, Shared};
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::{McpClient, RequestOptions, SendExtras};
use crate::error::McpError;
use crate::jsonrpc::JsonRpcId;
use crate::stateless::{
    InputRequest, STATELESS_ERROR_CODES, StatelessResult, read_stateless_result, validate_discover_result,
};
use crate::transport::SharedTransport;
use crate::transport::http::json_rpc_error_in;
use crate::types::{InitializeResult, STATELESS_PROTOCOL_VERSION, SubscriptionFilter};

/// Bounds `server/discover` after a rejected `initialize`. The server already answered once, so a
/// stateless server answers quickly; a legacy server that ignores the request must not hold up the error.
const DISCOVER_AFTER_INITIALIZE_TIMEOUT: Duration = Duration::from_secs(10);
/// Rounds of input a server may ask for before one request completes. Servers may ask again until they
/// have what they need; this bounds a server that never does.
const MAX_INPUT_ROUNDS: usize = 16;
/// Methods whose results may ask for input in MCP 2026-07-28 (multi round-trip requests).
const INPUT_METHODS: [&str; 3] = ["tools/call", "resources/read", "prompts/get"];

/// An open `subscriptions/listen` request, as the dispatcher sees it.
pub(super) struct Subscription {
    pub acknowledge: Option<oneshot::Sender<SubscriptionFilter>>,
    pub ended_by_server: Arc<AtomicBool>,
}

/// An open `subscriptions/listen` stream of a server on the stateless revision.
#[derive(Clone)]
pub struct McpSubscription {
    /// The notification types the server agreed to send.
    pub notifications: SubscriptionFilter,
    closed: Shared<BoxFuture<'static, Result<(), McpError>>>,
    cancel: CancellationToken,
}

impl McpSubscription {
    /// Settles when the subscription ends: `Ok` when the server ended it or `close` was called, an
    /// error when the connection or the stream failed.
    pub async fn closed(&self) -> Result<(), McpError> {
        self.closed.clone().await
    }

    pub fn close(&self) {
        self.cancel.cancel();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Rejection {
    Stateless,
    Unknown,
}

/// What a failed `initialize` tells about the server. Servers that only speak the stateless revision
/// reject it with a JSON-RPC error, over HTTP with a 400: `Stateless` when the error has a code only
/// that revision uses, `Unknown` for other such rejections, and `None` for failures that are no answer
/// (timeouts, closed connections, authorization).
fn initialize_rejection(error: &McpError) -> Option<Rejection> {
    let code = match error {
        McpError::Rpc { code, .. } => Some(*code),
        McpError::Http { status: 400, body, .. } => json_rpc_error_in(body).map(|error| error.code),
        _ => return None,
    };
    Some(if code.is_some_and(|code| STATELESS_ERROR_CODES.contains(&code)) {
        Rejection::Stateless
    } else {
        Rejection::Unknown
    })
}

/// The connection closed under a request: the transport closed, or the stdio server was gone when
/// written to.
fn is_connection_lost(error: &McpError) -> bool {
    matches!(error, McpError::ConnectionClosed(_))
}

impl McpClient {
    pub(super) fn is_stateless(&self) -> bool {
        self.inner.shared().stateless
    }

    /// `initialize` first, so servers of every earlier revision see what they always saw. Only a server
    /// that rejects it is asked with `server/discover`. When that fails too, the error is an
    /// [`McpError::InitializeRejected`] with the rejection's message, or with the message of
    /// `server/discover` when the rejection proved a stateless server that is still there. Such a server
    /// failing `server/discover` without answering it (sign-in required, say) fails with that error.
    pub(super) async fn initialize_or_discover(
        &self,
        transport: &SharedTransport,
    ) -> Result<InitializeResult, McpError> {
        let (error, rejection) = match self.initialize(transport).await {
            Ok(Some(result)) => return Ok(result),
            Ok(None) => (
                McpError::other("MCP server answered initialize with the stateless protocol revision"),
                Rejection::Stateless,
            ),
            Err(error) => match initialize_rejection(&error) {
                Some(rejection) => (error, rejection),
                None => return Err(error),
            },
        };
        let timeout = match (rejection, self.connect_timeout()) {
            (Rejection::Stateless, timeout) => timeout,
            (Rejection::Unknown, timeout) if timeout.is_zero() => DISCOVER_AFTER_INITIALIZE_TIMEOUT,
            (Rejection::Unknown, timeout) => timeout.min(DISCOVER_AFTER_INITIALIZE_TIMEOUT),
        };
        let discover_error = match self.discover(transport, timeout).await {
            Ok(result) => return Ok(result),
            Err(error) => error,
        };
        let answered = matches!(discover_error, McpError::Rpc { .. });
        let stateless = rejection == Rejection::Stateless;
        if stateless && !answered && !is_connection_lost(&discover_error) {
            return Err(discover_error);
        }
        let message = if stateless && answered { discover_error.to_string() } else { error.to_string() };
        Err(McpError::InitializeRejected {
            message,
            rejection: Box::new(error),
            discover_error: Box::new(discover_error),
        })
    }

    /// Speak the stateless revision: no handshake, `server/discover` tells what the server offers.
    pub(super) async fn discover(
        &self,
        transport: &SharedTransport,
        timeout: Duration,
    ) -> Result<InitializeResult, McpError> {
        self.inner.shared().stateless = true;
        transport.set_protocol_version(STATELESS_PROTOCOL_VERSION);
        let options = RequestOptions { timeout: Some(timeout), ..RequestOptions::default() };
        let value = self.request_internal("server/discover", None, options, true, SendExtras::default()).await?;
        let discovered = validate_discover_result(&value)?;
        if !discovered.supported_versions.iter().any(|version| version == STATELESS_PROTOCOL_VERSION) {
            return Err(McpError::other(format!(
                "MCP server supports none of this client's protocol versions: {}",
                discovered.supported_versions.join(",")
            )));
        }
        let result = InitializeResult {
            protocol_version: STATELESS_PROTOCOL_VERSION.into(),
            capabilities: discovered.capabilities,
            server_info: discovered.server_info.clone().unwrap_or_default(),
            instructions: discovered.instructions,
        };
        let mut shared = self.inner.shared();
        shared.initialize = Some(result.clone());
        shared.server_info = discovered.server_info;
        Ok(result)
    }

    /// On the stateless revision, a result that asks for input is answered with the handlers of the input
    /// requests' methods, and one of an extension result type with `on_extension_result`; the request is
    /// sent again with the answers until it completes. Every attempt is a new JSON-RPC request.
    pub(super) async fn request_connected(
        &self,
        method: &str,
        params: Option<Value>,
        options: RequestOptions,
        headers: Vec<(String, String)>,
    ) -> Result<Value, McpError> {
        let extras = |headers: &Vec<(String, String)>| SendExtras { headers: headers.clone(), on_id: None };
        if !self.is_stateless() {
            return self.request_internal(method, params, options, false, extras(&headers)).await;
        }
        let mut input: Option<Map<String, Value>> = None;
        for round in 0.. {
            let attempt = match (&params, &input) {
                (params, None) => params.clone(),
                (params, Some(input)) => {
                    let mut attempt = params.as_ref().and_then(Value::as_object).cloned().unwrap_or_default();
                    attempt.extend(input.clone());
                    Some(Value::Object(attempt))
                }
            };
            let value = self.request_internal(method, attempt, options.clone(), false, extras(&headers)).await?;
            input = Some(match read_stateless_result(method, value)? {
                StatelessResult::Complete(value) => return Ok(value),
                _ if round + 1 >= MAX_INPUT_ROUNDS => {
                    return Err(McpError::other(format!(
                        "MCP {method} still asks for input after {MAX_INPUT_ROUNDS} rounds"
                    )));
                }
                StatelessResult::Extension { result_type, result } => {
                    let Some(handler) = &options.on_extension_result else {
                        return Err(McpError::invalid(format!("Unsupported MCP {method} result type: {result_type}")));
                    };
                    let request_state = handler(result, options.cancel.clone().unwrap_or_default()).await?;
                    Map::from_iter([("requestState".into(), json!(request_state))])
                }
                StatelessResult::InputRequired { input_requests, request_state } => {
                    if !INPUT_METHODS.contains(&method) {
                        return Err(McpError::other(format!("MCP {method} result asks for input, which it may not")));
                    }
                    let mut next = Map::new();
                    next.insert("inputResponses".into(), self.answer_input_requests(input_requests, &options).await?);
                    if let Some(state) = request_state {
                        next.insert("requestState".into(), json!(state));
                    }
                    next
                }
            });
        }
        unreachable!("the loop returns")
    }

    async fn answer_input_requests(
        &self,
        requests: Vec<(String, InputRequest)>,
        options: &RequestOptions,
    ) -> Result<Value, McpError> {
        let mut responses = Map::new();
        for (key, request) in requests {
            let handler = self.inner.shared().handlers.get(&request.method).cloned();
            let Some(handler) = handler else {
                return Err(McpError::other(format!(
                    "MCP server asked for input this client does not provide: {}",
                    request.method
                )));
            };
            let cancel = options.cancel.clone().unwrap_or_default();
            let response = match handler(request.params, cancel).await? {
                Value::Null => json!({}),
                response => response,
            };
            responses.insert(key, response);
        }
        Ok(Value::Object(responses))
    }

    /// Open a `subscriptions/listen` stream of a server on the stateless revision, which delivers the
    /// notifications `filter` names to `on_notification` listeners. Resolves once the server
    /// acknowledged it; servers of earlier revisions send their notifications without one. `cancel`
    /// closes it too.
    pub async fn listen(
        &self,
        filter: SubscriptionFilter,
        cancel: Option<CancellationToken>,
    ) -> Result<McpSubscription, McpError> {
        if !self.is_stateless() {
            return Err(McpError::other("subscriptions/listen needs a server on the stateless revision"));
        }
        let cancel = cancel.map_or_else(CancellationToken::new, |parent| parent.child_token());
        let (acknowledge, acknowledged) = oneshot::channel();
        let ended_by_server = Arc::new(AtomicBool::new(false));
        let (id_sender, id_receiver) = std::sync::mpsc::channel::<JsonRpcId>();
        let inner = self.inner.clone();
        let ended = ended_by_server.clone();
        let on_id = Box::new(move |id: &JsonRpcId| {
            let subscription = Subscription { acknowledge: Some(acknowledge), ended_by_server: ended };
            inner.shared().subscriptions.insert(id.clone(), subscription);
            let _ = id_sender.send(id.clone());
        });
        let client = self.clone();
        let params = json!({ "notifications": filter });
        // No timeout: a subscription stays open until one side ends it.
        let options =
            RequestOptions { cancel: Some(cancel.clone()), timeout: Some(Duration::ZERO), ..RequestOptions::default() };
        let token = cancel.clone();
        let request = tokio::spawn(async move {
            let extras = SendExtras { headers: Vec::new(), on_id: Some(on_id) };
            let result = client.request_internal("subscriptions/listen", Some(params), options, false, extras).await;
            if let Ok(id) = id_receiver.try_recv() {
                client.inner.shared().subscriptions.remove(&id);
            }
            // The server ends a subscription with a result or `notifications/cancelled`; the client by
            // cancelling it.
            match result {
                Ok(_) => Ok(()),
                Err(_) if ended_by_server.load(Ordering::SeqCst) || token.is_cancelled() => Ok(()),
                Err(error) => Err(error),
            }
        });
        let closed = async move { request.await.unwrap_or_else(|error| Err(McpError::other(error.to_string()))) }
            .boxed()
            .shared();
        tokio::select! {
            biased;
            notifications = acknowledged => match notifications {
                Ok(notifications) => Ok(McpSubscription { notifications, closed, cancel }),
                Err(_) => Err(closed.await.err().unwrap_or_else(ended_early)),
            },
            result = closed.clone() => Err(result.err().unwrap_or_else(ended_early)),
        }
    }
}

fn ended_early() -> McpError {
    McpError::other("MCP subscription ended before the server acknowledged it")
}
