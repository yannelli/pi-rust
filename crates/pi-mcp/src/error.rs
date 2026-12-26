//! Errors of the MCP client, its transports, and OAuth.

use serde_json::Value;

/// JSON-RPC error codes.
pub mod codes {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;
}

#[derive(Clone, Debug, thiserror::Error)]
pub enum McpError {
    /// A JSON-RPC error response, or an invalid message.
    #[error("{message}")]
    Rpc { code: i64, message: String, data: Option<Value> },
    #[error("{0}")]
    ConnectionClosed(String),
    #[error("MCP request timed out after {0}ms")]
    Timeout(u64),
    #[error("MCP request aborted")]
    Aborted,
    #[error("{message}")]
    Http { status: u16, message: String, body: String },
    /// HTTP 401.
    #[error("MCP server requires authentication")]
    AuthRequired { body: String, www_authenticate: Option<String> },
    /// HTTP 404 for an established session.
    #[error("MCP session expired")]
    SessionExpired { body: String },
    /// A request that never got an HTTP response, like a refused connection or a dropped body.
    #[error("{0}")]
    Network(String),
    #[error(transparent)]
    OAuth(#[from] OAuthError),
    /// `connect` failed after the server rejected `initialize`: `server/discover` on the same connection
    /// failed too. Some stdio servers that only speak the stateless revision exit after rejecting
    /// `initialize`, or refuse it on a process that saw `initialize`; a new process connected with
    /// `protocol: "2026-07-28"` may still work.
    #[error("{message}")]
    InitializeRejected { message: String, rejection: Box<McpError>, discover_error: Box<McpError> },
    #[error("{0}")]
    Other(String),
}

impl McpError {
    pub fn rpc(code: i64, message: impl Into<String>) -> Self {
        Self::Rpc { code, message: message.into(), data: None }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::rpc(codes::INVALID_REQUEST, message)
    }

    pub fn closed() -> Self {
        Self::ConnectionClosed("MCP connection closed".into())
    }

    pub fn other(message: impl Into<String>) -> Self {
        Self::Other(message.into())
    }

    /// HTTP status of HTTP errors.
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Http { status, .. } => Some(*status),
            Self::AuthRequired { .. } => Some(401),
            Self::SessionExpired { .. } => Some(404),
            _ => None,
        }
    }

    /// Response body of HTTP errors.
    pub fn body(&self) -> Option<&str> {
        match self {
            Self::Http { body, .. } | Self::AuthRequired { body, .. } | Self::SessionExpired { body } => Some(body),
            _ => None,
        }
    }

    pub fn is_method_not_found(&self) -> bool {
        matches!(self, Self::Rpc { code, .. } if *code == codes::METHOD_NOT_FOUND)
    }

    /// Network failures and overloaded or restarting servers, worth another try.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Network(_) => true,
            Self::Http { status, .. } => *status == 408 || *status == 429 || (*status >= 500 && *status != 501),
            _ => false,
        }
    }

    pub(crate) fn from_reqwest(error: reqwest::Error) -> Self {
        Self::Network(network_message(&error))
    }
}

/// The message of a request error, with its causes.
pub(crate) fn network_message(error: &reqwest::Error) -> String {
    let mut message = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        let text = cause.to_string();
        if !message.contains(&text) {
            message.push_str(": ");
            message.push_str(&text);
        }
        source = cause.source();
    }
    message
}

fn format_issuer(issuer: &Option<String>) -> String {
    issuer.as_ref().map_or_else(|| "none".into(), |value| format!("{value:?}"))
}

#[derive(Clone, Debug, thiserror::Error)]
pub enum OAuthError {
    /// An OAuth error response (`error`, `error_description`, `error_uri`).
    #[error("{message}")]
    Server { code: String, message: String, error_uri: Option<String> },
    #[error("OAuth issuer mismatch: expected {}, received {}", format_issuer(expected), format_issuer(received))]
    IssuerMismatch { expected: Option<String>, received: Option<String> },
    #[error("Refusing to send OAuth credentials to non-HTTPS endpoint {0}")]
    InsecureEndpoint(String),
    #[error("OAuth dynamic client registration failed with status {status}: {body}")]
    Registration { status: u16, body: String },
    /// The user has to authorize in the browser.
    #[error("MCP OAuth authorization requires user interaction")]
    AuthorizationRequired,
    #[error("{0}")]
    Network(String),
    #[error("OAuth request aborted")]
    Aborted,
    /// The user cancelled the sign-in, or it did not finish in time.
    #[error("Sign-in cancelled")]
    Cancelled,
    /// From `McpOAuthServerStore::refresh_lock` when another process holds the refresh lock for the whole
    /// wait. `start_mcp_sign_in` then skips the refresh and goes to the browser step.
    #[error("Another process is refreshing the MCP server's tokens")]
    RefreshLockBusy,
    #[error("{0}")]
    Other(String),
}

impl OAuthError {
    pub fn other(message: impl Into<String>) -> Self {
        Self::Other(message.into())
    }

    pub fn server(code: impl Into<String>, message: impl Into<String>) -> Self {
        let code = code.into();
        let message = message.into();
        Self::Server { message: if message.is_empty() { code.clone() } else { message }, code, error_uri: None }
    }

    /// The OAuth error code of error responses.
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Server { code, .. } => Some(code),
            _ => None,
        }
    }

    pub(crate) fn from_reqwest(error: reqwest::Error) -> Self {
        Self::Network(network_message(&error))
    }
}
