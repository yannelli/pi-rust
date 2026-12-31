//! The OAuth client that sign-in and refreshes use for one MCP server: its settings, how it identifies
//! itself (a pre-registered client, a Client ID Metadata Document, or dynamic client registration), and
//! the `McpOAuthProvider` built from them.

use std::any::Any;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use url::Url;

use super::flow::ClientMetadataDocument;
use super::http::OAuthHttp;
use super::pkce::{base64_url, sha256};
use super::provider::{ClientMetadataDocumentFn, McpOAuthProvider, McpOAuthProviderOptions, McpOAuthStateStore};
use super::types::{AuthorizationServerMetadata, OAuthClientInformation, OAuthClientMetadata};
use crate::error::OAuthError;

/// Client settings of one MCP server, usually from the application's configuration.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct McpOAuthSettings {
    /// Pre-registered client id. Without it, sign-in uses a Client ID Metadata Document or registers a client.
    pub client_id: Option<String>,
    /// Already resolved.
    pub client_secret: Option<String>,
    /// Port of the loopback callback server, for clients registered with a fixed redirect URI. Without
    /// `callback_url`, the redirect URI is `http://127.0.0.1:<port>/callback`. Only
    /// `listen_for_loopback_sign_in` and the redirect URI of refreshes use it; `start_mcp_sign_in` and
    /// `complete_mcp_sign_in` take theirs from the caller.
    pub callback_port: Option<u16>,
    /// Loopback redirect URI registered for `client_id`, for example `http://localhost:8080/oauth/callback`.
    /// Without a port, the callback server listens on `callback_port` or a free port, which is added to the
    /// URI (RFC 8252). Default: `http://127.0.0.1/callback`. Like `callback_port`, only
    /// `listen_for_loopback_sign_in` and refreshes use it.
    pub callback_url: Option<String>,
    /// Scopes to request, separated by spaces. Default: the scopes the server advertises.
    pub scope: Option<String>,
    /// `client_name` for dynamic client registration. Default: the application's `client_name`.
    pub client_name: Option<String>,
    /// How to identify without `client_id`. `auto` (default): a Client ID Metadata Document when the
    /// authorization server supports them for public clients and the documents list the redirect URI,
    /// otherwise dynamic client registration; with `client_name`, always dynamic client registration.
    /// `cimd`: always the document, and sign-in fails without support. `dcr`: always dynamic client
    /// registration.
    pub client_registration: Option<String>,
    /// Authorization server metadata document to use instead of discovery through the server, for servers
    /// that advertise a wrong authorization server or none. It is trusted as configured.
    pub auth_server_metadata_url: Option<Url>,
}

/// The Client ID Metadata Documents an application publishes: `<base_url>/client.json`, and for each MCP
/// server `<base_url>/<callback ID>/client.json`, whose redirect URIs carry the path `<path>/<callback ID>`.
#[derive(Clone)]
pub struct McpClientMetadataDocuments {
    /// For example `https://pi.dev/oauth`.
    pub base_url: String,
    /// Whether the documents list a redirect URI. Loopback redirect URIs match on any port (RFC 8252).
    pub lists_redirect_url: Arc<dyn Fn(&str) -> bool + Send + Sync>,
}

/// A held refresh lock, released when dropped.
pub struct RefreshLock {
    _guard: Box<dyn Any + Send + Sync>,
}

impl RefreshLock {
    /// A lock held as long as `guard` lives.
    pub fn new(guard: impl Any + Send + Sync) -> Self {
        Self { _guard: Box::new(guard) }
    }
}

/// State store of one MCP server, with a lock that keeps other processes from refreshing at the same time.
#[async_trait]
pub trait McpOAuthServerStore: McpOAuthStateStore {
    /// Wait until no other process refreshes the server's tokens, and keep them out until the returned lock
    /// is dropped. Not reentrant: `start_mcp_sign_in` and `McpAuthProvider` take it themselves, so never
    /// call them while holding it. Fail with `OAuthError::RefreshLockBusy` when another process holds the
    /// lock for the whole wait: `start_mcp_sign_in` then goes to the browser step. Any other error fails
    /// the sign-in or refresh.
    async fn refresh_lock(&self) -> Result<RefreshLock, OAuthError>;
}

