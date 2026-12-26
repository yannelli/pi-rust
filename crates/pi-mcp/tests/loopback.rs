//! Loopback sign-in and pasted redirect URLs, ported from `packages/mcp/test/loopback.test.ts`.

use crate::common;

use std::sync::Arc;

use common::authorization_server::{
    AuthorizationServerOptions, authorize_in_browser, memory_store, start_authorization_server,
};
use futures::FutureExt;
use pi_mcp::OAuthError;
use pi_mcp::oauth::pkce::{base64_url, sha256};
use pi_mcp::oauth::{
    McpAuthorizationResponse, McpClientMetadataDocuments, McpLoopbackCallback, McpLoopbackOptions,
    McpOAuthClientOptions, McpOAuthServerStore, McpOAuthSettings, McpSignInOptions, McpSignInRedirect, McpSignInStart,
    PromptForRedirectUrl, complete_mcp_sign_in, listen_for_loopback_sign_in, response_from_redirect_url,
    start_mcp_sign_in, wait_for_loopback_sign_in,
};
use tokio_util::sync::CancellationToken;
use url::Url;

fn loopback_options(server_url: &str, store: &Arc<dyn McpOAuthServerStore>, documents: bool) -> McpLoopbackOptions {
    McpLoopbackOptions {
        server_url: Url::parse(server_url).unwrap(),
        store: store.clone(),
        settings: McpOAuthSettings::default(),
        client_metadata_documents: documents.then(|| McpClientMetadataDocuments {
            base_url: "https://app.example/oauth".into(),
            lists_redirect_url: Arc::new(|_| true),
        }),
        render_page: None,
        callback_factory: None,
    }
}

async fn listen_at(server_url: &str, documents: bool) -> McpLoopbackCallback {
    listen_for_loopback_sign_in(loopback_options(server_url, &memory_store(), documents)).await.unwrap()
}

fn pending(redirect_url: &str) -> McpSignInRedirect {
    McpSignInRedirect {
        authorization_url: "https://auth.example/authorize".into(),
        redirect_url: redirect_url.into(),
        state: "state-1".into(),
        scope: None,
    }
}

fn paste(input: String) -> Option<PromptForRedirectUrl<'static>> {
    Some(Box::new(move |_| async move { Some(input) }.boxed()))
}

#[tokio::test]
async fn completes_through_the_loopback_callback_server() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let store = memory_store();
    let loopback = listen_for_loopback_sign_in(loopback_options(&server.server_url, &store, false)).await.unwrap();
    let McpLoopbackCallback { callback, redirect_url } = &loopback;
    let parsed = Url::parse(redirect_url).unwrap();
    assert_eq!((parsed.scheme(), parsed.host_str(), parsed.path()), ("http", Some("127.0.0.1"), "/callback"));
    assert!(parsed.port().is_some());

    let options = McpSignInOptions {
        oauth: McpOAuthClientOptions {
            server_url: Url::parse(&server.server_url).unwrap(),
            store: store.clone(),
            settings: McpOAuthSettings::default(),
            client_name: "app".into(),
            client_metadata_documents: None,
        },
        redirect_url: redirect_url.clone(),
        challenge: None,
        cancel: CancellationToken::new(),
        client: reqwest::Client::new(),
    };
    let McpSignInStart::Redirect(authorization) = start_mcp_sign_in(&options).await.unwrap() else {
        panic!("Expected the browser step");
    };
    let cancel = CancellationToken::new();
    let response = wait_for_loopback_sign_in(callback.as_ref(), &authorization, None, &cancel);
    let browser = async {
        let location = authorize_in_browser(&authorization.authorization_url).await;
        reqwest::get(location).await.unwrap();
    };
    let (response, ()) = tokio::join!(response, browser);
    complete_mcp_sign_in(&options, &authorization, &response.unwrap()).await.unwrap();

    let token = store.load().await.unwrap().and_then(|state| state.tokens).map(|tokens| tokens.access_token);
    assert_eq!(token.as_deref(), Some("access-1"));
    let registrations = server.registrations();
    assert_eq!(registrations[0]["redirect_uris"], serde_json::json!([redirect_url]));
    assert_eq!(registrations[0]["application_type"], "native");
    callback.close().await;
}

