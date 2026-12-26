//! Sign-in in two halves, ported from `packages/mcp/test/sign-in.test.ts`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::authorization_server::{
    AuthorizationServer, AuthorizationServerOptions, Save, authorize_in_browser, memory_store, recording_store,
    start_authorization_server,
};
use pi_mcp::OAuthError;
use pi_mcp::oauth::pkce::{base64_url, sha256};
use pi_mcp::oauth::{
    McpAuthorizationResponse, McpClientMetadataDocuments, McpOAuthClientOptions, McpOAuthServerStore, McpOAuthSettings,
    McpSignInOptions, McpSignInRedirect, McpSignInStart, OAuthChallenge, complete_mcp_sign_in, start_mcp_sign_in,
};
use tokio_util::sync::CancellationToken;
use url::Url;

/// Callback routes of the application on two origins, like p2 through a relay and on its public URL.
const ROUTE: &str = "https://app.example/mcp/callback";
const OTHER_ROUTE: &str = "https://relay.example/mcp/callback";
/// A loopback redirect URI; tests read the redirect from the authorization server instead of following it.
const LOOPBACK: &str = "http://127.0.0.1:1/callback";

/// Documents that list `/callback` on 127.0.0.1, like pi's on pi.dev.
fn documents() -> McpClientMetadataDocuments {
    McpClientMetadataDocuments {
        base_url: "https://app.example/oauth".into(),
        lists_redirect_url: Arc::new(|redirect_url| {
            Url::parse(redirect_url).is_ok_and(|url| url.host_str() == Some("127.0.0.1") && url.path() == "/callback")
        }),
    }
}

fn sign_in_options(server: &AuthorizationServer, settings: McpOAuthSettings) -> McpSignInOptions {
    McpSignInOptions {
        oauth: McpOAuthClientOptions {
            server_url: Url::parse(&server.server_url).unwrap(),
            store: memory_store(),
            settings,
            client_name: "app".into(),
            client_metadata_documents: None,
        },
        redirect_url: ROUTE.into(),
        challenge: None,
        cancel: CancellationToken::new(),
        client: reqwest::Client::new(),
    }
}

fn with_redirect_url(options: &McpSignInOptions, redirect_url: &str) -> McpSignInOptions {
    McpSignInOptions { redirect_url: redirect_url.into(), ..options.clone() }
}

fn with_settings(options: &McpSignInOptions, settings: McpOAuthSettings) -> McpSignInOptions {
    let mut options = options.clone();
    options.oauth.settings = settings;
    options
}

fn registration(value: &str) -> McpOAuthSettings {
    McpOAuthSettings { client_registration: Some(value.into()), ..McpOAuthSettings::default() }
}

async fn start_redirect(options: &McpSignInOptions) -> McpSignInRedirect {
    match start_mcp_sign_in(options).await.unwrap() {
        McpSignInStart::Redirect(authorization) => authorization,
        McpSignInStart::Authorized => panic!("Expected the browser step"),
    }
}

/// The response a callback route reads from the query of the redirect.
fn route_response(location: &str) -> McpAuthorizationResponse {
    let url = Url::parse(location).unwrap();
    let param = |name: &str| url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned());
    McpAuthorizationResponse {
        code: param("code").unwrap_or_default(),
        state: param("state").unwrap_or_default(),
        iss: param("iss"),
    }
}

/// Start, follow the browser step, and complete.
async fn sign_in(options: &McpSignInOptions) -> McpSignInRedirect {
    let authorization = start_redirect(options).await;
    let response = route_response(&authorize_in_browser(&authorization.authorization_url).await);
    complete_mcp_sign_in(options, &authorization, &response).await.unwrap();
    authorization
}

fn url_param(url: &str, name: &str) -> Option<String> {
    let url = Url::parse(url).unwrap();
    url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
}

async fn stored(store: &Arc<dyn McpOAuthServerStore>) -> pi_mcp::oauth::McpOAuthState {
    store.load().await.unwrap().unwrap_or_default()
}

fn server_id(server: &AuthorizationServer) -> String {
    base64_url(&sha256(server.server_url.as_bytes())[..9])
}

