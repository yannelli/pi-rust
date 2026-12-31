//! Sign-in to an OAuth-protected MCP server, in two halves so an application can complete it in another
//! request with the same state store: `start_mcp_sign_in` refreshes the stored tokens when it can, or else
//! prepares the browser step and returns the authorization URL; `complete_mcp_sign_in` exchanges the
//! authorization code. The code arrives through a loopback callback server (`loopback.rs`), the
//! application's own https callback route, or a redirect URL the user pastes.

use std::future::Future;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use url::Url;

use super::auth_provider::refresh_stored_tokens;
use super::callback::OAuthCallback;
use super::client_settings::{
    McpOAuthClientOptions, create_oauth_client_provider, offers_client_metadata_document, registered_redirect_urls,
    timed_http,
};
use super::flow::{OAuthFlowOptions, OAuthFlowResult, authorize_mcp};
use super::provider::McpOAuthState;
use super::requests::step_up_scope;
use super::types::OAuthChallenge;
use crate::error::OAuthError;

/// Options of both halves of a sign-in. Pass the same values to `start_mcp_sign_in` and `complete_mcp_sign_in`.
#[derive(Clone)]
pub struct McpSignInOptions {
    /// The OAuth client: the server, its state store, its settings, and the application's identity.
    pub oauth: McpOAuthClientOptions,
    /// Redirect URI chosen by the caller: a loopback one (`listen_for_loopback_sign_in`) or an https callback
    /// route of the application. Pass the same one to both halves: the authorization request may use a
    /// variant specific to the MCP server (`McpSignInRedirect::redirect_url`), which the flow derives from it.
    pub redirect_url: String,
    /// The server's challenge that asked for the sign-in; its resource metadata URL and scope apply.
    pub challenge: Option<OAuthChallenge>,
    /// Cancelling stops the sign-in at once with `OAuthError::Cancelled`, also while `start_mcp_sign_in`
    /// waits for the store's refresh lock. A refresh already sent still completes and saves its tokens.
    pub cancel: CancellationToken,
    /// The client the requests of the sign-in go through.
    pub client: reqwest::Client,
}

/// The browser step of a sign-in, from `start_mcp_sign_in`. Plain data, so an application can persist it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSignInRedirect {
    /// Open in the user's browser.
    pub authorization_url: String,
    /// The redirect URI of the authorization request; the authorization response must arrive on it.
    pub redirect_url: String,
    /// The `state` parameter the authorization response must carry.
    pub state: String,
    /// The scope requested, if any. Saved with the tokens when the token response names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

/// Result of `start_mcp_sign_in`: signed in by refreshing the stored tokens, or the browser step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum McpSignInStart {
    Authorized,
    Redirect(McpSignInRedirect),
}

/// An authorization response: from a callback server, a callback route, or `response_from_redirect_url`.
pub type McpAuthorizationResponse = OAuthCallback;

/// First half of a sign-in. Without a step-up (`insufficient_scope`), it first tries to refresh the stored
/// tokens with the stored client, whatever `redirect_url` is (`Authorized`). The refresh takes the store's
/// refresh lock, so never call this while holding it; when another process holds the lock for the whole
/// wait (`OAuthError::RefreshLockBusy`), the refresh is skipped, and any other failure of the lock fails the
/// sign-in. Otherwise it prepares the browser step (`Redirect`): a fresh `state`, and a stored client that
/// cannot use `redirect_url` is dropped with its tokens. Requests to the authorization server are
/// time-limited.
pub async fn start_mcp_sign_in(options: &McpSignInOptions) -> Result<McpSignInStart, OAuthError> {
    if options.cancel.is_cancelled() {
        return Err(OAuthError::Cancelled);
    }
    // A refresh keeps the granted scope; a server asking for more needs the browser step.
    let step_up =
        options.challenge.as_ref().and_then(|challenge| challenge.error.as_deref()) == Some("insufficient_scope");
    if !step_up && refresh_before_sign_in(options).await? == OAuthFlowResult::Authorized {
        return Ok(McpSignInStart::Authorized);
    }
    cancellable(&options.cancel, start_browser_step(options, step_up)).await.map(McpSignInStart::Redirect)
}

