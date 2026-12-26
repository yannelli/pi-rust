//! Dynamic model catalogs in the model runtime: the pi-rust.com overlay, Radius gateways, and the
//! llama.cpp router restored from `models-store.json` at startup and refreshed in the background
//! (upstream `ModelRuntime.create`, `refresh`, and the llama.cpp built-in extension).

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use pi_ai::auth::{
    ApiKeyCredential, AuthCheck, AuthError, AuthInteraction, AuthResult, AuthType, Credential, ResolvedAuth,
};
use pi_ai::models::{ModelRegistry, builtin_models};
use tokio_util::sync::CancellationToken;

use super::lock;
use super::model_runtime::{ModelRuntime, read, write};
use crate::catalog::{
    CatalogConfig, CatalogRefresher, DynamicCatalog, MODEL_REFRESH_TIMEOUT, ModelsStore, RefreshOptions, RefreshResult,
    ResolverCredentials, build_registry, builtin_catalogs, refresh_with_timeout,
};
use crate::llama::{
    ENV_LLAMA_BASE_URL, LLAMA_PROVIDER_ID, LlamaCatalogSync, LlamaProvider, check_llama_auth, login_llama,
    resolve_llama_auth,
};

mod cached_store;

pub use cached_store::CachedFileModelsStore;

/// Request auth of a provider that `auth.json` and `models.json` cannot describe, such as the
/// llama.cpp router URL (upstream provider `auth.apiKey.resolve`).
#[async_trait]
pub trait ProviderAuth: Send + Sync {
    /// Whether the provider is configured, without side effects.
    async fn check(&self, stored: Option<&Credential>) -> bool;
    async fn resolve(&self, stored: Option<&Credential>) -> Result<Option<ResolvedAuth>, String>;

    /// [`Self::check`] with the method and source label status displays show.
    async fn check_source(&self, stored: Option<&Credential>) -> Option<AuthCheck> {
        let found = self.check(stored).await;
        found.then(|| AuthCheck { auth_type: AuthType::ApiKey, source: "environment".into() })
    }

    /// Whether the provider has API key auth (upstream `auth.apiKey`); OAuth-only ones do not.
    fn has_api_key(&self) -> bool {
        true
    }

    /// Whether an interactive API key setup exists (upstream `ApiKeyAuth.login`).
    fn has_login(&self) -> bool {
        false
    }

    async fn login(
        &self,
        _interaction: &dyn AuthInteraction,
        _cancel: CancellationToken,
    ) -> AuthResult<ApiKeyCredential> {
        Err(AuthError::other("This provider has no API key login"))
    }
}

fn api_key(stored: Option<&Credential>) -> Option<&ApiKeyCredential> {
    match stored {
        Some(Credential::ApiKey(credential)) => Some(credential),
        _ => None,
    }
}

fn process_env(name: &str) -> Option<String> {
    pi_ai::env::process_env_value(name)
}

/// The llama.cpp router: a stored `/login llama.cpp` credential or `LLAMA_BASE_URL`.
pub struct LlamaAuth;

#[async_trait]
impl ProviderAuth for LlamaAuth {
    async fn check(&self, stored: Option<&Credential>) -> bool {
        matches!(check_llama_auth(api_key(stored), &process_env), Ok(Some(_)))
    }

    async fn resolve(&self, stored: Option<&Credential>) -> Result<Option<ResolvedAuth>, String> {
        resolve_llama_auth(api_key(stored), &process_env)
    }

    fn has_login(&self) -> bool {
        true
    }

    async fn login(
        &self,
        interaction: &dyn AuthInteraction,
        cancel: CancellationToken,
    ) -> AuthResult<ApiKeyCredential> {
        let env_url = process_env(ENV_LLAMA_BASE_URL);
        login_llama(interaction, env_url.as_deref(), None, &cancel).await
    }
}

/// Where dynamic catalogs persist and which catalog server they use.
#[derive(Clone)]
pub struct CatalogSetup {
    pub store: Arc<dyn ModelsStore>,
    pub config: CatalogConfig,
}