/// The OAuth client of one MCP server: where its state lives, its settings, and the application's identity.
#[derive(Clone)]
pub struct McpOAuthClientOptions {
    pub server_url: Url,
    pub store: Arc<dyn McpOAuthServerStore>,
    pub settings: McpOAuthSettings,
    /// `client_name` for dynamic client registration unless `settings.client_name` names another: the application.
    pub client_name: String,
    /// `None`: dynamic client registration only.
    pub client_metadata_documents: Option<McpClientMetadataDocuments>,
}

/// An `McpOAuthProvider` for the client, redirecting to `redirect_url` or the document's variant of it.
pub fn create_oauth_client_provider(
    options: &McpOAuthClientOptions,
    redirect_url: String,
    on_redirect: Arc<dyn Fn(&Url) + Send + Sync>,
) -> McpOAuthProvider {
    let settings = &options.settings;
    let documents = options.client_metadata_documents.clone();
    let document = offers_client_metadata_document(settings, documents.as_ref(), &redirect_url).then(|| {
        let (server_url, redirect_url, cimd) =
            (options.server_url.clone(), redirect_url.clone(), settings.client_registration.as_deref() == Some("cimd"));
        Arc::new(move |metadata: Option<&AuthorizationServerMetadata>| {
            let Some(documents) = documents.as_ref().filter(|documents| (documents.lists_redirect_url)(&redirect_url))
            else {
                return Err(OAuthError::other(format!(
                    "oauth.clientRegistration \"cimd\" needs Client ID Metadata Documents that list the redirect URI {redirect_url}"
                )));
            };
            let document = client_metadata_document(&server_url, &redirect_url, metadata, &documents.base_url)?;
            if document.is_none() && cimd {
                return Err(OAuthError::other(
                    "The authorization server does not support Client ID Metadata Documents for public clients; remove oauth.clientRegistration \"cimd\"",
                ));
            }
            Ok(document)
        }) as ClientMetadataDocumentFn
    });
    let client_name = settings.client_name.clone().unwrap_or_else(|| options.client_name.clone());
    McpOAuthProvider::new(McpOAuthProviderOptions {
        server_url: options.server_url.clone(),
        redirect_url,
        client_metadata: OAuthClientMetadata { client_name: Some(client_name), ..OAuthClientMetadata::default() },
        client_metadata_document: document,
        client_id: settings.client_id.clone(),
        client_secret: settings.client_secret.clone(),
        store: options.store.clone(),
        on_redirect,
    })
}

impl McpOAuthSettings {
    /// The pre-registered client ID, if one is set. An empty one counts as unset, like upstream.
    pub fn configured_client_id(&self) -> Option<&str> {
        self.client_id.as_deref().filter(|id| !id.is_empty())
    }
}

/// Whether the client may identify with a Client ID Metadata Document instead of registering. A set
/// client ID is used as is. Without one, `auto` registers when the user set a client name or the
/// documents do not list the redirect URI. An empty name counts as unset, like upstream.
pub fn offers_client_metadata_document(
    settings: &McpOAuthSettings,
    documents: Option<&McpClientMetadataDocuments>,
    redirect_url: &str,
) -> bool {
    match settings.client_registration.as_deref().unwrap_or("auto") {
        "auto" => {
            settings.configured_client_id().is_none()
                && settings.client_name.as_deref().is_none_or(str::is_empty)
                && documents.is_some_and(|documents| (documents.lists_redirect_url)(redirect_url))
        }
        registration => registration == "cimd",
    }
}