/// Refresh the stored tokens, unless `cimd` is to replace a registered client. The refresh uses
/// `redirect_url` when the tokens came from a Client ID Metadata Document whose documents list it.
async fn refresh_before_sign_in(options: &McpSignInOptions) -> Result<OAuthFlowResult, OAuthError> {
    let refreshed = tokio::spawn(refresh_under_lock(options.clone()));
    // On cancellation, `refreshed` keeps running: a refresh the server answered must save its tokens.
    let result = tokio::select! {
        result = refreshed => result.unwrap_or_else(|error| Err(OAuthError::other(error.to_string()))),
        _ = options.cancel.cancelled() => return Err(OAuthError::Cancelled),
    };
    match result {
        // Another process is refreshing and took too long. The user signs in instead.
        Err(OAuthError::RefreshLockBusy) => Ok(OAuthFlowResult::Redirect),
        result => result,
    }
}

async fn refresh_under_lock(options: McpSignInOptions) -> Result<OAuthFlowResult, OAuthError> {
    let McpOAuthClientOptions { store, settings, .. } = &options.oauth;
    let _lock = store.refresh_lock().await?;
    // The lock may arrive after the sign-in was cancelled: return at once, so it is released.
    if options.cancel.is_cancelled() {
        return Ok(OAuthFlowResult::Redirect);
    }
    let state = store.load().await?;
    let Some(state) = state.filter(|state| state.tokens.as_ref().is_some_and(|tokens| tokens.refresh_token.is_some()))
    else {
        return Ok(OAuthFlowResult::Redirect);
    };
    let cimd = settings.client_registration.as_deref() == Some("cimd");
    if cimd && state.client_information.is_some() && settings.configured_client_id().is_none() {
        return Ok(OAuthFlowResult::Redirect);
    }
    let (client, challenge) = (options.client.clone(), options.challenge.as_ref());
    refresh_stored_tokens(&options.oauth, &state, client, challenge, Some(&options.redirect_url)).await
}

async fn start_browser_step(options: &McpSignInOptions, step_up: bool) -> Result<McpSignInRedirect, OAuthError> {
    let McpOAuthClientOptions { store, settings, .. } = &options.oauth;
    let stored = store.load().await?;
    if let Some(stored) = &stored {
        store.save(state_for_sign_in(stored, options)).await?;
    }
    let authorization_url: Arc<Mutex<Option<Url>>> = Arc::default();
    let shown = authorization_url.clone();
    let on_redirect =
        Arc::new(move |url: &Url| *shown.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(url.clone()));
    let provider = create_oauth_client_provider(&options.oauth, options.redirect_url.clone(), on_redirect);
    // A server asking for more scope gets it on top of the configured scope and, since the challenge
    // may list only the missing scopes, on top of the scope granted so far.
    let challenged = options.challenge.as_ref().and_then(|challenge| challenge.scope.as_deref());
    let extra = if step_up {
        let granted =
            stored.as_ref().and_then(|state| state.tokens.as_ref()).and_then(|tokens| tokens.scope.as_deref());
        step_up_scope(granted, challenged)
    } else {
        challenged.map(str::to_string)
    };
    let mut flow = flow_options(options);
    flow.scope = merge_scopes(&[settings.scope.as_deref(), extra.as_deref()]);
    flow.skip_refresh = true;
    authorize_mcp(&provider, &flow).await?;
    let url = authorization_url.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
    let url = url.ok_or_else(|| OAuthError::other("OAuth flow did not produce an authorization URL"))?;
    let param = |name: &str| url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned());
    Ok(McpSignInRedirect {
        authorization_url: url.to_string(),
        // The flow picks the redirect URI, which may be specific to the MCP server.
        redirect_url: param("redirect_uri").unwrap_or_else(|| options.redirect_url.clone()),
        state: provider.oauth_state().await?,
        scope: param("scope").filter(|scope| !scope.is_empty()),
    })
}