impl CatalogSetup {
    /// `models-store.json` in `agent_dir`; `PI_CATALOG_URL` replaces pi-rust.com when set.
    pub fn for_agent_dir(agent_dir: &Path) -> Self {
        let store = CachedFileModelsStore::new(crate::catalog::models_store_path(agent_dir));
        Self {
            store: Arc::new(store),
            config: CatalogConfig { catalog_base_url: catalog_base_url(), ..Default::default() },
        }
    }
}

/// `PI_CATALOG_URL`, a server of the model catalog API in place of pi-rust.com.
pub fn catalog_base_url() -> Option<String> {
    process_env("PI_CATALOG_URL").filter(|url| !url.trim().is_empty())
}

#[derive(Default)]
pub(crate) struct CatalogState {
    setup: Option<CatalogSetup>,
    catalogs: Vec<Arc<dyn DynamicCatalog>>,
    refresher: Option<Arc<CatalogRefresher>>,
    llama: Option<Arc<LlamaProvider>>,
}

impl CatalogState {
    pub(super) fn models_store(&self) -> Option<Arc<dyn ModelsStore>> {
        self.setup.as_ref().map(|setup| setup.store.clone())
    }

    fn all(&self) -> Vec<Arc<dyn DynamicCatalog>> {
        let mut catalogs = self.catalogs.clone();
        if let Some(llama) = &self.llama {
            catalogs.push(llama.clone());
        }
        catalogs
    }
}

/// Offline refreshes that registrations start (upstream `void refresh({ allowNetwork: false })`).
#[derive(Default)]
pub(crate) struct OfflineRefreshes {
    /// Requests so far; a refresh covers the requests made before it starts.
    requested: AtomicU64,
    /// The last request a finished refresh covered; held while one runs, so they run in order.
    covered: tokio::sync::Mutex<u64>,
    tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
}

impl ModelRuntime {
    /// Compose the catalog from the bundled models, the pi-rust.com overlay, and Radius gateways, and
    /// restore their last lists from the store without network access.
    pub async fn enable_dynamic_catalogs(&self, setup: CatalogSetup) {
        let mut config = setup.config.clone();
        if config.models_json.is_none() {
            config.models_json = std::fs::read_to_string(self.models_path()).ok();
        }
        let mut catalogs = builtin_catalogs(builtin_models(), &config);
        catalogs.retain(|catalog| catalog.provider_id() != LLAMA_PROVIDER_ID);
        let credentials = Arc::new(ResolverCredentials::new(self.resolver().clone()));
        let refresher = Arc::new(CatalogRefresher::new(setup.store.clone(), credentials));
        {
            let mut state = write(&self.catalogs);
            state.setup = Some(setup);
            state.catalogs = catalogs;
            state.refresher = Some(refresher);
        }
        self.refresh_catalogs(false, None, false).await;
    }

    /// Whether dynamic catalogs are on.
    pub fn has_dynamic_catalogs(&self) -> bool {
        read(&self.catalogs).refresher.is_some()
    }

    /// Add or remove the llama.cpp provider (`builtin:llama.cpp`); added, it restores its models.
    pub async fn set_llama_enabled(&self, enabled: bool) {
        let changed = {
            let mut state = write(&self.catalogs);
            match (enabled, state.llama.is_some()) {
                (true, false) => state.llama = Some(Arc::new(LlamaProvider::new())),
                (false, true) => state.llama = None,
                _ => return,
            }
            true
        };
        self.register_provider_auth(LLAMA_PROVIDER_ID, enabled.then(|| Arc::new(LlamaAuth) as Arc<dyn ProviderAuth>));
        if changed && enabled {
            self.refresh_catalogs(false, Some(vec![LLAMA_PROVIDER_ID.into()]), false).await;
        } else {
            self.rebuild_registry();
            self.refresh_configured_providers().await;
        }
    }

    /// The llama.cpp provider when `builtin:llama.cpp` is on.
    pub fn llama_provider(&self) -> Option<Arc<LlamaProvider>> {
        read(&self.catalogs).llama.clone()
    }

