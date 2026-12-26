//! Auth of MCP connections. Connections never start a browser flow: they send the stored access
//! token and, after a 401, try the stored refresh token. Otherwise they fail with
//! `AuthorizationRequired`, and the user signs in (`sign_in_mcp_server`).

use std::sync::Arc;

use async_trait::async_trait;
use futures::future::BoxFuture;
use url::Url;

use super::signin::{APP_NAME, pi_client_metadata_documents, pi_settings};
use crate::auth::AuthProvider;
use crate::error::McpError;
pub use crate::oauth::{ChallengeFn, McpAuthProvider, SettingsFn};
use crate::oauth::{McpAuthProviderOptions, McpOAuthServerStore};

/// pi-mcp's `create_mcp_auth_provider` with pi's client identity.
pub fn create_mcp_auth_provider(
    server_url: Url,
    store: Arc<dyn McpOAuthServerStore>,
    settings: SettingsFn,
    on_challenge: ChallengeFn,
    client: reqwest::Client,
) -> McpAuthProvider {
    crate::oauth::create_mcp_auth_provider(McpAuthProviderOptions {
        server_url,
        store,
        settings: Arc::new(move || settings().map(|settings| pi_settings(&settings))),
        on_challenge,
        client_name: APP_NAME.into(),
        client_metadata_documents: Some(pi_client_metadata_documents()),
        redirect_url: None,
        client,
    })
}

pub type ProviderTokenFn = Arc<dyn Fn(String) -> BoxFuture<'static, Option<String>> + Send + Sync>;

/// Sends the current token of a pi provider (`auth.provider`), read on every request so the
/// provider's own refreshes apply. MCP keeps no copy.
pub struct ProviderTokenAuth {
    pub provider: String,
    pub token: Option<ProviderTokenFn>,
}

#[async_trait]
impl AuthProvider for ProviderTokenAuth {
    async fn token(&self) -> Result<Option<String>, McpError> {
        Ok(match &self.token {
            Some(token) => token(self.provider.clone()).await,
            None => None,
        })
    }
}