#[tokio::test]
async fn completes_in_a_second_call_with_the_same_store_and_a_persisted_redirect() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let settings = McpOAuthSettings { scope: Some("issues:read".into()), ..McpOAuthSettings::default() };
    let options = sign_in_options(&server, settings);

    let started = start_redirect(&options).await;
    // Plain data: the application may store it and read it back in another request.
    let authorization: McpSignInRedirect = serde_json::from_str(&serde_json::to_string(&started).unwrap()).unwrap();
    assert_eq!(authorization, started);
    assert_eq!((authorization.redirect_url.as_str(), authorization.scope.as_deref()), (ROUTE, Some("issues:read")));
    assert_eq!(url_param(&authorization.authorization_url, "state"), Some(authorization.state.clone()));
    let registrations = server.registrations();
    assert_eq!(registrations.len(), 1);
    assert_eq!(registrations[0]["client_name"], "app");
    assert_eq!(registrations[0]["redirect_uris"], serde_json::json!([ROUTE]));
    assert_eq!(registrations[0]["application_type"], "web");

    let response = route_response(&authorize_in_browser(&authorization.authorization_url).await);
    complete_mcp_sign_in(&options, &authorization, &response).await.unwrap();

    let tokens = stored(&options.oauth.store).await.tokens.unwrap();
    assert_eq!((tokens.access_token.as_str(), tokens.scope.as_deref()), ("access-1", Some("issues:read")));
    assert_eq!(server.token_request(0, "redirect_uri").as_deref(), Some(ROUTE));
    assert_eq!(server.token_request(0, "client_id").as_deref(), Some("client-1"));
}

#[tokio::test]
async fn refreshes_the_stored_tokens_instead_of_redirecting() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let options = sign_in_options(&server, McpOAuthSettings::default());
    sign_in(&options).await;

    assert_eq!(start_mcp_sign_in(&options).await.unwrap(), McpSignInStart::Authorized);
    assert_eq!(server.authorizations().len(), 1);
    assert_eq!(server.token_request(1, "grant_type").as_deref(), Some("refresh_token"));
    assert_eq!(stored(&options.oauth.store).await.tokens.unwrap().access_token, "access-2");
}

#[tokio::test]
async fn refreshes_under_the_stores_refresh_lock() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let store = recording_store(None);
    let mut options = sign_in_options(&server, McpOAuthSettings::default());
    options.oauth.store = store.clone();
    sign_in(&options).await;

    assert_eq!(start_mcp_sign_in(&options).await.unwrap(), McpSignInStart::Authorized);
    let saves: Vec<Save> = store
        .saves
        .lock()
        .unwrap()
        .iter()
        .filter(|save| save.access_token.as_deref() == Some("access-2"))
        .cloned()
        .collect();
    assert_eq!(saves, [Save { locked: true, access_token: Some("access-2".into()) }]);
}

#[tokio::test]
async fn goes_to_the_browser_step_when_another_process_holds_the_refresh_lock_for_too_long() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let mut options = sign_in_options(&server, McpOAuthSettings::default());
    options.oauth.store = recording_store(Some(OAuthError::RefreshLockBusy));
    sign_in(&options).await;

    assert!(matches!(start_mcp_sign_in(&options).await.unwrap(), McpSignInStart::Redirect(_)));
    assert_eq!(server.grant_types(), ["authorization_code"]);
}

#[tokio::test]
async fn fails_when_the_refresh_lock_fails_for_another_reason() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let mut options = sign_in_options(&server, McpOAuthSettings::default());
    options.oauth.store = recording_store(Some(OAuthError::other("EACCES: permission denied")));

    let error = start_mcp_sign_in(&options).await.unwrap_err();
    assert_eq!(error.to_string(), "EACCES: permission denied");
    assert!(server.registrations().is_empty());
    assert!(server.authorizations().is_empty());
}

#[tokio::test]
async fn refuses_to_complete_with_another_redirect_uri_than_the_authorization_request() {
    let server = start_authorization_server(AuthorizationServerOptions { cimd: true, ..Default::default() }).await;
    let mut options = with_redirect_url(&sign_in_options(&server, McpOAuthSettings::default()), LOOPBACK);
    options.oauth.client_metadata_documents = Some(documents());
    let authorization = start_redirect(&options).await;
    let response = route_response(&authorize_in_browser(&authorization.authorization_url).await);
    // Another loopback port than the one passed to start: the server-specific variant differs too.
    let wrong = with_redirect_url(&options, "http://127.0.0.1:2/callback");
    let error = complete_mcp_sign_in(&wrong, &authorization, &response).await.unwrap_err().to_string();
    assert!(error.contains(&format!("but the authorization request used {}", authorization.redirect_url)), "{error}");
    assert!(server.token_requests().is_empty());
}