/// The stored state for a browser step: without the last sign-in's `state`, and without a client that
/// cannot use `redirect_url`, along with its tokens.
fn state_for_sign_in(stored: &McpOAuthState, options: &McpSignInOptions) -> McpOAuthState {
    let McpOAuthClientOptions { settings, client_metadata_documents, .. } = &options.oauth;
    let redirect_url = &options.redirect_url;
    let mut next = stored.clone();
    next.oauth_state = None;
    // A registered client cannot use another redirect URI, and its tokens belong to it. `cimd` replaces a
    // registered client; `auto` keeps it. A Client ID Metadata Document is not stored, so tokens without
    // a stored client belong to the document.
    let keep_client = settings.configured_client_id().is_some()
        || match &stored.client_information {
            Some(client) => {
                settings.client_registration.as_deref() != Some("cimd")
                    && registered_redirect_urls(Some(client)).contains(redirect_url)
            }
            None => offers_client_metadata_document(settings, client_metadata_documents.as_ref(), redirect_url),
        };
    if !keep_client {
        next.client_information = None;
        next.tokens = None;
        next.tokens_expire_at = None;
    }
    next
}

/// Scopes of all lists, each once.
fn merge_scopes(scopes: &[Option<&str>]) -> Option<String> {
    let mut merged: Vec<&str> = Vec::new();
    for scope in scopes.iter().flatten().flat_map(|scope| scope.split_whitespace()) {
        if !merged.contains(&scope) {
            merged.push(scope);
        }
    }
    (!merged.is_empty()).then(|| merged.join(" "))
}

/// Second half of a sign-in: exchanges the authorization code of `response` and saves the tokens. Pass
/// the options given to `start_mcp_sign_in`, including its `redirect_url` (not `authorization.redirect_url`).
/// Fails when the response carries another `state`, when another sign-in started with the store since, or
/// when the exchange would use another redirect URI than the authorization request (the options changed).
/// A redirect URL the user pasted goes through `response_from_redirect_url` first, which checks its path.
pub async fn complete_mcp_sign_in(
    options: &McpSignInOptions,
    authorization: &McpSignInRedirect,
    response: &McpAuthorizationResponse,
) -> Result<(), OAuthError> {
    cancellable(&options.cancel, async {
        if response.state != authorization.state {
            return Err(OAuthError::other("The authorization response belongs to a different sign-in"));
        }
        // The stored PKCE verifier belongs to the latest sign-in; exchanging with it would fail with
        // `invalid_grant`, which discards the stored tokens.
        let stored = options.oauth.store.load().await?.and_then(|state| state.oauth_state);
        if stored.as_deref() != Some(authorization.state.as_str()) {
            return Err(OAuthError::other("Another sign-in to this MCP server started since; sign in again"));
        }
        let provider = create_oauth_client_provider(&options.oauth, options.redirect_url.clone(), Arc::new(|_| {}));
        let mut flow = flow_options(options);
        // Saved with the tokens when the token response names no scope, so it must be the requested one.
        flow.scope = authorization.scope.clone();
        flow.authorization_redirect_url = Some(authorization.redirect_url.clone());
        flow.authorization_code = Some(response.code.clone());
        flow.iss = response.iss.clone();
        authorize_mcp(&provider, &flow).await.map(|_| ())
    })
    .await
}

/// `authorize_mcp` options of a sign-in, without the scope.
fn flow_options(options: &McpSignInOptions) -> OAuthFlowOptions {
    let http = timed_http(options.client.clone()).with_cancel(options.cancel.clone());
    let mut flow = OAuthFlowOptions::new(options.oauth.server_url.clone(), http);
    flow.resource_metadata_url =
        options.challenge.as_ref().and_then(|challenge| challenge.resource_metadata_url.clone());
    flow.authorization_server_metadata_url = options.oauth.settings.auth_server_metadata_url.clone();
    flow
}

/// Run `work`, reporting a cancellation of `cancel` as `OAuthError::Cancelled`.
pub(crate) async fn cancellable<T>(
    cancel: &CancellationToken,
    work: impl Future<Output = Result<T, OAuthError>>,
) -> Result<T, OAuthError> {
    if cancel.is_cancelled() {
        return Err(OAuthError::Cancelled);
    }
    match work.await {
        // Cancelled requests fail with their own errors; report them as the cancellation they are.
        Err(_) if cancel.is_cancelled() => Err(OAuthError::Cancelled),
        result => result,
    }
}