    /// Set or remove the request auth of a provider whose credentials `auth.json` and
    /// `models.json` cannot describe. Without a login flow, `/login` explains where it is set up.
    pub fn register_provider_auth(&self, provider: &str, auth: Option<Arc<dyn ProviderAuth>>) {
        let mut registered = write(&self.provider_auth);
        match auth {
            Some(auth) => drop(registered.insert(provider.to_string(), auth)),
            None => drop(registered.remove(provider)),
        }
    }

    pub(super) fn provider_auth(&self, provider: &str) -> Option<Arc<dyn ProviderAuth>> {
        read(&self.provider_auth).get(provider).cloned()
    }

    /// Request auth from a [`ProviderAuth`]; `None` when the provider has none.
    pub async fn resolve_provider_auth(&self, provider: &str) -> Option<Result<Option<ResolvedAuth>, String>> {
        let auth = self.provider_auth(provider)?;
        let stored = self.resolver().store().read(provider).await.ok().flatten();
        if matches!(stored, Some(Credential::OAuth(_))) && self.is_native_provider(provider) {
            // The resolver refreshes a native provider's OAuth token under the store lock.
            return Some(
                self.resolver().resolve(provider, &Default::default()).await.map_err(|error| error.to_string()),
            );
        }
        Some(auth.resolve(stored.as_ref()).await)
    }

    /// Bundled models, catalogs, and `models.json`, before extension providers.
    pub(super) fn base_registry(&self) -> ModelRegistry {
        let catalogs = read(&self.catalogs).all();
        let (registry, _) = if catalogs.is_empty() {
            ModelRegistry::load_lenient(self.models_path())
        } else {
            build_registry(builtin_models(), &catalogs, Some(self.models_path()))
        };
        registry
    }

    /// Recompose the registry: bundled models, catalogs, `models.json`, extension providers,
    /// `modelOverrides`, then virtual models. Readers see the old or the new registry.
    pub(super) fn rebuild_registry(&self) {
        let mut registry = self.base_registry();
        self.apply_extension_providers(&mut registry);
        self.apply_native_providers(&mut registry);
        self.resolver().set_provider_configs(registry.auth_configs());
        self.add_virtual_models(&mut registry);
        *self.registry_mut() = registry;
    }

    /// Refresh the catalogs (or `providers`), then recompose the registry and recheck auth.
    /// Without network access this restores the stored lists.
    pub async fn refresh_catalogs(
        &self,
        allow_network: bool,
        providers: Option<Vec<String>>,
        force: bool,
    ) -> RefreshResult {
        let options = RefreshOptions { allow_network, providers, force, cancel: CancellationToken::new() };
        self.refresh_catalogs_with(options).await
    }

    pub async fn refresh_catalogs_with(&self, options: RefreshOptions) -> RefreshResult {
        let result = self.refresh_catalog_sources(options).await;
        self.rebuild_registry();
        self.refresh_configured_providers().await;
        result
    }

    async fn refresh_catalog_sources(&self, options: RefreshOptions) -> RefreshResult {
        let (refresher, catalogs) = {
            let state = read(&self.catalogs);
            (state.refresher.clone(), state.all())
        };
        let mut result = match refresher {
            Some(refresher) => refresher.refresh(&catalogs, &options).await,
            None => RefreshResult::default(),
        };
        if !result.aborted {
            self.refresh_extension_providers(&options, &mut result).await;
            self.refresh_native_providers(&options, &mut result).await;
        }
        result
    }

    /// Queue all registrations from the extension bind before the first refresh takes its snapshot.
    pub(crate) async fn bind_extension_models<T>(&self, bind: impl Future<Output = T>) -> T {
        let result = {
            let _batch = self.offline_refreshes.covered.lock().await;
            bind.await
        };
        self.wait_for_offline_refreshes().await;
        result
    }