#[tokio::test]
async fn gives_every_sign_in_a_fresh_state_and_refuses_to_complete_a_superseded_one() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let options = sign_in_options(&server, McpOAuthSettings::default());
    let first = start_redirect(&options).await;
    let first_response = route_response(&authorize_in_browser(&first.authorization_url).await);
    let second = start_redirect(&options).await;
    assert_ne!(second.state, first.state);

    let error = complete_mcp_sign_in(&options, &first, &first_response).await.unwrap_err().to_string();
    assert!(error.contains("Another sign-in to this MCP server started since"), "{error}");
    assert!(server.token_requests().is_empty());
}

#[tokio::test]
async fn refuses_a_response_with_another_state() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let options = sign_in_options(&server, McpOAuthSettings::default());
    let authorization = start_redirect(&options).await;
    let response = route_response(&authorize_in_browser(&authorization.authorization_url).await);
    let other = McpAuthorizationResponse { state: "other".into(), ..response };
    let error = complete_mcp_sign_in(&options, &authorization, &other).await.unwrap_err().to_string();
    assert!(error.contains("belongs to a different sign-in"), "{error}");
    assert!(server.token_requests().is_empty());
}

#[tokio::test]
async fn refreshes_with_the_stored_client_from_another_redirect_uri() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let options = sign_in_options(&server, McpOAuthSettings::default());
    sign_in(&options).await;

    let other = with_redirect_url(&options, OTHER_ROUTE);
    assert_eq!(start_mcp_sign_in(&other).await.unwrap(), McpSignInStart::Authorized);
    assert_eq!(server.registrations().len(), 1);
    assert_eq!(server.token_request(1, "client_id").as_deref(), Some("client-1"));
    let client = stored(&options.oauth.store).await.client_information.unwrap();
    assert_eq!(client.client_id, "client-1");
}

#[tokio::test]
async fn keeps_the_client_for_a_browser_step_on_its_redirect_uri() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let options = sign_in_options(&server, McpOAuthSettings::default());
    sign_in(&options).await;
    server.revoke_refresh_tokens();

    let authorization = start_redirect(&options).await;
    assert_eq!(url_param(&authorization.authorization_url, "client_id").as_deref(), Some("client-1"));
    assert_eq!(server.registrations().len(), 1);
}

#[tokio::test]
async fn drops_the_client_and_its_tokens_for_a_browser_step_on_another_redirect_uri() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let options = sign_in_options(&server, McpOAuthSettings::default());
    sign_in(&options).await;
    server.revoke_refresh_tokens();

    let authorization = start_redirect(&with_redirect_url(&options, OTHER_ROUTE)).await;
    assert_eq!(url_param(&authorization.authorization_url, "client_id").as_deref(), Some("client-2"));
    assert_eq!(server.registrations()[1]["redirect_uris"], serde_json::json!([OTHER_ROUTE]));
    let state = stored(&options.oauth.store).await;
    assert_eq!(state.client_information.unwrap().client_id, "client-2");
    assert_eq!(state.tokens, None);
}

#[tokio::test]
async fn does_not_refresh_with_a_registered_client_that_cimd_replaces() {
    let server = start_authorization_server(AuthorizationServerOptions { cimd: true, iss_parameter: true }).await;
    let mut options = with_redirect_url(&sign_in_options(&server, McpOAuthSettings::default()), LOOPBACK);
    options.oauth.client_metadata_documents = Some(documents());
    sign_in(&with_settings(&options, registration("dcr"))).await;
    assert_eq!(stored(&options.oauth.store).await.client_information.unwrap().client_id, "client-1");

    let authorization = start_redirect(&with_settings(&options, registration("cimd"))).await;
    assert_eq!(
        url_param(&authorization.authorization_url, "client_id").as_deref(),
        Some("https://app.example/oauth/client.json")
    );
    assert_eq!(server.grant_types(), ["authorization_code"]);
    let state = stored(&options.oauth.store).await;
    assert_eq!((state.client_information, state.tokens), (None, None));
}

#[tokio::test]
async fn asks_for_the_granted_scope_plus_the_challenged_one_on_a_step_up_without_refreshing() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let mut options = sign_in_options(&server, McpOAuthSettings::default());
    options.challenge = Some(OAuthChallenge { scope: Some("issues:read".into()), ..OAuthChallenge::default() });
    sign_in(&options).await;
    assert_eq!(stored(&options.oauth.store).await.tokens.unwrap().scope.as_deref(), Some("issues:read"));

    // The challenge lists only the missing scope; requesting just that would lose issues:read.
    let step_up = McpSignInOptions {
        challenge: Some(OAuthChallenge {
            error: Some("insufficient_scope".into()),
            scope: Some("issues:write".into()),
            ..OAuthChallenge::default()
        }),
        ..options.clone()
    };
    let authorization = sign_in(&step_up).await;
    assert_eq!(authorization.scope.as_deref(), Some("issues:read issues:write"));
    assert_eq!(server.grant_types(), ["authorization_code", "authorization_code"]);
    let scope = stored(&options.oauth.store).await.tokens.unwrap().scope;
    assert_eq!(scope.as_deref(), Some("issues:read issues:write"));
}

