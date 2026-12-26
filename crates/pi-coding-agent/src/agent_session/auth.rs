//! Per-request credentials and provider settings. Every model request resolves auth through the
//! model runtime at send time, so OAuth tokens refresh and `!command` keys run when needed.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

#[cfg(test)]
use futures::StreamExt;
use pi_agent::StreamFn;
use pi_ai::auth::{AuthOverrides, Credential, ModelAuth, ProviderEnv};
use pi_ai::http::{HttpSettings, configure_http};
use pi_ai::identity::opencode_session_header;
use pi_ai::{
    AssistantMessageEventStream, ClientIdentity, Model, StopReason, StreamOptions, ThinkingBudgets, ThinkingLevel,
    UPSTREAM_PI_VERSION, UserAgentMode, detailed_user_agent, error_stream, event_channel, pi_attribution,
    pi_rust_attribution,
};

use super::model_runtime::ModelRuntime;
use super::runtime_virtual::RouteOptions;
use crate::app::{format_no_api_key_found_message, oauth_failed_message};
use crate::platform::VERSION;
use crate::platform::telemetry::install_telemetry_enabled;
use crate::settings::SettingsManager;
use crate::settings::schema::ProviderIdentity;
use crate::virtual_models::{ModelRouteReason, is_virtual_model};

/// Auth for one request: the model with its resolved base URL, plus key, headers, and env.
#[derive(Clone, Debug)]
pub struct RequestAuth {
    pub model: Model,
    pub auth: ModelAuth,
    pub env: Option<ProviderEnv>,
}

/// The login of a session's latest request for each model provider: the account that a
/// `before_provider_auth` handler named, such as `anthropic-2`, else the provider itself.
pub type RequestLogins = Arc<Mutex<HashMap<String, String>>>;

impl super::AgentSession {
    /// The login of the latest request for `provider` whose auth resolved (pi-rust).
    pub fn request_login(&self, provider: &str) -> Option<String> {
        super::lock(&self.request_logins).get(provider).cloned()
    }
}

/// Resolve request auth for `model`, failing with upstream messages when nothing usable is set.
pub async fn request_auth(runtime: &ModelRuntime, model: &Model) -> Result<RequestAuth, String> {
    request_auth_as(runtime, model, None).await
}

/// [`request_auth`] with the credential of `account` (pi-rust `before_provider_auth`): an extension
/// provider registered with `oauth: { builtin: <model provider> }`, such as `anthropic-2`.
pub async fn request_auth_as(
    runtime: &ModelRuntime,
    model: &Model,
    account: Option<&str>,
) -> Result<RequestAuth, String> {
    let account = account.filter(|account| *account != model.provider);
    if let Some(account) = account
        && runtime.account_base(account).as_deref() != Some(model.provider.as_str())
    {
        return Err(format!("{account} is not an account of provider {}", model.provider));
    }
    let auth_id = account.unwrap_or(&model.provider);
    let resolver = runtime.resolver();
    let custom = match account {
        Some(_) => None,
        None => runtime.resolve_provider_auth(&model.provider).await,
    };
    let resolved = match custom {
        Some(resolved) => resolved?,
        None => resolver
            .resolve_account_for_model(auth_id, &model.provider, &model.id, &AuthOverrides::default())
            .await
            .map_err(|error| error.to_string())?,
    };
    // A native provider streams with whatever its auth resolved, a keyless one included.
    let native = runtime.is_native_provider(&model.provider);
    match resolved {
        Some(resolved) if native || resolved.auth.api_key.is_some() || !resolved.auth.headers.is_empty() => {
            let mut model = model.clone();
            let stock_kimi = matches!(
                model.base_url.trim_end_matches('/'),
                "" | "https://api.kimi.com/coding/v1" | "https://api.kimi.ai/coding/v1"
            );
            if let Some(base_url) =
                resolved.auth.base_url.as_ref().filter(|_| model.provider != "kimi-coding" || stock_kimi)
            {
                model.base_url = base_url.clone();
            }
            Ok(RequestAuth { model, auth: resolved.auth, env: resolved.env })
        }
        _ => {
            let stored = resolver.store().read(auth_id).await.ok().flatten();
            Err(match stored {
                Some(Credential::OAuth(_)) => oauth_failed_message(auth_id),
                _ => format_no_api_key_found_message(auth_id),
            })
        }
    }
}

