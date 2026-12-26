//! Sign-in to OAuth MCP servers: pi's side of pi-mcp's sign-in (its client identity, Client ID Metadata
//! Documents, and browser page) against a loopback callback or a pasted redirect URL.

use std::sync::Arc;

use async_trait::async_trait;
use futures::FutureExt;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::error::OAuthError;
use crate::oauth::{
    CallbackPage, CallbackServerFactory, McpClientMetadataDocuments, McpLoopbackOptions, McpOAuthClientOptions,
    McpOAuthServerStore, McpOAuthSettings, McpSignInOptions, McpSignInStart, OAuthChallenge, complete_mcp_sign_in,
    listen_for_loopback_sign_in, start_mcp_sign_in, wait_for_loopback_sign_in,
};

/// The CLI name, `pi` unless the build sets `PI_CONFIG_NAME`, as the coding agent's brand does.
pub const APP_NAME: &str = match option_env!("PI_CONFIG_NAME") {
    Some(name) => name,
    None => "pi",
};

/// Whether pi's documents list a redirect URI: `/callback` on loopback, other than `[::1]`.
fn is_client_metadata_document_callback(redirect_url: &str) -> bool {
    Url::parse(redirect_url).is_ok_and(|url| url.host_str() != Some("[::1]") && url.path() == "/callback")
}

/// pi's Client ID Metadata Documents on pi.dev: `client.json` and `<callback ID>/client.json`.
pub(crate) fn pi_client_metadata_documents() -> McpClientMetadataDocuments {
    McpClientMetadataDocuments {
        base_url: "https://pi.dev/oauth".into(),
        lists_redirect_url: Arc::new(is_client_metadata_document_callback),
    }
}

/// `settings` for pi-mcp. pi registers dynamically unless a server's config asks for `cimd`, so `auto`
/// becomes `dcr`; that also keeps a rebranded build from showing up as pi with pi's documents.
pub(crate) fn pi_settings(settings: &McpOAuthSettings) -> McpOAuthSettings {
    let auto = settings.client_registration.as_deref().is_none_or(|registration| registration == "auto");
    if auto {
        McpOAuthSettings { client_registration: Some("dcr".into()), ..settings.clone() }
    } else {
        settings.clone()
    }
}

#[async_trait]
pub trait McpSignInPrompt: Send + Sync {
    /// Show the authorization URL for signing in to `server` and open it in a browser.
    fn show_authorization_url(&self, server: &str, url: &Url);
    /// Ask for the redirect URL from the browser address bar, for when the browser cannot reach the
    /// callback (for example over SSH). Cancelled once the callback arrives. `None` or "" cancels.
    async fn prompt_for_redirect_url(&self, server: &str, cancel: CancellationToken) -> Option<String>;
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The browser page after the redirect.
pub fn sign_in_page(page: &CallbackPage) -> String {
    let (title, body) = match page {
        CallbackPage::Ok => ("Signed in", "Signed in to the MCP server. You may now close this page.".to_string()),
        CallbackPage::Failed { message, details } => {
            let details =
                details.as_deref().map(|details| format!("<pre>{}</pre>", escape_html(details))).unwrap_or_default();
            ("Sign-in failed", format!("{}{details}", escape_html(message)))
        }
    };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{title}</title></head><body><h1>{title}</h1><p>{body}</p></body></html>"
    )
}

pub struct SignInOptions {
    /// Name of the server in `mcp.json`, passed to the prompt.
    pub server_name: String,
    pub server_url: Url,
    pub store: Arc<dyn McpOAuthServerStore>,
    pub settings: McpOAuthSettings,
    pub challenge: Option<OAuthChallenge>,
    pub prompt: Arc<dyn McpSignInPrompt>,
    /// Stops the sign-in at any step with `OAuthError::Cancelled`.
    pub cancel: CancellationToken,
    pub callback_factory: Arc<dyn CallbackServerFactory>,
    pub client: reqwest::Client,
}

/// Sign in to an MCP server. Uses the stored refresh token when possible; otherwise runs the browser
/// authorization code flow against a loopback callback or a pasted redirect URL. Tokens are saved to
/// `store`. Cancelling stops the sign-in at any step with `OAuthError::Cancelled`; requests to the
/// authorization server are also time-limited.
pub async fn sign_in_mcp_server(options: SignInOptions) -> Result<(), OAuthError> {
    if options.cancel.is_cancelled() {
        return Err(OAuthError::Cancelled);
    }
    let settings = pi_settings(&options.settings);
    let documents = pi_client_metadata_documents();
    let loopback = listen_for_loopback_sign_in(McpLoopbackOptions {
        server_url: options.server_url.clone(),
        store: options.store.clone(),
        settings: settings.clone(),
        client_metadata_documents: Some(documents.clone()),
        render_page: Some(Arc::new(sign_in_page)),
        callback_factory: Some(options.callback_factory.clone()),
    })
    .await?;
    let sign_in = McpSignInOptions {
        oauth: McpOAuthClientOptions {
            server_url: options.server_url.clone(),
            store: options.store.clone(),
            settings,
            client_name: APP_NAME.into(),
            client_metadata_documents: Some(documents),
        },
        redirect_url: loopback.redirect_url.clone(),
        challenge: options.challenge.clone(),
        cancel: options.cancel.clone(),
        client: options.client.clone(),
    };
    let result = async {
        let authorization = match start_mcp_sign_in(&sign_in).await? {
            McpSignInStart::Authorized => return Ok(()),
            McpSignInStart::Redirect(authorization) => authorization,
        };
        let url = Url::parse(&authorization.authorization_url)
            .map_err(|_| OAuthError::other("Invalid OAuth authorization URL"))?;
        options.prompt.show_authorization_url(&options.server_name, &url);
        let (prompt, server) = (options.prompt.clone(), options.server_name.clone());
        let prompt_for_redirect_url = Box::new(move |cancel: CancellationToken| {
            async move { prompt.prompt_for_redirect_url(&server, cancel).await }.boxed()
        });
        let callback = loopback.callback.as_ref();
        let response =
            wait_for_loopback_sign_in(callback, &authorization, Some(prompt_for_redirect_url), &options.cancel).await?;
        complete_mcp_sign_in(&sign_in, &authorization, &response).await
    }
    .await;
    loopback.callback.close().await;
    result
}