#[tokio::test]
async fn rejects_a_response_on_another_redirect_path() {
    let server_url = "https://mcp.example/mcp";
    let McpLoopbackCallback { callback, redirect_url } = listen_at(server_url, true).await;
    let id = base64_url(&sha256(server_url.as_bytes())[..9]);
    let authorization = pending(&format!("{redirect_url}/{id}"));
    let cancel = CancellationToken::new();
    let waiting = wait_for_loopback_sign_in(callback.as_ref(), &authorization, None, &cancel);
    // A mixed-up authorization server redirects to the shared callback path.
    let (result, _) = tokio::join!(waiting, reqwest::get(format!("{redirect_url}?code=c&state=state-1")));
    let error = result.unwrap_err().to_string();
    assert!(error.contains("arrived on another redirect URI"), "{error}");
    callback.close().await;
}

#[tokio::test]
async fn takes_a_pasted_redirect_url_while_waiting_for_the_callback() {
    let McpLoopbackCallback { callback, redirect_url } = listen_at("https://mcp.example/mcp", false).await;
    let pasted = paste(format!("{redirect_url}?code=pasted&state=state-1"));
    let response =
        wait_for_loopback_sign_in(callback.as_ref(), &pending(&redirect_url), pasted, &CancellationToken::new())
            .await
            .unwrap();
    assert_eq!(response, McpAuthorizationResponse { code: "pasted".into(), state: "state-1".into(), iss: None });
    callback.close().await;
}

#[tokio::test]
async fn cancels_the_wait_and_an_empty_paste_cancels_too() {
    let McpLoopbackCallback { callback, redirect_url } = listen_at("https://mcp.example/mcp", false).await;
    let cancel = CancellationToken::new();
    cancel.cancel();
    let waiting = wait_for_loopback_sign_in(callback.as_ref(), &pending(&redirect_url), None, &cancel).await;
    assert!(matches!(waiting, Err(OAuthError::Cancelled)), "{waiting:?}");

    let authorization = McpSignInRedirect { state: "state-2".into(), ..pending(&redirect_url) };
    let pasted =
        wait_for_loopback_sign_in(callback.as_ref(), &authorization, paste(String::new()), &CancellationToken::new())
            .await;
    assert!(matches!(pasted, Err(OAuthError::Cancelled)), "{pasted:?}");
    callback.close().await;
}

const SERVER_REDIRECT_URL: &str = "http://127.0.0.1:1234/callback/server-id";

#[test]
fn reads_the_code_state_and_issuer() {
    let input = format!(" {SERVER_REDIRECT_URL}?code=c&state=state-1&iss=x ");
    let response = response_from_redirect_url(&input, &pending(SERVER_REDIRECT_URL)).unwrap();
    assert_eq!(response, McpAuthorizationResponse { code: "c".into(), state: "state-1".into(), iss: Some("x".into()) });
}

#[test]
fn rejects_another_state_another_redirect_path_and_errors() {
    let authorization = pending(SERVER_REDIRECT_URL);
    let error = |input: &str| response_from_redirect_url(input, &authorization).unwrap_err().to_string();
    assert!(error(&format!("{SERVER_REDIRECT_URL}?code=c&state=other")).contains("belongs to a different sign-in"));
    let other_path = error("http://127.0.0.1:1234/callback?code=c&state=state-1");
    assert!(other_path.contains("does not match this sign-in's redirect URI"), "{other_path}");
    assert!(error(&format!("{SERVER_REDIRECT_URL}?error=access_denied")).contains("access_denied"));
    assert!(error("code=c").contains("Expected the full redirect URL"));
}