#[cfg(test)]
#[path = "auth_kimi_tests.rs"]
mod kimi_tests;

/// How pi's requests identify it to providers (upstream `getClientIdentity`), chosen by the
/// `providerIdentity` setting: a detailed `User-Agent` of pi at the upstream parity version or of
/// pi-rust at its own version. Requests are attributed to that app only while install telemetry is on.
pub fn client_identity(settings: &SettingsManager) -> ClientIdentity {
    let attributed = install_telemetry_enabled(settings);
    match settings.provider_identity() {
        ProviderIdentity::Pi => ClientIdentity {
            user_agent: Some(UserAgentMode::Detailed),
            version: Some(UPSTREAM_PI_VERSION.to_string()),
            attribution: Some(attributed.then(pi_attribution)),
        },
        ProviderIdentity::PiRust => ClientIdentity {
            user_agent: Some(UserAgentMode::Custom(detailed_user_agent("pi-rust", VERSION))),
            version: Some(VERSION.to_string()),
            attribution: Some(attributed.then(pi_rust_attribution)),
        },
    }
}

/// Apply request auth, the client identity, and the provider settings (`transport`,
/// `thinkingBudgets`, `retry.provider.*`, `httpIdleTimeoutMs`, `websocketConnectTimeoutMs`).
pub fn apply_request_settings(options: &mut StreamOptions, request: &RequestAuth, settings: &SettingsManager) {
    options.api_key = request.auth.api_key.clone();
    // The OpenCode session header, then configured provider headers, then request headers, as
    // in upstream `ModelRuntime`.
    let session = opencode_session_header(&request.model, options.session_id.as_deref());
    let mut headers: BTreeMap<String, String> =
        session.map(|(name, value)| (name.to_string(), value)).into_iter().collect();
    for (name, value) in request.auth.headers.iter().chain(std::mem::take(&mut options.headers).iter()) {
        headers.retain(|existing, _| !existing.eq_ignore_ascii_case(name));
        headers.insert(name.clone(), value.clone());
    }
    options.headers = headers;
    // Replaces the agent loop's default identity; read per request so telemetry changes apply at once.
    options.identity = Some(client_identity(settings));
    if let Some(env) = &request.env {
        options.env.extend(env.clone());
    }
    options.transport = Some(settings.transport());
    if let Some(budgets) = settings.thinking_budgets() {
        options.thinking_budgets = Some(ThinkingBudgets {
            minimal: budgets.minimal,
            low: budgets.low,
            medium: budgets.medium,
            high: budgets.high,
        });
    }
    let provider = settings.provider_retry_settings();
    let idle = settings.http_idle_timeout_ms().ok().filter(|timeout| *timeout > 0);
    options.timeout_ms = options.timeout_ms.or(provider.timeout_ms).or(idle);
    options.max_retries = options.max_retries.or(provider.max_retries);
    options.max_retry_delay_ms = options.max_retry_delay_ms.or(Some(provider.max_retry_delay_ms));
    if let Ok(Some(timeout)) = settings.websocket_connect_timeout_ms() {
        options.websocket_connect_timeout_ms = options.websocket_connect_timeout_ms.or(Some(timeout));
    }
}

/// Route a request for a virtual model outside the agent loop (`direct`): the output budget is
/// capped to the routed model and the thinking level is the routed one.
async fn route_direct(
    runtime: &ModelRuntime,
    model: &Model,
    context: &pi_ai::Context,
    options: &mut StreamOptions,
) -> Result<Model, String> {
    let level = options.reasoning.unwrap_or(ThinkingLevel::Off);
    let mut route_options = RouteOptions::new(ModelRouteReason::Direct, level);
    route_options.cancel = options.cancel.clone();
    let route = runtime.resolve_model(model, context.messages.clone(), route_options).await;
    let route = route.map_err(|error| format!("{error:#}"))?;
    let limit = route.model.max_tokens;
    options.max_tokens = options.max_tokens.map(|tokens| if limit > 0 { tokens.min(limit) } else { tokens });
    options.reasoning = (route.thinking_level != ThinkingLevel::Off).then_some(route.thinking_level);
    // Keys of the virtual model's provider are not sent to another vendor.
    if route.model.provider != model.provider {
        options.api_key = None;
        options.headers.clear();
        options.env.clear();
    }
    Ok(route.model)
}

