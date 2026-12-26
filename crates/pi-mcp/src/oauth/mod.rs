//! OAuth for MCP HTTP servers: discovery, registration, PKCE, code exchange, refresh, a loopback
//! callback server, sign-in in two halves, and the auth provider of connections.
//!
//! Ported from upstream pi's `packages/mcp/src/oauth`, which is adapted from the MCP TypeScript SDK
//! v1.29.0 (MIT). The SDK license is in `LICENSE-mcp-typescript-sdk` in this directory.

pub mod auth_provider;
pub mod callback;
pub mod client_settings;
pub mod discovery;
pub mod flow;
pub mod http;
pub mod loopback;
pub mod pkce;
pub mod provider;
pub mod requests;
pub mod sign_in;
pub mod types;

pub use auth_provider::{ChallengeFn, McpAuthProvider, McpAuthProviderOptions, SettingsFn, create_mcp_auth_provider};
pub use callback::{
    CallbackPage, CallbackServer, CallbackServerFactory, CallbackServerOptions, LoopbackCallbackFactory,
    LoopbackCallbackServer, OAuthCallback, RenderPage,
};
pub use client_settings::{
    McpClientMetadataDocuments, McpOAuthClientOptions, McpOAuthServerStore, McpOAuthSettings, RefreshLock,
};
pub use discovery::{
    authorization_server_discovery_urls, discover_authorization_server_metadata, discover_oauth_server_info,
    discover_protected_resource_metadata, parse_www_authenticate, resource_url_from_server_url, select_resource,
};
pub use flow::{
    ClientMetadataDocument, InvalidateKind, OAuthClientProvider, OAuthFlowOptions, OAuthFlowResult, authorize_mcp,
};
pub use http::OAuthHttp;
pub use loopback::{
    McpLoopbackCallback, McpLoopbackOptions, PromptForRedirectUrl, listen_for_loopback_sign_in,
    response_from_redirect_url, wait_for_loopback_sign_in,
};
pub use provider::{
    McpOAuthProvider, McpOAuthProviderOptions, McpOAuthState, McpOAuthStateStore, MemoryOAuthStateStore,
    OAuthProviderAuth,
};
pub use requests::{
    AuthorizationRequest, TokenRequest, exchange_authorization_code, refresh_authorization, register_client,
    secure_endpoint, start_authorization, step_up_scope,
};
pub use sign_in::{
    McpAuthorizationResponse, McpSignInOptions, McpSignInRedirect, McpSignInStart, complete_mcp_sign_in,
    start_mcp_sign_in,
};
pub use types::*;
