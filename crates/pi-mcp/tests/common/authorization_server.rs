//! Authorization server of an MCP server at `<origin>/mcp`, and state stores for sign-in tests. Ported
//! from `packages/mcp/test/authorization-server.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use futures::future::BoxFuture;
use pi_mcp::OAuthError;
use pi_mcp::oauth::pkce::challenge_for;
use pi_mcp::oauth::{McpOAuthServerStore, McpOAuthState, McpOAuthStateStore, MemoryOAuthStateStore, RefreshLock};
use serde_json::{Value, json};
use tokio::sync::watch;

use super::http::{Request, Response, serve};

/// `cimd` advertises Client ID Metadata Documents, `iss_parameter` the `iss` parameter of authorization
/// responses.
#[derive(Clone, Copy, Default)]
pub struct AuthorizationServerOptions {
    pub cimd: bool,
    pub iss_parameter: bool,
}

pub type OnRequest = Box<dyn FnOnce() -> BoxFuture<'static, ()> + Send>;

#[derive(Default)]
pub struct AuthorizationServerState {
    /// Client metadata of dynamic client registrations.
    pub registrations: Vec<Value>,
    /// Query parameters of authorization requests.
    pub authorizations: Vec<HashMap<String, String>>,
    /// Parameters of token requests.
    pub token_requests: Vec<HashMap<String, String>>,
    /// Paths that never answer.
    pub stall: HashSet<String>,
    challenges: HashMap<String, String>,
    refresh_tokens: HashSet<String>,
    refresh_failure: Option<(String, Option<OnRequest>)>,
    issued: usize,
}

/// Discovery, dynamic client registration, PKCE, and rotating refresh tokens. Token responses name no scope.
#[derive(Clone)]
pub struct AuthorizationServer {
    pub server_url: String,
    state: Arc<Mutex<AuthorizationServerState>>,
}

impl AuthorizationServer {
    pub fn state(&self) -> MutexGuard<'_, AuthorizationServerState> {
        self.state.lock().unwrap()
    }

    pub fn registrations(&self) -> Vec<Value> {
        self.state().registrations.clone()
    }

    pub fn authorizations(&self) -> Vec<HashMap<String, String>> {
        self.state().authorizations.clone()
    }

    pub fn token_requests(&self) -> Vec<HashMap<String, String>> {
        self.state().token_requests.clone()
    }

    /// `grant_type` of each token request.
    pub fn grant_types(&self) -> Vec<String> {
        self.state().token_requests.iter().map(|request| request["grant_type"].clone()).collect()
    }

    pub fn token_request(&self, index: usize, name: &str) -> Option<String> {
        self.state().token_requests.get(index)?.get(name).cloned()
    }

    pub fn stall(&self, path: &str) {
        self.state().stall.insert(path.into());
    }

    /// Makes every refresh fail with `invalid_grant`, like a revoked grant.
    pub fn revoke_refresh_tokens(&self) {
        self.state().refresh_tokens.clear();
    }

    /// Answers the next refresh with the OAuth `error`, after running `on_request`.
    pub fn fail_next_refresh(&self, error: &str, on_request: Option<OnRequest>) {
        self.state().refresh_failure = Some((error.into(), on_request));
    }
}

impl AuthorizationServerState {
    fn issue_tokens(&mut self) -> Value {
        self.issued += 1;
        let refresh = format!("refresh-{}", self.issued);
        self.refresh_tokens.insert(refresh.clone());
        json!({ "access_token": format!("access-{}", self.issued), "refresh_token": refresh, "token_type": "Bearer" })
    }
}

