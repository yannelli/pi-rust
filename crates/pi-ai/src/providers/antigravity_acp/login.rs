//! The server's Google login. The server keeps the credential, so pi signs it out before each
//! login, which lets the user pick the account, and on `/logout`. Sessions opened with another
//! account restart before their next turn.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::process::NOT_INSTALLED;
use super::runtime::{SESSION_TIMEOUT, connect, rpc};
use crate::auth::oauth::interact;
use crate::auth::{AuthEvent, AuthInteraction, AuthPrompt};
use crate::providers::acp::connection::{Connection, RpcError};

/// The server waits 300 seconds for the Google redirect.
const AUTHENTICATE_TIMEOUT: Duration = Duration::from_secs(330);
const LOGOUT_TIMEOUT: Duration = Duration::from_secs(30);
const API_KEY_METHOD: &str = "gemini-api-key";
const SIGN_IN_INSTRUCTIONS: &str = "Open this link to sign in with Google.";
const PASTE_MESSAGE: &str =
    "If the browser cannot open the 127.0.0.1 page after sign-in (a remote machine), paste that page's address here:";

/// Counts the sign-outs of this process. A session started before the last one runs as an account
/// the server no longer holds.
static ACCOUNT: AtomicU64 = AtomicU64::new(0);

/// The account generation that new sessions start with.
pub(super) fn account() -> u64 {
    ACCOUNT.load(Ordering::SeqCst)
}

/// Whether the server's `initialize` reply offers ACP `logout`.
fn offers_logout(initialize: &Value) -> bool {
    initialize.pointer("/agentCapabilities/auth/logout").is_some_and(Value::is_object)
}

/// Whether `GEMINI_API_KEY` replaces the Google login.
fn uses_api_key() -> bool {
    std::env::var("GEMINI_API_KEY").is_ok_and(|key| !key.is_empty())
}

