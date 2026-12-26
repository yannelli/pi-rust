//! The auth provider for connections to an OAuth-protected MCP server: it sends the stored access token
//! and refreshes it, but never starts a browser flow. When the user has to sign in, it fails with
//! `OAuthError::AuthorizationRequired` and the application runs `start_mcp_sign_in`.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use futures::FutureExt;
use futures::future::{BoxFuture, Shared};
use url::Url;

use super::client_settings::{
    DEFAULT_REDIRECT_URL, McpClientMetadataDocuments, McpOAuthClientOptions, McpOAuthServerStore, McpOAuthSettings,
    create_oauth_client_provider, loopback_settings, registered_redirect_urls, timed_http,
};
use super::discovery::parse_www_authenticate;
use super::flow::{OAuthFlowOptions, OAuthFlowResult, authorize_mcp};
use super::provider::McpOAuthState;
use super::types::OAuthChallenge;
use crate::auth::{AuthProvider, UnauthorizedContext};
use crate::error::{McpError, OAuthError};

/// Access tokens this close to expiry are refreshed before they are sent.
const REFRESH_SKEW_MS: i64 = 30_000;

pub type SettingsFn = Arc<dyn Fn() -> Result<McpOAuthSettings, String> + Send + Sync>;
pub type ChallengeFn = Arc<dyn Fn(OAuthChallenge) + Send + Sync>;
type SharedRefresh = Shared<BoxFuture<'static, Result<(), OAuthError>>>;

pub struct McpAuthProviderOptions {
    pub server_url: Url,
    pub store: Arc<dyn McpOAuthServerStore>,
    /// Called only when a refresh is needed, so a secret that fails to resolve fails just the refresh.
    pub settings: SettingsFn,
    /// Receives the server's `WWW-Authenticate` challenge, so sign-in can use its resource metadata URL and scope.
    pub on_challenge: ChallengeFn,
    /// `client_name` for dynamic client registration unless the settings name another: the application.
    pub client_name: String,
    /// `None`: dynamic client registration only.
    pub client_metadata_documents: Option<McpClientMetadataDocuments>,
    /// A redirect URI the application signs in with, such as its https callback route. Refreshing tokens
    /// from a sign-in with a Client ID Metadata Document needs a redirect URI the documents list; a
    /// refresh never redirects, so any listed one works. Default: the loopback redirect URI of the settings.
    pub redirect_url: Option<String>,
    /// The client a refresh before the token expires goes through. A refresh after a 401 uses the transport's.
    pub client: reqwest::Client,
}

/// What a refresh needs of the provider's options.
struct RefreshClient {
    server_url: Url,
    store: Arc<dyn McpOAuthServerStore>,
    settings: SettingsFn,
    client_name: String,
    client_metadata_documents: Option<McpClientMetadataDocuments>,
    redirect_url: Option<String>,
}

/// Auth provider for MCP connections: sends the stored access token and refreshes it when it is about
/// to expire or after a 401. Fails with `OAuthError::AuthorizationRequired` when the user has to sign in,
/// including when the server asks for more scope (`insufficient_scope`).
///
/// Many servers rotate refresh tokens, so two refreshes with the same refresh token lose the grant.
/// Requests in this process share one refresh, and other processes are kept out by the store's
/// refresh lock, held from reading the tokens to saving new ones. Tokens that changed meanwhile
/// (another process refreshed them, or the user signed in) are used without refreshing.
pub struct McpAuthProvider {
    refresh: Arc<RefreshClient>,
    on_challenge: ChallengeFn,
    client: reqwest::Client,
    refreshing: Mutex<Option<SharedRefresh>>,
}

pub fn create_mcp_auth_provider(options: McpAuthProviderOptions) -> McpAuthProvider {
    let refresh = RefreshClient {
        server_url: options.server_url,
        store: options.store,
        settings: options.settings,
        client_name: options.client_name,
        client_metadata_documents: options.client_metadata_documents,
        redirect_url: options.redirect_url,
    };
    McpAuthProvider {
        refresh: Arc::new(refresh),
        on_challenge: options.on_challenge,
        client: options.client,
        refreshing: Mutex::new(None),
    }
}