fn loopback(server: &AuthorizationServer, settings: McpOAuthSettings) -> McpSignInOptions {
    let mut options = with_redirect_url(&sign_in_options(server, settings), LOOPBACK);
    options.oauth.client_metadata_documents = Some(documents());
    options
}

#[tokio::test]
async fn uses_a_document_when_the_server_supports_them_and_the_documents_list_the_redirect_uri() {
    let server = start_authorization_server(AuthorizationServerOptions { cimd: true, iss_parameter: true }).await;
    let options = loopback(&server, McpOAuthSettings::default());
    let authorization = sign_in(&options).await;
    let document = "https://app.example/oauth/client.json";
    assert_eq!(url_param(&authorization.authorization_url, "client_id").as_deref(), Some(document));
    assert_eq!(authorization.redirect_url, LOOPBACK);
    assert!(server.registrations().is_empty());
    assert_eq!(server.token_request(0, "client_id").as_deref(), Some(document));
    assert_eq!(stored(&options.oauth.store).await.client_information, None);
}

#[tokio::test]
async fn uses_a_document_and_redirect_uri_specific_to_the_mcp_server_without_the_iss_parameter() {
    let server = start_authorization_server(AuthorizationServerOptions { cimd: true, ..Default::default() }).await;
    let authorization = sign_in(&loopback(&server, McpOAuthSettings::default())).await;
    let id = server_id(&server);
    let document = format!("https://app.example/oauth/{id}/client.json");
    assert_eq!(url_param(&authorization.authorization_url, "client_id"), Some(document));
    assert_eq!(authorization.redirect_url, format!("{LOOPBACK}/{id}"));
    assert_eq!(server.token_request(0, "redirect_uri"), Some(format!("{LOOPBACK}/{id}")));
}

#[tokio::test]
async fn appends_the_server_specific_path_without_doubling_a_trailing_slash() {
    let server = start_authorization_server(AuthorizationServerOptions { cimd: true, ..Default::default() }).await;
    let mut options = with_redirect_url(&loopback(&server, McpOAuthSettings::default()), &format!("{LOOPBACK}/"));
    options.oauth.client_metadata_documents =
        Some(McpClientMetadataDocuments { lists_redirect_url: Arc::new(|_| true), ..documents() });
    let authorization = start_redirect(&options).await;
    assert_eq!(authorization.redirect_url, format!("{LOOPBACK}/{}", server_id(&server)));
}

#[tokio::test]
async fn registers_dynamically_when_the_server_does_not_support_documents() {
    let server =
        start_authorization_server(AuthorizationServerOptions { iss_parameter: true, ..Default::default() }).await;
    sign_in(&loopback(&server, McpOAuthSettings::default())).await;
    assert_eq!(server.registrations().len(), 1);
    assert_eq!(server.authorizations()[0]["client_id"], "client-1");
}

#[tokio::test]
async fn registers_dynamically_when_the_documents_do_not_list_the_redirect_uri() {
    let server = start_authorization_server(AuthorizationServerOptions { cimd: true, iss_parameter: true }).await;
    sign_in(&with_redirect_url(&loopback(&server, McpOAuthSettings::default()), ROUTE)).await;
    assert_eq!(server.registrations().len(), 1);
}

#[tokio::test]
async fn registers_dynamically_without_documents_or_with_a_client_name() {
    let server = start_authorization_server(AuthorizationServerOptions { cimd: true, iss_parameter: true }).await;
    let mut without_documents = loopback(&server, McpOAuthSettings::default());
    without_documents.oauth.client_metadata_documents = None;
    sign_in(&without_documents).await;
    let named = McpOAuthSettings { client_name: Some("Other".into()), ..McpOAuthSettings::default() };
    sign_in(&loopback(&server, named)).await;
    let names: Vec<_> = server.registrations().iter().map(|registration| registration["client_name"].clone()).collect();
    assert_eq!(names, ["app", "Other"]);
}

/// Documents that list only the application's https callback route.
fn route_documents() -> McpClientMetadataDocuments {
    McpClientMetadataDocuments {
        base_url: "https://app.example/oauth".into(),
        lists_redirect_url: Arc::new(|redirect_url| redirect_url == ROUTE),
    }
}