/// Wrap `inner` (or `pi_ai::stream`) so each request carries resolved auth and settings.
/// Virtual models are routed first, as requests outside the agent loop.
/// `hooks` adds the extension provider request hooks, and `logins` records the login of each request.
pub fn auth_stream_fn(
    runtime: Arc<ModelRuntime>,
    settings: Arc<SettingsManager>,
    inner: Option<StreamFn>,
    hooks: super::RequestHooksSlot,
    logins: RequestLogins,
) -> StreamFn {
    Arc::new(move |model: &Model, context: &pi_ai::Context, mut options: StreamOptions| {
        let (runtime, settings, inner) = (runtime.clone(), settings.clone(), inner.clone());
        let (hooks, logins) = (hooks.clone(), logins.clone());
        let (mut model, context) = (model.clone(), context.clone());
        AssistantMessageEventStream::spawn_setup(async move {
            if is_virtual_model(&model) {
                match route_direct(&runtime, &model, &context, &mut options).await {
                    Ok(routed) => model = routed,
                    Err(message) => return error_stream(&model, StopReason::Error, message),
                }
            }
            let account = super::extension_hooks::request_account(&hooks, &model).await;
            let request = match request_auth_as(&runtime, &model, account.as_deref()).await {
                Ok(request) => request,
                Err(message) => return error_stream(&model, StopReason::Error, message),
            };
            let login = account.unwrap_or_else(|| model.provider.clone());
            super::lock(&logins).insert(model.provider.clone(), login);
            apply_request_settings(&mut options, &request, &settings);
            // Native providers and custom stream functions skip pi-ai's dispatch, which does this.
            if let Some(level) = options.reasoning.filter(|level| level.is_mode()) {
                options.reasoning = Some(pi_ai::simple_options::request_thinking_level(&request.model, level));
            }
            super::extension_hooks::apply_header_hooks(&hooks, &mut options).await;
            let observers = super::extension_hooks::install_request_observers(&hooks, &mut options);
            // A native provider streams each of its models itself (upstream `Provider.streamSimple`).
            let upstream = match (runtime.native_provider(&request.model.provider), &inner) {
                (Some(native), _) => native.stream(&request.model, &context, options),
                (None, Some(stream_fn)) => stream_fn(&request.model, &context, options),
                (None, None) => pi_ai::stream(&request.model, &context, options),
            };
            let Some(observers) = observers else { return upstream };
            // Keep draining for observers even when the agent drops the stream.
            let (sender, stream) = event_channel();
            tokio::spawn(async move {
                upstream.forward_after(sender, || observers.settled()).await;
            });
            stream
        })
    })
}

/// Apply the global `httpProxy` and `httpIdleTimeoutMs` settings to every HTTP client, and
/// export the proxy to child processes.
pub fn configure_http_from_settings(settings: &SettingsManager) {
    apply_http_proxy_env(settings.http_proxy().as_deref());
    configure_http(HttpSettings {
        http_proxy: settings.http_proxy(),
        idle_timeout_ms: settings.http_idle_timeout_ms().ok(),
    });
}

/// Upstream `applyHttpProxySettings`: `HTTP_PROXY` and `HTTPS_PROXY` for child processes,
/// unless the environment already sets them.
pub fn apply_http_proxy_env(proxy: Option<&str>) {
    let Some(proxy) = proxy.map(str::trim).filter(|proxy| !proxy.is_empty()) else { return };
    for name in ["HTTP_PROXY", "HTTPS_PROXY"] {
        if pi_ai::env::process_env_value(name).is_none() {
            pi_ai::env::set_child_process_env(name, proxy);
        }
    }
}

#[cfg(test)]
mod stream_tests {
    use std::time::Duration;

    use pi_ai::auth::InMemoryCredentialStore;
    use pi_ai::providers::faux::{FauxProvider, FauxResponse};
    use pi_ai::{ApiProvider, AssistantMessageEvent, Context};
    use tokio::time::timeout;

    use super::*;
    use crate::agent_session::model_runtime::ModelRuntimeOptions;

