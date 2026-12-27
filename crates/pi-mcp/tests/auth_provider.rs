//! The auth provider of OAuth connections, ported from `packages/mcp/test/auth-provider.test.ts`.

use crate::common;

use std::sync::Arc;

use common::authorization_server::{
    AuthorizationServer, AuthorizationServerOptions, authorize_in_browser, memory_store, start_authorization_server,
};
use futures::FutureExt;
use pi_mcp::oauth::{
    McpAuthProvider, McpAuthProviderOptions, McpAuthorizationResponse, McpClientMetadataDocuments,
    McpOAuthClientOptions, McpOAuthServerStore, McpOAuthSettings, McpSignInOptions, McpSignInRedirect, McpSignInStart,
    OAuthChallenge, OAuthClientInformation, complete_mcp_sign_in, create_mcp_auth_provider, start_mcp_sign_in,
};
use pi_mcp::{AuthProvider, McpError, OAuthError, UnauthorizedContext};
use reqwest::header::HeaderMap;
use tokio_util::sync::CancellationToken;
use url::Url;

const ROUTE: &str = "https://app.example/mcp/callback";
const LOOPBACK: &str = "http://127.0.0.1:1/callback";

fn sign_in_options(server: &AuthorizationServer, store: &Arc<dyn McpOAuthServerStore>) -> McpSignInOptions {
    McpSignInOptions {
        oauth: McpOAuthClientOptions {
            server_url: Url::parse(&server.server_url).unwrap(),
            store: store.clone(),
            settings: McpOAuthSettings::default(),
            client_name: "app".into(),
            client_metadata_documents: None,
        },
        redirect_url: ROUTE.into(),
        challenge: None,
        cancel: CancellationToken::new(),
        client: reqwest::Client::new(),
    }
}

async fn start_redirect(options: &McpSignInOptions) -> McpSignInRedirect {
    match start_mcp_sign_in(options).await.unwrap() {
        McpSignInStart::Redirect(authorization) => authorization,
        McpSignInStart::Authorized => panic!("Expected the browser step"),
    }
}

async fn browse(authorization: &McpSignInRedirect) -> McpAuthorizationResponse {
    let url = Url::parse(&authorize_in_browser(&authorization.authorization_url).await).unwrap();
    let param = |name: &str| url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned());
    McpAuthorizationResponse {
        code: param("code").unwrap_or_default(),
        state: param("state").unwrap_or_default(),
        iss: param("iss"),
    }
}

async fn sign_in(options: &McpSignInOptions) {
    let authorization = start_redirect(options).await;
    complete_mcp_sign_in(options, &authorization, &browse(&authorization).await).await.unwrap();
}

fn provider(
    server: &AuthorizationServer,
    store: &Arc<dyn McpOAuthServerStore>,
    documents: Option<McpClientMetadataDocuments>,
) -> McpAuthProvider {
    create_mcp_auth_provider(McpAuthProviderOptions {
        server_url: Url::parse(&server.server_url).unwrap(),
        store: store.clone(),
        settings: Arc::new(|| Ok(McpOAuthSettings::default())),
        on_challenge: Arc::new(|_| {}),
        client_name: "app".into(),
        client_metadata_documents: documents,
        redirect_url: None,
        client: reqwest::Client::new(),
    })
}

/// What a connection's request reports after its token was rejected.
fn unauthorized(server: &AuthorizationServer, token: &str) -> UnauthorizedContext {
    UnauthorizedContext {
        status: 401,
        headers: HeaderMap::new(),
        server_url: Url::parse(&server.server_url).unwrap(),
        client: reqwest::Client::new(),
        token: Some(token.into()),
    }
}

fn requires_sign_in(result: Result<bool, McpError>) -> bool {
    matches!(result, Err(McpError::OAuth(OAuthError::AuthorizationRequired)))
}

#[tokio::test]
async fn refreshes_a_rejected_token() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let store = memory_store();
    sign_in(&sign_in_options(&server, &store)).await;
    let provider = provider(&server, &store, None);

    assert!(provider.on_unauthorized(unauthorized(&server, "access-1")).await.unwrap());
    assert_eq!(provider.token().await.unwrap().as_deref(), Some("access-2"));
    assert_eq!(server.token_request(1, "client_id").as_deref(), Some("client-1"));
}