/// The Client ID Metadata Document to use, chosen like Codex chooses its own, or `None` when the
/// authorization server does not support documents for public clients. Without the `iss` parameter in
/// authorization responses (RFC 9207), the redirect URI and the document are specific to the MCP server,
/// so a response cannot be mixed up with one from another authorization server (RFC 9700 section 4.4.2.2).
fn client_metadata_document(
    server_url: &Url,
    redirect_url: &str,
    metadata: Option<&AuthorizationServerMetadata>,
    base_url: &str,
) -> Result<Option<ClientMetadataDocument>, OAuthError> {
    let supported = metadata.filter(|metadata| {
        metadata.client_id_metadata_document_supported == Some(true)
            && metadata.token_endpoint_auth_methods_supported.iter().flatten().any(|method| method == "none")
    });
    let Some(metadata) = supported else { return Ok(None) };
    if metadata.authorization_response_iss_parameter_supported == Some(true) {
        let url = format!("{base_url}/client.json");
        return Ok(Some(ClientMetadataDocument { url, redirect_url: redirect_url.into() }));
    }
    let mut redirect = Url::parse(redirect_url).map_err(|_| OAuthError::other("Invalid redirect URL"))?;
    redirect.set_path(&server_specific_path(redirect.path(), server_url));
    let url = format!("{base_url}/{}/client.json", callback_id(server_url));
    Ok(Some(ClientMetadataDocument { url, redirect_url: redirect.to_string() }))
}

/// The path of the redirect URI of a server-specific Client ID Metadata Document: `<path>/<callback ID>`.
pub fn server_specific_path(path: &str, server_url: &Url) -> String {
    format!("{}/{}", path.strip_suffix('/').unwrap_or(path), callback_id(server_url))
}

/// 12 characters identifying an MCP server URL in callback paths, computed like Codex does.
pub fn callback_id(server_url: &Url) -> String {
    let mut url = server_url.clone();
    url.set_fragment(None);
    base64_url(&sha256(url.as_str().as_bytes())[..9])
}

/// Redirect URIs a stored client was registered with.
pub fn registered_redirect_urls(client: Option<&OAuthClientInformation>) -> Vec<String> {
    client.and_then(|client| client.redirect_uris.clone()).unwrap_or_default()
}

/// Bounds each request to the authorization server, so an unresponsive one cannot hold the refresh lock,
/// delay shutdown, or keep a sign-in waiting for long.
pub(crate) const OAUTH_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// `client` with `OAUTH_REQUEST_TIMEOUT` per request.
pub(crate) fn timed_http(client: reqwest::Client) -> OAuthHttp {
    OAuthHttp::new(client).with_timeout(OAUTH_REQUEST_TIMEOUT)
}

const CALLBACK_HOST: &str = "127.0.0.1";
const CALLBACK_PATH: &str = "/callback";

/// Redirect URI when the settings name none and no client is stored.
pub const DEFAULT_REDIRECT_URL: &str = "http://127.0.0.1/callback";

/// Where the loopback callback server listens and the redirect URI it serves, from `callback_url` and
/// `callback_port`.
pub struct LoopbackSettings {
    /// The redirect URI, without the port unless one is configured.
    pub url: String,
    /// Address to listen on.
    pub host: String,
    /// Host name in the redirect URI.
    pub redirect_host: String,
    pub port: Option<u16>,
    pub path: String,
    /// The exact redirect URI, when the port is fixed.
    pub fixed_redirect_url: Option<String>,
}

/// The loopback callback settings of `settings`.
pub fn loopback_settings(settings: &McpOAuthSettings) -> LoopbackSettings {
    let configured = settings.callback_url.clone().unwrap_or_else(|| DEFAULT_REDIRECT_URL.into());
    let mut url = Url::parse(&configured)
        .unwrap_or_else(|_| Url::parse(&format!("http://{CALLBACK_HOST}{CALLBACK_PATH}")).expect("valid URL"));
    let address = url.host_str().unwrap_or(CALLBACK_HOST).trim_start_matches('[').trim_end_matches(']').to_string();
    let port = url.port().or(settings.callback_port);
    // A configured URI with a port is sent exactly as written, since servers compare it as a string.
    let fixed_redirect_url = match (url.port(), port) {
        (Some(_), _) => settings.callback_url.clone(),
        (None, Some(port)) => {
            let _ = url.set_port(Some(port));
            Some(url.to_string())
        }
        (None, None) => None,
    };
    LoopbackSettings {
        url: configured,
        // `localhost` is served on 127.0.0.1; browsers fall back to it when ::1 refuses.
        host: if address == "localhost" { CALLBACK_HOST.into() } else { address.clone() },
        redirect_host: address,
        port,
        path: url.path().to_string(),
        fixed_redirect_url,
    }
}