    async fn with_faux_key(inner: StreamFn) -> StreamFn {
        let dir = tempfile::tempdir().unwrap();
        let runtime = ModelRuntime::create(ModelRuntimeOptions {
            models_path: dir.path().join("models.json"),
            credentials: Arc::new(InMemoryCredentialStore::default()),
            oauth: None,
            credential_env: Arc::new(|_: &str| None),
        })
        .await;
        runtime.set_runtime_api_key("faux", "test-key");
        let settings = SettingsManager::in_memory(serde_json::json!({}));
        auth_stream_fn(Arc::new(runtime), Arc::new(settings), Some(inner), Default::default(), Default::default())
    }

    #[tokio::test(start_paused = true)]
    async fn starts_before_poll_and_honors_explicit_cancellation() {
        let provider = FauxProvider::new([FauxResponse::Hang]);
        let (started, mut requests) = tokio::sync::mpsc::unbounded_channel();
        let stream = with_faux_key(Arc::new(move |model, context, options| {
            started.send(options.api_key.clone()).unwrap();
            provider.stream(model, context, options)
        }))
        .await;
        let options = StreamOptions::default();
        let cancel = options.cancel.clone();
        let response = stream(&FauxProvider::model(), &Context::default(), options);
        let key = timeout(Duration::from_secs(1), requests.recv()).await.unwrap().unwrap();
        assert_eq!(key.as_deref(), Some("test-key"));
        cancel.cancel();
        let events: Vec<_> = timeout(Duration::from_secs(1), response.collect()).await.unwrap();
        assert!(matches!(
            events.as_slice(),
            [AssistantMessageEvent::Start { .. }, AssistantMessageEvent::Error { reason: StopReason::Aborted, .. }]
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_an_unpolled_stream_does_not_cancel_setup() {
        let started = Arc::new(tokio::sync::Notify::new());
        let signal = started.clone();
        let stream = with_faux_key(Arc::new(move |model, _, _| {
            signal.notify_one();
            error_stream(model, StopReason::Error, "unused")
        }))
        .await;
        drop(stream(&FauxProvider::model(), &Context::default(), StreamOptions::default()));
        timeout(Duration::from_secs(1), started.notified()).await.unwrap();
    }

    #[tokio::test]
    async fn missing_auth_yields_only_a_terminal_error() {
        let stream = with_faux_key(Arc::new(|_, _, _| panic!("provider should not be called"))).await;
        let model = Model { provider: "unconfigured".into(), ..FauxProvider::model() };
        let mut response = stream(&model, &Context::default(), StreamOptions::default());
        let Some(AssistantMessageEvent::Error { reason: StopReason::Error, error }) = response.next().await else {
            panic!("expected auth failure");
        };
        assert_eq!(error.error_message, Some(format_no_api_key_found_message(&model.provider)));
        assert!(response.next().await.is_none());
    }
}

#[cfg(test)]
mod request_settings_tests {
    use pi_ai::identity::attribution_headers;
    use serde_json::json;

    use super::*;

    fn headers(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()
    }

    fn captured(model: &Model, telemetry: bool, configured: &[(&str, &str)]) -> StreamOptions {
        captured_with(model, json!({"enableInstallTelemetry": telemetry}), configured)
    }

    fn captured_with(model: &Model, settings: serde_json::Value, configured: &[(&str, &str)]) -> StreamOptions {
        let auth = ModelAuth { api_key: Some("test-api-key".into()), headers: headers(configured), base_url: None };
        let settings = SettingsManager::in_memory(settings);
        let mut options = StreamOptions { session_id: Some("s-1".into()), ..Default::default() };
        apply_request_settings(&mut options, &RequestAuth { model: model.clone(), auth, env: None }, &settings);
        options
    }

    fn model(provider: &str, base_url: &str) -> Model {
        Model { provider: provider.into(), base_url: base_url.into(), ..Model::default() }
    }

    #[test]
    fn http_proxy_setting_is_exported_to_child_processes() {
        let has_env = |name| std::env::var(name).is_ok();
        apply_http_proxy_env(Some("  "));
        apply_http_proxy_env(Some(" http://proxy.test:8080 "));
        let env = pi_ai::env::child_process_env();
        for name in ["HTTP_PROXY", "HTTPS_PROXY"] {
            if !has_env(name) {
                assert_eq!(env.get(name).map(String::as_str), Some("http://proxy.test:8080"));
            }
        }
        apply_http_proxy_env(Some("http://other.test"));
        assert_eq!(pi_ai::env::child_process_env().get("HTTP_PROXY"), env.get("HTTP_PROXY"));
    }

    /// Ported from upstream `sdk-client-identity.test.ts`.
    #[test]
    fn identifies_pi_and_attributes_requests_while_telemetry_is_enabled() {
        if std::env::var("PI_TELEMETRY").is_ok() {
            return;
        }
        let openrouter = model("openrouter", "https://openrouter.ai/api/v1");
        let identity = captured(&openrouter, true, &[]).identity;
        let expected = ClientIdentity {
            user_agent: Some(UserAgentMode::Detailed),
            version: Some(UPSTREAM_PI_VERSION.into()),
            attribution: Some(Some(pi_attribution())),
        };
        assert_eq!(identity.as_ref(), Some(&expected));
        let names: Vec<_> = attribution_headers(&openrouter, identity.as_ref()).into_iter().map(|h| h.0).collect();
        assert_eq!(names, ["HTTP-Referer", "X-OpenRouter-Title", "X-OpenRouter-Categories"]);
        let user_agent = pi_ai::format_user_agent(identity.as_ref());
        assert_eq!(user_agent, detailed_user_agent("pi", UPSTREAM_PI_VERSION));
        let nim = model("nvidia", "https://integrate.api.nvidia.com/v1");
        let off = captured(&nim, false, &[]).identity;
        assert_eq!(off, Some(ClientIdentity { attribution: Some(None), ..expected }));
        assert!(attribution_headers(&nim, off.as_ref()).is_empty());
    }

    #[test]
    fn identifies_pi_rust_when_chosen_and_attributes_it_only_while_telemetry_is_enabled() {
        if std::env::var("PI_TELEMETRY").is_ok() {
            return;
        }
        let openrouter = model("openrouter", "https://openrouter.ai/api/v1");
        let settings = |telemetry| json!({"providerIdentity": "pi-rust", "enableInstallTelemetry": telemetry});
        let identity = captured_with(&openrouter, settings(true), &[]).identity;
        let user_agent = detailed_user_agent("pi-rust", VERSION);
        let expected = ClientIdentity {
            user_agent: Some(UserAgentMode::Custom(user_agent.clone())),
            version: Some(VERSION.into()),
            attribution: Some(Some(pi_rust_attribution())),
        };
        assert_eq!(identity.as_ref(), Some(&expected));
        assert_eq!(pi_ai::format_user_agent(identity.as_ref()), user_agent);
        assert!(user_agent.starts_with(&format!("pi-rust/{VERSION} (")), "{user_agent}");
        let headers = attribution_headers(&openrouter, identity.as_ref());
        assert!(headers.contains(&("HTTP-Referer", "https://pi-rust.com".into())), "{headers:?}");
        assert!(headers.contains(&("X-OpenRouter-Title", "pi-rust".into())), "{headers:?}");
        let off = captured_with(&openrouter, settings(false), &[]).identity;
        assert_eq!(off, Some(ClientIdentity { attribution: Some(None), ..expected }));
        assert!(attribution_headers(&openrouter, off.as_ref()).is_empty());
        let unset = captured_with(&openrouter, json!({"providerIdentity": "pi-rust"}), &[]).identity;
        assert!(attribution_headers(&openrouter, unset.as_ref()).is_empty());
    }

    #[test]
    fn adds_the_opencode_session_header_below_configured_headers() {
        let custom = captured(&model("custom-opencode", "https://opencode.ai/zen/v1"), false, &[]);
        assert_eq!(custom.headers, headers(&[("x-opencode-session", "s-1")]));
        let configured = [("X-OpenCode-Session", "configured-session")];
        let opencode = captured(&model("opencode", "https://opencode.ai/zen/v1"), false, &configured);
        assert_eq!(opencode.headers, headers(&configured));
        assert!(captured(&model("openai", "https://api.openai.com/v1"), false, &[]).headers.is_empty());
    }
}