#[tokio::test]
async fn leaves_a_pending_sign_in_usable_when_the_refresh_fails() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let store = memory_store();
    let options = sign_in_options(&server, &store);
    sign_in(&options).await;
    // A step-up keeps the tokens while the user is in the browser.
    let step_up = McpSignInOptions { challenge: Some(more_scope()), ..options.clone() };
    let authorization = start_redirect(&step_up).await;
    let pending = store.load().await.unwrap().unwrap();

    server.revoke_refresh_tokens();
    let provider = provider(&server, &store, None);
    assert!(requires_sign_in(provider.on_unauthorized(unauthorized(&server, "access-1")).await));

    let state = store.load().await.unwrap().unwrap();
    assert_eq!(state.oauth_state, pending.oauth_state);
    assert_eq!(state.code_verifier, pending.code_verifier);
    assert_eq!(server.registrations().len(), 1);
    complete_mcp_sign_in(&step_up, &authorization, &browse(&authorization).await).await.unwrap();
    let token = store.load().await.unwrap().and_then(|state| state.tokens).map(|tokens| tokens.access_token);
    assert_eq!(token.as_deref(), Some("access-2"));
}

#[tokio::test]
async fn does_not_register_a_client_to_refresh() {
    let server = start_authorization_server(AuthorizationServerOptions { cimd: true, iss_parameter: true }).await;
    let store = memory_store();
    let mut options = McpSignInOptions { redirect_url: LOOPBACK.into(), ..sign_in_options(&server, &store) };
    options.oauth.client_metadata_documents = Some(McpClientMetadataDocuments {
        base_url: "https://app.example/oauth".into(),
        lists_redirect_url: Arc::new(|_| true),
    });
    sign_in(&options).await;
    assert_eq!(store.load().await.unwrap().unwrap().client_information, None);

    // Without the documents, the tokens have no client to refresh them with.
    let provider = provider(&server, &store, None);
    assert!(requires_sign_in(provider.on_unauthorized(unauthorized(&server, "access-1")).await));
    assert!(server.registrations().is_empty());
    assert_eq!(server.authorizations().len(), 1);
}

#[tokio::test]
async fn refreshes_the_tokens_of_a_document_that_lists_only_the_redirect_uri_passed() {
    for client_registration in ["auto", "cimd"] {
        let server = start_authorization_server(AuthorizationServerOptions { cimd: true, iss_parameter: true }).await;
        let store = memory_store();
        let documents = McpClientMetadataDocuments {
            base_url: "https://app.example/oauth".into(),
            lists_redirect_url: Arc::new(|redirect_url| redirect_url == ROUTE),
        };
        let settings =
            McpOAuthSettings { client_registration: Some(client_registration.into()), ..McpOAuthSettings::default() };
        let mut options = sign_in_options(&server, &store);
        options.oauth.settings = settings.clone();
        options.oauth.client_metadata_documents = Some(documents.clone());
        sign_in(&options).await;
        assert_eq!(store.load().await.unwrap().unwrap().client_information, None);

        let provider = create_mcp_auth_provider(McpAuthProviderOptions {
            server_url: Url::parse(&server.server_url).unwrap(),
            store: store.clone(),
            settings: Arc::new(move || Ok(settings.clone())),
            on_challenge: Arc::new(|_| {}),
            client_name: "app".into(),
            client_metadata_documents: Some(documents),
            redirect_url: Some(ROUTE.into()),
            client: reqwest::Client::new(),
        });
        let refreshed = provider.on_unauthorized(unauthorized(&server, "access-1")).await;
        assert!(refreshed.is_ok(), "{client_registration}: {refreshed:?}");
        assert_eq!(provider.token().await.unwrap().as_deref(), Some("access-2"));
        let client_id = server.token_request(1, "client_id");
        assert_eq!(client_id.as_deref(), Some("https://app.example/oauth/client.json"));
        assert_eq!(server.authorizations().len(), 1);
    }
}

fn more_scope() -> OAuthChallenge {
    OAuthChallenge { error: Some("insufficient_scope".into()), scope: Some("more".into()), ..OAuthChallenge::default() }
}