    /// Start an offline refresh without waiting for it, as upstream does when a provider or
    /// virtual model registers: `refreshModels` can list cached models. Refreshes run in order,
    /// and one that starts later covers the requests before it.
    pub fn refresh_offline_in_background(self: &Arc<Self>) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else { return };
        let request = self.offline_refreshes.requested.fetch_add(1, Ordering::SeqCst) + 1;
        let runtime = self.clone();
        let task = handle.spawn(async move {
            let refreshes = &runtime.offline_refreshes;
            let mut covered = refreshes.covered.lock().await;
            if *covered >= request {
                return;
            }
            let covers = refreshes.requested.load(Ordering::SeqCst);
            runtime.refresh_offline().await;
            *covered = covers;
        });
        let mut tasks = lock(&self.offline_refreshes.tasks);
        tasks.retain(|task| !task.is_finished());
        tasks.push(task);
    }

    /// Wait for the offline refreshes started so far, so their models are listed before a
    /// model is chosen. Never call it from the extension thread: refreshes call extensions.
    pub async fn wait_for_offline_refreshes(&self) {
        loop {
            let tasks = std::mem::take(&mut *lock(&self.offline_refreshes.tasks));
            if tasks.is_empty() {
                return;
            }
            for task in tasks {
                let _ = task.await;
            }
        }
    }

    /// An offline refresh with a time limit, so an extension that never answers holds neither
    /// later refreshes nor startup.
    async fn refresh_offline(&self) {
        let cancel = CancellationToken::new();
        let options = RefreshOptions { allow_network: false, providers: None, force: false, cancel: cancel.clone() };
        let deadline = tokio::time::Instant::now() + MODEL_REFRESH_TIMEOUT;
        if tokio::time::timeout_at(deadline, self.refresh_catalog_sources(options)).await.is_err() {
            cancel.cancel();
        }
        self.rebuild_registry();
        // Keep completed checks without retrying a stalled provider outside the deadline.
        self.refresh_configured_providers_until(Some(deadline)).await;
    }

    /// Refresh every catalog from the network with a time limit (`PI_OFFLINE` skips it), as
    /// interactive and RPC modes do after startup. `None` when there is nothing to refresh.
    pub fn refresh_in_background(self: &Arc<Self>) -> Option<tokio::task::JoinHandle<RefreshResult>> {
        self.refresh_in_background_within(MODEL_REFRESH_TIMEOUT)
    }

    pub fn refresh_in_background_within(
        self: &Arc<Self>,
        timeout: Duration,
    ) -> Option<tokio::task::JoinHandle<RefreshResult>> {
        if crate::config::offline() {
            return None;
        }
        let (refresher, catalogs) = {
            let state = read(&self.catalogs);
            (state.refresher.clone(), state.all())
        };
        if refresher.is_none() && !self.has_extension_refresh() && !self.has_native_refresh() {
            return None;
        }
        let runtime = self.clone();
        Some(tokio::spawn(async move {
            let cancel = CancellationToken::new();
            let mut result = match &refresher {
                Some(refresher) => refresh_with_timeout(refresher, &catalogs, true, false, timeout, &cancel).await,
                None => RefreshResult::default(),
            };
            if !result.aborted {
                let options = RefreshOptions { allow_network: true, providers: None, force: false, cancel };
                let refresh = async {
                    runtime.refresh_extension_providers(&options, &mut result).await;
                    runtime.refresh_native_providers(&options, &mut result).await;
                };
                if tokio::time::timeout(timeout, refresh).await.is_err() {
                    options.cancel.cancel();
                    result.aborted = true;
                }
            }
            runtime.rebuild_registry();
            runtime.refresh_configured_providers().await;
            result
        }))
    }
}

/// `/llama` refreshes the llama.cpp models with network access, even offline, as it already
/// reached the router.
#[async_trait]
impl LlamaCatalogSync for ModelRuntime {
    async fn refresh_llama_models(&self) -> Result<(), String> {
        let result = self.refresh_catalogs(true, Some(vec![LLAMA_PROVIDER_ID.into()]), true).await;
        match result.errors.get(LLAMA_PROVIDER_ID) {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }
}