fn metadata(origin: &str, options: AuthorizationServerOptions) -> Value {
    let mut metadata = json!({
        "issuer": origin,
        "authorization_endpoint": format!("{origin}/authorize"),
        "token_endpoint": format!("{origin}/token"),
        "registration_endpoint": format!("{origin}/register"),
        "response_types_supported": ["code"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"]
    });
    if options.cimd {
        metadata["client_id_metadata_document_supported"] = json!(true);
    }
    if options.iss_parameter {
        metadata["authorization_response_iss_parameter_supported"] = json!(true);
    }
    metadata
}

async fn handle(
    state: Arc<Mutex<AuthorizationServerState>>,
    request: Request,
    origin: String,
    options: AuthorizationServerOptions,
) -> Response {
    let path = request.path().to_string();
    if state.lock().unwrap().stall.contains(&path) {
        return Response::Hang;
    }
    match path.as_str() {
        "/.well-known/oauth-protected-resource/mcp" => {
            Response::json(200, &json!({ "resource": format!("{origin}/mcp"), "authorization_servers": [origin] }))
        }
        "/.well-known/oauth-authorization-server" => Response::json(200, &metadata(&origin, options)),
        "/register" => {
            let mut metadata = request.json();
            let mut state = state.lock().unwrap();
            state.registrations.push(metadata.clone());
            metadata["client_id"] = json!(format!("client-{}", state.registrations.len()));
            Response::json(201, &metadata)
        }
        "/authorize" => {
            let query = request.query();
            let mut state = state.lock().unwrap();
            state.authorizations.push(query.clone());
            let code = format!("code-{}", state.authorizations.len());
            state.challenges.insert(code.clone(), query.get("code_challenge").cloned().unwrap_or_default());
            let mut redirect = url::Url::parse(query.get("redirect_uri").map_or("", String::as_str)).unwrap();
            redirect
                .query_pairs_mut()
                .append_pair("code", &code)
                .append_pair("state", query.get("state").map_or("", String::as_str));
            if options.iss_parameter {
                redirect.query_pairs_mut().append_pair("iss", &origin);
            }
            Response::status(302).header("location", redirect.as_str())
        }
        "/token" => token(state, request.form()).await,
        _ => Response::status(404),
    }
}

async fn token(state: Arc<Mutex<AuthorizationServerState>>, params: HashMap<String, String>) -> Response {
    let param = |name: &str| params.get(name).cloned().unwrap_or_default();
    let failure = {
        let mut state = state.lock().unwrap();
        state.token_requests.push(params.clone());
        if param("grant_type") == "authorization_code" {
            let code = param("code");
            if state.challenges.get(&code) != Some(&challenge_for(&param("code_verifier"))) {
                return Response::json(400, &json!({ "error": "invalid_grant" }));
            }
            state.challenges.remove(&code);
            return Response::json(200, &state.issue_tokens());
        }
        state.refresh_failure.take()
    };
    if let Some((error, on_request)) = failure {
        if let Some(on_request) = on_request {
            on_request().await;
        }
        return Response::json(400, &json!({ "error": error }));
    }
    let mut state = state.lock().unwrap();
    if !state.refresh_tokens.remove(&param("refresh_token")) {
        return Response::json(400, &json!({ "error": "invalid_grant" }));
    }
    Response::json(200, &state.issue_tokens())
}

pub async fn start_authorization_server(options: AuthorizationServerOptions) -> AuthorizationServer {
    let state = Arc::new(Mutex::new(AuthorizationServerState::default()));
    let handler_state = state.clone();
    let origin = serve(move |request, origin| handle(handler_state.clone(), request, origin, options)).await;
    AuthorizationServer { server_url: format!("{origin}/mcp"), state }
}

/// An in-memory store whose refresh lock holds nothing: there is one process.
pub fn memory_store() -> Arc<dyn McpOAuthServerStore> {
    Arc::new(MemoryServerStore(MemoryOAuthStateStore::default()))
}

struct MemoryServerStore(MemoryOAuthStateStore);

#[async_trait]
impl McpOAuthStateStore for MemoryServerStore {
    async fn load(&self) -> Result<Option<McpOAuthState>, OAuthError> {
        self.0.load().await
    }

    async fn save(&self, state: McpOAuthState) -> Result<(), OAuthError> {
        self.0.save(state).await
    }
}

#[async_trait]
impl McpOAuthServerStore for MemoryServerStore {
    async fn refresh_lock(&self) -> Result<RefreshLock, OAuthError> {
        Ok(RefreshLock::new(()))
    }
}

/// A save, and whether the refresh lock was held meanwhile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Save {
    pub locked: bool,
    pub access_token: Option<String>,
}

/// An in-memory store that records whether each save happened while the refresh lock was held. With
/// `lock_error`, taking the lock fails with it; `hold()` stands for another process holding the lock until
/// `release()`.
pub struct RecordingStore {
    memory: MemoryOAuthStateStore,
    pub saves: Mutex<Vec<Save>>,
    locked: Arc<AtomicBool>,
    lock_error: Option<OAuthError>,
    held: watch::Sender<bool>,
    /// Calls of `refresh_lock`, and those that finished and released the lock.
    runs: AtomicUsize,
    finished: Arc<AtomicUsize>,
}

/// Releases the lock: clears `locked` and counts the run as finished.
struct Unlock {
    locked: Arc<AtomicBool>,
    finished: Arc<AtomicUsize>,
}

impl Drop for Unlock {
    fn drop(&mut self) {
        self.locked.store(false, Ordering::SeqCst);
        self.finished.fetch_add(1, Ordering::SeqCst);
    }
}

pub fn recording_store(lock_error: Option<OAuthError>) -> Arc<RecordingStore> {
    Arc::new(RecordingStore {
        memory: MemoryOAuthStateStore::default(),
        saves: Mutex::default(),
        locked: Arc::default(),
        lock_error,
        held: watch::channel(false).0,
        runs: AtomicUsize::new(0),
        finished: Arc::default(),
    })
}

impl RecordingStore {
    pub fn hold(&self) {
        self.held.send_replace(true);
    }

    pub fn release(&self) {
        self.held.send_replace(false);
    }

    pub fn is_locked(&self) -> bool {
        self.locked.load(Ordering::SeqCst)
    }

    /// Whether every call of `refresh_lock` finished and released the lock.
    pub fn lock_runs_finished(&self) -> bool {
        self.runs.load(Ordering::SeqCst) == self.finished.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl McpOAuthStateStore for RecordingStore {
    async fn load(&self) -> Result<Option<McpOAuthState>, OAuthError> {
        self.memory.load().await
    }

    async fn save(&self, state: McpOAuthState) -> Result<(), OAuthError> {
        let access_token = state.tokens.as_ref().map(|tokens| tokens.access_token.clone());
        self.saves.lock().unwrap().push(Save { locked: self.locked.load(Ordering::SeqCst), access_token });
        self.memory.save(state).await
    }
}

#[async_trait]
impl McpOAuthServerStore for RecordingStore {
    async fn refresh_lock(&self) -> Result<RefreshLock, OAuthError> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        let _ = self.held.subscribe().wait_for(|held| !*held).await;
        if let Some(error) = &self.lock_error {
            self.finished.fetch_add(1, Ordering::SeqCst);
            return Err(error.clone());
        }
        self.locked.store(true, Ordering::SeqCst);
        Ok(RefreshLock::new(Unlock { locked: self.locked.clone(), finished: self.finished.clone() }))
    }
}

/// Follows the authorization URL like a browser, up to the redirect back to the application.
pub async fn authorize_in_browser(authorization_url: &str) -> String {
    let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let response = client.get(authorization_url).send().await.unwrap();
    response.headers().get("location").and_then(|value| value.to_str().ok()).unwrap_or_default().to_string()
}