/// Signed in, with a step-up sign-in waiting for the browser, which keeps the tokens meanwhile.
struct PendingSignIn {
    server: AuthorizationServer,
    store: Arc<dyn McpOAuthServerStore>,
    pending: pi_mcp::oauth::McpOAuthState,
    provider: McpAuthProvider,
}

async fn pending_sign_in() -> PendingSignIn {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let store = memory_store();
    let options = sign_in_options(&server, &store);
    sign_in(&options).await;
    start_redirect(&McpSignInOptions { challenge: Some(more_scope()), ..options }).await;
    let pending = store.load().await.unwrap().unwrap();
    let provider = provider(&server, &store, None);
    PendingSignIn { server, store, pending, provider }
}

#[tokio::test]
async fn drops_a_rejected_client_and_its_tokens_but_keeps_the_pending_sign_in() {
    let PendingSignIn { server, store, pending, provider } = pending_sign_in().await;
    server.fail_next_refresh("invalid_client", None);
    assert!(requires_sign_in(provider.on_unauthorized(unauthorized(&server, "access-1")).await));
    let state = store.load().await.unwrap().unwrap();
    assert_eq!(state.oauth_state, pending.oauth_state);
    assert_eq!(state.code_verifier, pending.code_verifier);
    assert_eq!((state.client_information, state.tokens), (None, None));
    assert_eq!(server.registrations().len(), 1);
}

#[tokio::test]
async fn keeps_a_client_stored_while_the_rejected_refresh_ran() {
    let PendingSignIn { server, store, provider, .. } = pending_sign_in().await;
    // Another sign-in completes with a new client while the server rejects the old one.
    let saving = store.clone();
    let on_request = Box::new(move || {
        async move {
            if let Some(mut state) = saving.load().await.unwrap() {
                state.client_information = Some(OAuthClientInformation {
                    client_id: "client-new".into(),
                    redirect_uris: Some(vec![ROUTE.into()]),
                    ..OAuthClientInformation::default()
                });
                saving.save(state).await.unwrap();
            }
        }
        .boxed()
    });
    server.fail_next_refresh("invalid_client", Some(on_request));
    assert!(provider.on_unauthorized(unauthorized(&server, "access-1")).await.unwrap());
    let client = store.load().await.unwrap().unwrap().client_information.unwrap();
    assert_eq!(client.client_id, "client-new");
    let last = server.token_requests().last().and_then(|request| request.get("client_id").cloned());
    assert_eq!(last.as_deref(), Some("client-new"));
    assert_eq!(provider.token().await.unwrap().as_deref(), Some("access-2"));
}

#[tokio::test]
async fn keeps_the_tokens_and_the_pending_sign_in_after_a_server_error() {
    let PendingSignIn { server, store, pending, provider } = pending_sign_in().await;
    server.fail_next_refresh("server_error", None);
    assert!(requires_sign_in(provider.on_unauthorized(unauthorized(&server, "access-1")).await));
    let state = store.load().await.unwrap().unwrap();
    assert_eq!(state.oauth_state, pending.oauth_state);
    assert_eq!(state.code_verifier, pending.code_verifier);
    assert_eq!(state.tokens.unwrap().access_token, "access-1");
}

#[tokio::test]
async fn keeps_the_tokens_and_the_pending_sign_in_after_a_network_error() {
    let PendingSignIn { server, store, pending, provider } = pending_sign_in().await;
    // The token endpoint is unreachable. Token requests use pi's own client, so it moves to a
    // closed port, and every other request goes through a proxy that refuses connections.
    let mut saved = store.load().await.unwrap().unwrap();
    let metadata = saved.discovery.as_mut().and_then(|discovery| discovery.authorization_server_metadata.as_mut());
    metadata.unwrap().token_endpoint = "http://127.0.0.1:1/token".into();
    store.save(saved).await.unwrap();
    let offline = reqwest::Client::builder().proxy(reqwest::Proxy::all("http://127.0.0.1:1").unwrap()).build().unwrap();
    let context = UnauthorizedContext { client: offline, ..unauthorized(&server, "access-1") };
    assert!(requires_sign_in(provider.on_unauthorized(context).await));
    let state = store.load().await.unwrap().unwrap();
    assert_eq!(state.oauth_state, pending.oauth_state);
    assert_eq!(state.code_verifier, pending.code_verifier);
    assert_eq!(state.tokens.unwrap().access_token, "access-1");
}