impl McpAuthProvider {
    fn current(&self) -> Option<SharedRefresh> {
        self.refreshing.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    /// Resolves when no refresh is running, so shutdown does not drop rotated tokens before they are saved.
    pub async fn settled(&self) {
        if let Some(refresh) = self.current() {
            let _ = refresh.await;
        }
    }

    /// Replace `stale_token`, the access token that expired or was rejected.
    async fn refresh(
        &self,
        stale_token: Option<String>,
        client: reqwest::Client,
        challenge: Option<OAuthChallenge>,
    ) -> Result<(), OAuthError> {
        let refresh = {
            let mut refreshing = self.refreshing.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            refreshing
                .get_or_insert_with(|| {
                    let work = refresh_tokens(self.refresh.clone(), stale_token, client, challenge);
                    // Not cancellable: a refresh the server answered may have rotated the refresh token.
                    let task = tokio::spawn(work);
                    async move { task.await.unwrap_or_else(|error| Err(OAuthError::other(error.to_string()))) }
                        .boxed()
                        .shared()
                })
                .clone()
        };
        let result = refresh.clone().await;
        let mut refreshing = self.refreshing.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if refreshing.as_ref().is_some_and(|current| current.ptr_eq(&refresh)) {
            *refreshing = None;
        }
        result
    }
}

async fn refresh_tokens(
    refresh: Arc<RefreshClient>,
    stale_token: Option<String>,
    client: reqwest::Client,
    challenge: Option<OAuthChallenge>,
) -> Result<(), OAuthError> {
    let store = &refresh.store;
    let _lock = store.refresh_lock().await?;
    let state = store.load().await?.unwrap_or_default();
    let tokens = state.tokens.as_ref();
    if tokens.map(|tokens| tokens.access_token.clone()) != stale_token {
        return Ok(());
    }
    if tokens.and_then(|tokens| tokens.refresh_token.as_ref()).is_none() {
        return Err(OAuthError::AuthorizationRequired);
    }
    let options = McpOAuthClientOptions {
        server_url: refresh.server_url.clone(),
        store: store.clone(),
        settings: (refresh.settings)().map_err(OAuthError::Other)?,
        client_name: refresh.client_name.clone(),
        client_metadata_documents: refresh.client_metadata_documents.clone(),
    };
    let redirect_url = refresh.redirect_url.as_deref();
    match refresh_stored_tokens(&options, &state, client, challenge.as_ref(), redirect_url).await? {
        OAuthFlowResult::Redirect => Err(OAuthError::AuthorizationRequired),
        OAuthFlowResult::Authorized => Ok(()),
    }
}

/// Refresh the tokens of `state` with the stored client (or the document it signed in with), or report
/// `Redirect` when that is not possible. `redirect_url` is a redirect URI the application signs in with,
/// tried before the loopback ones of the settings and the stored client. Never registers a client or
/// prepares an authorization request, so a pending sign-in stays usable. Call while holding the store's
/// refresh lock. Not cancellable: a refresh the server answered may have rotated the refresh token, so its
/// answer must be saved.
pub(crate) async fn refresh_stored_tokens(
    options: &McpOAuthClientOptions,
    state: &McpOAuthState,
    client: reqwest::Client,
    challenge: Option<&OAuthChallenge>,
    redirect_url: Option<&str>,
) -> Result<OAuthFlowResult, OAuthError> {
    // Refreshing never redirects the user; the redirect URI only decides whether tokens without a stored
    // client can be refreshed with a Client ID Metadata Document, so any URI the documents list works.
    let candidates = [
        redirect_url.map(str::to_string),
        loopback_settings(&options.settings).fixed_redirect_url,
        registered_redirect_urls(state.client_information.as_ref()).into_iter().next(),
    ];
    let documents = options.client_metadata_documents.as_ref();
    let redirect_url = candidates
        .into_iter()
        .flatten()
        .find(|url| documents.is_some_and(|documents| (documents.lists_redirect_url)(url)))
        .unwrap_or_else(|| DEFAULT_REDIRECT_URL.into());
    let provider = create_oauth_client_provider(options, redirect_url, Arc::new(|_| {}));
    let mut flow = OAuthFlowOptions::new(options.server_url.clone(), timed_http(client));
    flow.resource_metadata_url = challenge.and_then(|challenge| challenge.resource_metadata_url.clone());
    flow.authorization_server_metadata_url = options.settings.auth_server_metadata_url.clone();
    flow.refresh_only = true;
    authorize_mcp(&provider, &flow).await
}

#[async_trait]
impl AuthProvider for McpAuthProvider {
    async fn token(&self) -> Result<Option<String>, McpError> {
        self.settled().await;
        let store = &self.refresh.store;
        let state = store.load().await?.unwrap_or_default();
        let token = state.tokens.as_ref().map(|tokens| tokens.access_token.clone());
        let expired = state.tokens_expire_at.is_some_and(|expires| expires - REFRESH_SKEW_MS <= pi_ai::now_ms());
        let refreshable = state.tokens.as_ref().is_some_and(|tokens| tokens.refresh_token.is_some());
        if !expired || !refreshable {
            return Ok(token);
        }
        // Failures fall through: the request goes out with the old token and a 401 decides.
        let _ = self.refresh(token, self.client.clone(), None).await;
        Ok(store.load().await?.and_then(|state| state.tokens).map(|tokens| tokens.access_token))
    }

    async fn on_unauthorized(&self, context: UnauthorizedContext) -> Result<bool, McpError> {
        let challenge = parse_www_authenticate(context.www_authenticate());
        (self.on_challenge)(challenge.clone());
        // A refresh keeps the granted scope, so more scope needs a new sign-in.
        if challenge.error.as_deref() == Some("insufficient_scope") {
            return Err(OAuthError::AuthorizationRequired.into());
        }
        self.refresh(context.token, context.client, Some(challenge)).await?;
        Ok(true)
    }
}