#[tokio::test]
async fn refreshes_the_tokens_of_a_document_that_lists_only_an_https_route() {
    for client_registration in ["auto", "cimd"] {
        let server = start_authorization_server(AuthorizationServerOptions { cimd: true, iss_parameter: true }).await;
        let mut options = sign_in_options(&server, registration(client_registration));
        options.oauth.client_metadata_documents = Some(route_documents());
        let authorization = sign_in(&options).await;
        let document = "https://app.example/oauth/client.json";
        assert_eq!(url_param(&authorization.authorization_url, "client_id").as_deref(), Some(document));
        assert_eq!(stored(&options.oauth.store).await.client_information, None);

        assert_eq!(start_mcp_sign_in(&options).await.unwrap(), McpSignInStart::Authorized, "{client_registration}");
        assert_eq!(server.authorizations().len(), 1);
        assert_eq!(server.token_request(1, "grant_type").as_deref(), Some("refresh_token"));
        assert_eq!(server.token_request(1, "client_id").as_deref(), Some(document));
        assert_eq!(stored(&options.oauth.store).await.tokens.unwrap().access_token, "access-2");
    }
}

#[tokio::test]
async fn fails_with_cimd_when_the_server_does_not_support_documents() {
    let server =
        start_authorization_server(AuthorizationServerOptions { iss_parameter: true, ..Default::default() }).await;
    let error = start_mcp_sign_in(&loopback(&server, registration("cimd"))).await.unwrap_err().to_string();
    assert!(error.contains("does not support Client ID Metadata Documents"), "{error}");
    assert!(server.registrations().is_empty());
}

#[tokio::test]
async fn fails_with_cimd_when_the_documents_do_not_list_the_redirect_uri() {
    let server = start_authorization_server(AuthorizationServerOptions { cimd: true, iss_parameter: true }).await;
    let options = with_redirect_url(&loopback(&server, registration("cimd")), ROUTE);
    let error = start_mcp_sign_in(&options).await.unwrap_err().to_string();
    assert!(error.contains("needs Client ID Metadata Documents that list the redirect URI"), "{error}");
    assert!(server.registrations().is_empty());
}

fn cancel_after(cancel: &CancellationToken, delay: Duration) {
    let cancel = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        cancel.cancel();
    });
}

#[tokio::test]
async fn cancels_a_start_whose_request_does_not_answer() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    server.stall("/register");
    let options = sign_in_options(&server, McpOAuthSettings::default());
    cancel_after(&options.cancel, Duration::from_millis(50));
    assert!(matches!(start_mcp_sign_in(&options).await, Err(OAuthError::Cancelled)));
}

#[tokio::test]
async fn cancels_a_completion_whose_token_request_does_not_answer() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let options = sign_in_options(&server, McpOAuthSettings::default());
    let authorization = start_redirect(&options).await;
    let response = route_response(&authorize_in_browser(&authorization.authorization_url).await);
    server.stall("/token");
    cancel_after(&options.cancel, Duration::from_millis(50));
    let completed = complete_mcp_sign_in(&options, &authorization, &response).await;
    assert!(matches!(completed, Err(OAuthError::Cancelled)), "{completed:?}");
}

#[tokio::test]
async fn cancels_at_once_while_another_process_holds_the_refresh_lock_and_refreshes_nothing() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let recording = recording_store(None);
    let mut options = sign_in_options(&server, McpOAuthSettings::default());
    options.oauth.store = recording.clone();
    sign_in(&options).await;

    recording.hold();
    cancel_after(&options.cancel, Duration::from_millis(50));
    let started = tokio::time::timeout(Duration::from_secs(2), start_mcp_sign_in(&options)).await;
    assert!(matches!(started, Ok(Err(OAuthError::Cancelled))), "{started:?}");

    // The lock arrives after the cancellation: nothing runs under it, and it is released.
    recording.release();
    common::wait_until(|| recording.lock_runs_finished()).await;
    assert!(!recording.is_locked());
    assert_eq!(server.grant_types(), ["authorization_code"]);
    assert_eq!(server.authorizations().len(), 1);
}

#[tokio::test]
async fn fails_at_once_with_a_cancelled_token() {
    let server = start_authorization_server(AuthorizationServerOptions::default()).await;
    let options = sign_in_options(&server, McpOAuthSettings::default());
    options.cancel.cancel();
    assert!(matches!(start_mcp_sign_in(&options).await, Err(OAuthError::Cancelled)));
    assert!(server.registrations().is_empty());
}