/// Signs the server out, which deletes the credential it keeps and forgets its auth method.
async fn sign_out(connection: &Connection) -> Result<(), String> {
    connection.request("logout", json!({}), LOGOUT_TIMEOUT).await.map_err(rpc)?;
    ACCOUNT.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

/// Signs the installed server out of its Google account. Nothing is sent without an installed server,
/// to a server without ACP `logout`, or with `GEMINI_API_KEY`, whose auth method the sign-out would
/// forget.
pub(crate) async fn logout() -> Result<(), String> {
    if uses_api_key() {
        return Ok(());
    }
    let (connection, _server, initialize) = match connect(&std::env::temp_dir()).await {
        Err(error) if error == NOT_INSTALLED => return Ok(()),
        connected => connected?,
    };
    if offers_logout(&initialize) {
        sign_out(&connection).await?;
    }
    Ok(())
}

/// Whether an `authMethods` entry is the Google account login.
fn google_method(method: &Value) -> bool {
    let text = format!("{} {}", method["id"].as_str().unwrap_or_default(), method["name"].as_str().unwrap_or_default())
        .to_lowercase();
    ["oauth-personal", "google account", "log in with google", "login with google"]
        .iter()
        .any(|needle| text.contains(needle))
}

/// Signs the server out of its current account, runs its own Google login, which keeps the
/// credential, then checks that a session starts. With `GEMINI_API_KEY` in the environment the server
/// switches to its API key method instead, when it offers one.
pub(crate) async fn login(interaction: &dyn AuthInteraction, cancel: &CancellationToken) -> Result<(), String> {
    let cwd = std::env::current_dir().map_err(|error| format!("Cannot read the working directory: {error}"))?;
    let (connection, mut server, initialize) = connect(&cwd).await?;
    let methods = initialize["authMethods"].as_array().cloned().unwrap_or_default();
    if uses_api_key() {
        if let Some(method) = methods.iter().find(|method| method["id"] == API_KEY_METHOD) {
            let params = json!({"methodId": method["id"]});
            connection.request("authenticate", params, AUTHENTICATE_TIMEOUT).await.map_err(rpc)?;
            ACCOUNT.fetch_add(1, Ordering::SeqCst);
        }
    } else {
        let method = methods
            .iter()
            .find(|method| google_method(method))
            .ok_or("Antigravity ACP does not offer a Google login")?;
        if offers_logout(&initialize) {
            sign_out(&connection).await?;
        }
        let request = connection.request("authenticate", json!({"methodId": method["id"]}), AUTHENTICATE_TIMEOUT);
        let sign_in = server.as_mut().map(|server| &mut server.sign_in);
        authenticate(interaction, request, sign_in, cancel).await?;
    }
    let params = json!({"cwd": cwd, "mcpServers": []});
    connection.request("session/new", params, SESSION_TIMEOUT).await.map(|_| ()).map_err(|error| match error.code {
        -32000 => "The Antigravity login did not complete".to_string(),
        _ => rpc(error),
    })
}

/// Waits for `authenticate` and shows the sign-in URL that the server prints. The user can paste the
/// redirect address instead, for a browser on another machine.
async fn authenticate(
    interaction: &dyn AuthInteraction,
    request: impl Future<Output = Result<Value, RpcError>>,
    sign_in: Option<&mut mpsc::UnboundedReceiver<String>>,
    cancel: &CancellationToken,
) -> Result<(), String> {
    let done = |result: Result<Value, RpcError>| result.map(drop).map_err(rpc);
    let mut request = std::pin::pin!(request);
    let url = match sign_in {
        Some(sign_in) => tokio::select! {
            () = cancel.cancelled() => return Err("Login cancelled".into()),
            result = &mut request => return done(result),
            url = sign_in.recv() => url,
        },
        None => None,
    };
    if let Some(url) = url {
        interaction.notify(AuthEvent::AuthUrl { url: url.clone(), instructions: Some(SIGN_IN_INSTRUCTIONS.into()) });
        let prompt = AuthPrompt::ManualCode {
            message: PASTE_MESSAGE.into(),
            placeholder: Some("http://127.0.0.1:<port>/?state=...&code=...".into()),
        };
        let pasted = tokio::select! {
            () = cancel.cancelled() => return Err("Login cancelled".into()),
            result = &mut request => return done(result),
            input = interact::prompt(interaction, prompt, cancel) => input.map_err(|error| error.to_string())?,
        };
        deliver_redirect(&url, &pasted).await?;
    }
    tokio::select! {
        () = cancel.cancelled() => Err("Login cancelled".into()),
        result = request => done(result),
    }
}

/// The server's loopback callback (the `redirect_uri` of `sign_in`) with the query of `pasted`.
pub(super) fn redirect_target(sign_in: &str, pasted: &str) -> Result<reqwest::Url, String> {
    let mut target = reqwest::Url::parse(sign_in)
        .ok()
        .and_then(|url| url.query_pairs().find(|(key, _)| key == "redirect_uri").map(|(_, value)| value.into_owned()))
        .and_then(|redirect| reqwest::Url::parse(&redirect).ok())
        .ok_or("The Google sign-in URL has no redirect address")?;
    let pasted = pasted.trim();
    let query = pasted.split_once('?').map_or(pasted, |(_, query)| query);
    let query = query.split('#').next().unwrap_or_default();
    if !query.split('&').any(|pair| pair.starts_with("code=") || pair.starts_with("error=")) {
        return Err("Paste the full address of the 127.0.0.1 page, with its code parameter".into());
    }
    target.set_query(Some(query));
    Ok(target)
}

/// Sends the pasted redirect to the server's loopback callback on this machine.
async fn deliver_redirect(sign_in: &str, pasted: &str) -> Result<(), String> {
    let target = redirect_target(sign_in, pasted)?;
    let client = reqwest::Client::builder().no_proxy().build().map_err(|error| error.to_string())?;
    client
        .get(target)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|error| format!("Cannot reach the Antigravity login callback: {error}"))?;
    Ok(())
}
