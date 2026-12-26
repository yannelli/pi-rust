//! How the authorization response of a sign-in reaches a local application: a loopback callback server
//! the browser redirects to, or a redirect URL the user pastes from the browser address bar.

use std::sync::Arc;

use futures::future::BoxFuture;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::callback::{
    CallbackServer, CallbackServerFactory, CallbackServerOptions, LoopbackCallbackFactory, RenderPage,
};
use super::client_settings::{
    McpClientMetadataDocuments, McpOAuthSettings, loopback_settings, offers_client_metadata_document,
    registered_redirect_urls, server_specific_path,
};
use super::provider::McpOAuthStateStore;
use super::sign_in::{McpAuthorizationResponse, McpSignInRedirect, cancellable};
use crate::error::OAuthError;

/// A loopback callback server and the redirect URI it serves.
pub struct McpLoopbackCallback {
    pub callback: Arc<dyn CallbackServer>,
    /// Pass to `start_mcp_sign_in` and `complete_mcp_sign_in`.
    pub redirect_url: String,
}

pub struct McpLoopbackOptions {
    pub server_url: Url,
    pub store: Arc<dyn McpOAuthStateStore>,
    pub settings: McpOAuthSettings,
    /// The sign-in's documents, so the callback server also serves the server-specific redirect URI.
    pub client_metadata_documents: Option<McpClientMetadataDocuments>,
    /// Renders the browser page after the redirect. Default: plain text.
    pub render_page: Option<RenderPage>,
    /// Starts the callback server. Default: `LoopbackCallbackFactory`.
    pub callback_factory: Option<Arc<dyn CallbackServerFactory>>,
}

/// Listen for the authorization response of a sign-in on loopback, where `settings` say: `callback_url`
/// and `callback_port`, else the port of the stored client's redirect URI (so that client stays valid) or
/// a free one. Close the callback server when the sign-in ends.
pub async fn listen_for_loopback_sign_in(options: McpLoopbackOptions) -> Result<McpLoopbackCallback, OAuthError> {
    let settings = &options.settings;
    let loopback = loopback_settings(settings);
    let stored = options.store.load().await?;
    let registered = registered_redirect_urls(stored.as_ref().and_then(|state| state.client_information.as_ref()));
    let registered_port = registered.first().and_then(|url| Url::parse(url).ok()).and_then(|url| url.port());
    let port = loopback.port.or(registered_port);
    let offers_document =
        offers_client_metadata_document(settings, options.client_metadata_documents.as_ref(), &loopback.url);
    let listen = CallbackServerOptions {
        host: loopback.host.clone(),
        redirect_host: Some(loopback.redirect_host.clone()),
        port: port.unwrap_or(0),
        path: loopback.path.clone(),
        // The redirect URI of a server-specific Client ID Metadata Document.
        extra_paths: if offers_document {
            vec![server_specific_path(&loopback.path, &options.server_url)]
        } else {
            Vec::new()
        },
        render_page: options.render_page.clone(),
        ..CallbackServerOptions::default()
    };
    let factory = options.callback_factory.unwrap_or_else(|| Arc::new(LoopbackCallbackFactory));
    let callback = match factory.listen(listen.clone()).await {
        // A configured port is required; the stored client's port is only preferred.
        Err(_) if loopback.port.is_none() && port.is_some() => {
            factory.listen(CallbackServerOptions { port: 0, ..listen }).await?
        }
        result => result?,
    };
    let redirect_url = loopback.fixed_redirect_url.clone().unwrap_or_else(|| callback.redirect_url());
    Ok(McpLoopbackCallback { callback, redirect_url })
}

/// Asks for the redirect URL from the browser address bar. Cancelled once the callback arrives or the
/// sign-in is cancelled. `None` or an empty string cancels the sign-in.
pub type PromptForRedirectUrl<'a> = Box<dyn FnOnce(CancellationToken) -> BoxFuture<'a, Option<String>> + Send + 'a>;

/// Wait for the authorization response on a loopback callback server, or for a redirect URL the user
/// pastes from the browser address bar (`prompt_for_redirect_url`, for when the browser cannot reach the
/// loopback callback, for example over SSH), whichever comes first. Cancelling `cancel` stops the wait
/// with `OAuthError::Cancelled`.
pub async fn wait_for_loopback_sign_in(
    callback: &dyn CallbackServer,
    authorization: &McpSignInRedirect,
    prompt_for_redirect_url: Option<PromptForRedirectUrl<'_>>,
    cancel: &CancellationToken,
) -> Result<McpAuthorizationResponse, OAuthError> {
    let redirect_url =
        Url::parse(&authorization.redirect_url).map_err(|_| OAuthError::other("Invalid redirect URI"))?;
    let prompt_cancel = cancel.child_token();
    let from_browser = callback.wait_for_callback(&authorization.state, Some(redirect_url.path()))?;
    let from_user = async {
        let Some(prompt) = prompt_for_redirect_url else {
            prompt_cancel.cancelled().await;
            return Err(OAuthError::Cancelled);
        };
        match prompt(prompt_cancel.clone()).await.filter(|input| !input.trim().is_empty()) {
            Some(input) => response_from_redirect_url(&input, authorization),
            None => Err(OAuthError::Cancelled),
        }
    };
    let result = cancellable(cancel, async {
        tokio::select! {
            response = from_browser => response,
            response = from_user => response,
            _ = cancel.cancelled() => Err(OAuthError::Cancelled),
        }
    })
    .await;
    // The losing side stops once the prompt is cancelled or the callback server closes.
    prompt_cancel.cancel();
    result
}

/// The authorization response in a redirect URL the user pasted from the browser address bar. Fails when
/// the URL is not on the sign-in's redirect URI, carries another `state`, or reports an error.
pub fn response_from_redirect_url(
    input: &str,
    authorization: &McpSignInRedirect,
) -> Result<McpAuthorizationResponse, OAuthError> {
    let url = Url::parse(input.trim())
        .map_err(|_| OAuthError::other("Expected the full redirect URL from the browser address bar"))?;
    let redirect_url =
        Url::parse(&authorization.redirect_url).map_err(|_| OAuthError::other("Invalid redirect URI"))?;
    // A server-specific redirect URI tells authorization servers apart, so it must match exactly.
    if url.origin() != redirect_url.origin() || url.path() != redirect_url.path() {
        return Err(OAuthError::other("The redirect URL does not match this sign-in's redirect URI"));
    }
    let param = |name: &str| url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned());
    if let Some(error) = param("error") {
        return Err(OAuthError::other(param("error_description").unwrap_or(error)));
    }
    let state = param("state").filter(|state| *state == authorization.state);
    let state = state.ok_or_else(|| OAuthError::other("The redirect URL belongs to a different sign-in"))?;
    let code = param("code").filter(|code| !code.is_empty());
    let code = code.ok_or_else(|| OAuthError::other("The redirect URL does not contain an authorization code"))?;
    Ok(McpAuthorizationResponse { code, state, iss: param("iss").filter(|iss| !iss.is_empty()) })
}
