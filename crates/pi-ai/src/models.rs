//! Bundled model catalog, the `models.json` overlay used by the TypeScript pi, and
//! per-model thinking level support.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, LazyLock};

use crate::auth::ProviderAuthConfig;
use crate::env::get_env_api_key;
use crate::types::Model;

#[path = "models_json.rs"]
mod json;

/// `models.json` is generated from the upstream catalog; `models.extra.json` holds the providers
/// and models only pi-rust has, so regenerating the first keeps them.
static BUILTIN: LazyLock<Arc<Vec<Model>>> = LazyLock::new(|| {
    let mut models: Vec<Model> =
        serde_json::from_str(include_str!("../models.json")).expect("bundled models.json is valid");
    let extra: Vec<Model> =
        serde_json::from_str(include_str!("../models.extra.json")).expect("bundled models.extra.json is valid");
    models.extend(extra);
    Arc::new(models)
});

/// Models shipped with this crate.
pub fn builtin_models() -> &'static [Model] {
    &BUILTIN
}

/// When upstream generated the data behind `models.json`, as the ISO 8601 text of its manifest.
pub fn builtin_model_data_generated_at() -> Option<&'static str> {
    static GENERATED_AT: LazyLock<Option<String>> = LazyLock::new(|| {
        let manifest: serde_json::Value = serde_json::from_str(include_str!("../models.manifest.json")).ok()?;
        manifest.get("generatedAt")?.as_str().map(str::to_string)
    });
    GENERATED_AT.as_deref()
}

#[derive(Debug, thiserror::Error)]
pub enum ModelsFileError {
    #[error("Failed to load models.json: {source}\n\nFile: {path}")]
    Read { path: String, source: std::io::Error },
    /// The text is not JSON (comments allowed).
    #[error("Failed to parse models.json: {message}\n\nFile: {path}")]
    Syntax { path: String, message: String },
    /// The document does not match the `models.json` schema; one `path: message` per line.
    #[error("Invalid models.json schema:\n{}\n\nFile: {path}", format_schema_errors(.errors))]
    Schema { path: String, errors: Vec<String> },
    /// A provider configuration that cannot be applied, such as a model without `api`.
    #[error("invalid models file {path}: {message}")]
    Parse { path: String, message: String },
}

fn format_schema_errors(errors: &[String]) -> String {
    if errors.is_empty() {
        return "Unknown schema error".into();
    }
    errors.iter().map(|error| format!("  - {error}")).collect::<Vec<_>>().join("\n")
}

/// The JSON Schema of `models.json`, published as `https://pi-rust.com/schemas/models.schema.json`.
pub const MODELS_SCHEMA_JSON: &str = include_str!("models.schema.json");

static MODELS_SCHEMA: LazyLock<serde_json::Value> =
    LazyLock::new(|| serde_json::from_str(MODELS_SCHEMA_JSON).expect("bundled models schema is valid"));

/// Check `models.json` text the way upstream `ModelConfig.load` does: comments and a BOM are
/// allowed, then the document must match the schema. `path` names the file in the error.
pub fn validate_models_json(text: &str, path: &str) -> Result<(), ModelsFileError> {
    let stripped = json::strip_json_comments(text.trim_start_matches('\u{feff}'));
    let value: serde_json::Value = serde_json::from_str(&stripped)
        .map_err(|error| ModelsFileError::Syntax { path: path.into(), message: error.to_string() })?;
    let errors = crate::json_schema::schema_errors(&MODELS_SCHEMA, &value);
    if errors.is_empty() { Ok(()) } else { Err(ModelsFileError::Schema { path: path.into(), errors }) }
}

/// The `baseUrl` of each provider in a `models.json` document; empty when it is invalid.
pub fn provider_base_urls(text: &str) -> HashMap<String, String> {
    let Ok(file) = json::parse_models_file(text) else { return HashMap::new() };
    let urls = file.providers.into_iter().filter_map(|(id, config)| Some((id, config.base_url?)));
    urls.filter(|(_, url)| !url.trim().is_empty()).collect()
}

/// Available models and the `models.json` auth settings per provider.
#[derive(Clone, Debug, Default)]
pub struct ModelRegistry {
    models: Arc<Vec<Model>>,
    auth_configs: HashMap<String, ProviderAuthConfig>,
    provider_names: HashMap<String, String>,
    /// Providers known to have usable auth; replaces the key heuristic when set.
    configured: Option<HashSet<String>>,
    /// `models.json` `modelOverrides` per provider, applied again after extension providers.
    model_overrides: HashMap<String, std::collections::BTreeMap<String, serde_json::Map<String, serde_json::Value>>>,
}

fn model_key(model: &Model) -> (&str, &str, &str) {
    (&model.provider, &model.id, model.model_type.as_deref().unwrap_or("chat"))
}

impl ModelRegistry {
    /// Take a composed catalog, resolving duplicates just like repeated [`Self::upsert`].
    pub fn from_models(models: Vec<Model>) -> Self {
        let mut seen = HashSet::with_capacity(models.len());
        if models.iter().all(|model| seen.insert(model_key(model))) {
            return Self { models: Arc::new(models), ..Self::default() };
        }
        let mut registry = Self::default();
        for model in models {
            registry.upsert(model);
        }
        registry
    }

    /// The bundled catalog only.
    pub fn builtin() -> Self {
        Self { models: Arc::clone(&BUILTIN), ..Self::default() }
    }

    /// The bundled catalog plus `path` when it exists.
    pub fn load(path: &Path) -> Result<Self, ModelsFileError> {
        let mut registry = Self::builtin();
        registry.apply_models_file(path)?;
        Ok(registry)
    }

    /// Validate and apply the `models.json` at `path`; a missing file changes nothing.
    pub fn apply_models_file(&mut self, path: &Path) -> Result<(), ModelsFileError> {
        if !path.exists() {
            return Ok(());
        }
        let display = path.display().to_string();
        let text =
            std::fs::read_to_string(path).map_err(|source| ModelsFileError::Read { path: display.clone(), source })?;
        validate_models_json(&text, &display)?;
        self.apply_json(&text).map_err(|message| ModelsFileError::Parse { path: display, message })
    }

    /// Like [`Self::load`], but an invalid file leaves the bundled catalog and returns the error,
    /// as upstream reports `models.json` problems without stopping.
    pub fn load_lenient(path: &Path) -> (Self, Option<ModelsFileError>) {
        match Self::load(path) {
            Ok(registry) => (registry, None),
            Err(error) => (Self::builtin(), Some(error)),
        }
    }

    /// Apply a `models.json` document (comments allowed). Nothing changes when it is invalid.
    pub fn apply_json(&mut self, text: &str) -> Result<(), String> {
        let file = json::parse_models_file(text)?;
        if file.providers.is_empty() {
            return Ok(());
        }
        // Stage only affected providers. Commit metadata and append updated groups in
        // provider order only after every provider validates.
        let mut updated = Vec::new();
        for (provider, config) in &file.providers {
            updated.extend(json::apply_provider(provider, self.provider_models(provider), config)?);
        }
        let keep = |model: &Model| !file.providers.contains_key(&model.provider);
        if let Some(models) = Arc::get_mut(&mut self.models) {
            models.retain(keep);
            models.extend(updated);
        } else {
            let mut models = Vec::with_capacity(self.models.len() + updated.len());
            models.extend(self.models.iter().filter(|model| keep(model)).cloned());
            models.extend(updated);
            self.models = Arc::new(models);
        }
        for (provider, config) in &file.providers {
            self.auth_configs.insert(provider.clone(), json::auth_config(config));
            if let Some(overrides) = config.model_overrides.as_ref().filter(|overrides| !overrides.is_empty()) {
                self.model_overrides.insert(provider.clone(), overrides.clone());
            }
            if let Some(name) = &config.name {
                self.provider_names.insert(provider.clone(), name.clone());
            }
        }
        Ok(())
    }

    /// Add `model`, replacing one with the same provider, id, and type (a chat model and a
    /// classifier may share an id).
    pub fn upsert(&mut self, model: Model) {
        let models = Arc::make_mut(&mut self.models);
        match models.iter_mut().find(|existing| model_key(existing) == model_key(&model)) {
            Some(existing) => *existing = model,
            None => models.push(model),
        }
    }

    /// Every model of `provider`, of every type, in catalog order.
    pub fn provider_models(&self, provider: &str) -> Vec<Model> {
        self.models.iter().filter(|model| model.provider == provider).cloned().collect()
    }

    /// Replace the models of `provider` with `models`.
    pub fn replace_provider_models(&mut self, provider: &str, models: Vec<Model>) {
        let all = Arc::make_mut(&mut self.models);
        all.retain(|model| model.provider != provider);
        all.extend(models);
    }

    /// Apply the `models.json` `modelOverrides` of `provider` to its models, each type taking the
    /// fields it has (upstream applies them last, after custom models and extension providers).
    /// Merging is idempotent.
    pub fn apply_model_overrides(&mut self, provider: &str) -> Result<(), String> {
        let Some(overrides) = self.model_overrides.get(provider) else { return Ok(()) };
        let models = Arc::make_mut(&mut self.models);
        for (id, patch) in overrides {
            for model in models.iter_mut().filter(|model| model.provider == provider && &model.id == id) {
                *model = json::apply_override(model, patch)
                    .map_err(|error| format!("Provider {provider}, model {id}: {error}"))?;
            }
        }
        Ok(())
    }

    /// The auth settings of `provider`, created empty when missing.
    pub fn auth_config_mut(&mut self, provider: &str) -> &mut ProviderAuthConfig {
        self.auth_configs.entry(provider.to_string()).or_default()
    }

    /// Set the display name of `provider`.
    pub fn set_provider_name(&mut self, provider: &str, name: &str) {
        self.provider_names.insert(provider.to_string(), name.to_string());
    }

    /// Keep only the models `keep` accepts.
    pub fn retain_models(&mut self, keep: impl Fn(&Model) -> bool) {
        Arc::make_mut(&mut self.models).retain(keep);
    }

    /// Every model, including image and classifier models.
    pub fn all_models(&self) -> &[Model] {
        &self.models
    }

    /// Chat models.
    pub fn models(&self) -> Vec<&Model> {
        self.models.iter().filter(|model| is_chat_model(model)).collect()
    }

    /// Chat models whose provider has configured auth.
    pub fn available_models(&self) -> Vec<&Model> {
        self.models.iter().filter(|model| is_chat_model(model) && self.has_api_key(&model.provider)).collect()
    }

    /// Distinct provider ids in catalog order.
    pub fn providers(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut providers: Vec<String> = self
            .models
            .iter()
            .filter(|model| seen.insert(model.provider.clone()))
            .map(|model| model.provider.clone())
            .collect();
        for provider in self.auth_configs.keys() {
            if seen.insert(provider.clone()) {
                providers.push(provider.clone());
            }
        }
        providers
    }

    pub fn has_provider(&self, provider: &str) -> bool {
        self.models.iter().any(|model| model.provider == provider) || self.auth_configs.contains_key(provider)
    }

    /// Display name from `models.json`, if set.
    pub fn provider_name(&self, provider: &str) -> Option<&str> {
        self.provider_names.get(provider).map(String::as_str)
    }

    /// The chat model `provider`/`id`.
    pub fn find(&self, provider: &str, id: &str) -> Option<&Model> {
        self.models.iter().find(|model| model.provider == provider && model.id == id && is_chat_model(model))
    }

    /// `models.json` auth settings per provider, for [`crate::auth::AuthResolver`].
    pub fn auth_configs(&self) -> HashMap<String, ProviderAuthConfig> {
        self.auth_configs.clone()
    }

    /// Resolve `provider/id`, an exact id, or a case-insensitive substring of the id or name.
    pub fn resolve(&self, pattern: &str, provider: Option<&str>) -> Option<&Model> {
        let (provider, pattern) = match (provider, pattern.split_once('/')) {
            (None, Some((prefix, rest))) if self.models.iter().any(|model| model.provider == prefix) => {
                (Some(prefix), rest)
            }
            _ => (provider, pattern),
        };
        let candidates: Vec<&Model> = self
            .models
            .iter()
            .filter(|model| is_chat_model(model) && provider.is_none_or(|provider| model.provider == provider))
            .collect();
        if let Some(model) = candidates.iter().find(|model| model.id == pattern) {
            return Some(model);
        }
        let needle = pattern.to_lowercase();
        let mut matches: Vec<&Model> = candidates
            .into_iter()
            .filter(|model| model.id.to_lowercase().contains(&needle) || model.name.to_lowercase().contains(&needle))
            .collect();
        matches.sort_by_key(|model| (model.id.len(), model.id.clone()));
        matches.into_iter().next()
    }

    /// Record which providers have usable auth (from [`crate::auth::AuthResolver::check`]).
    pub fn set_configured_providers(&mut self, providers: HashSet<String>) {
        self.configured = Some(providers);
    }

    /// Synchronous API key lookup: `models.json` value (`$VAR`, `!command`, or literal), then
    /// environment. Stored `auth.json` credentials and OAuth need [`crate::auth::AuthResolver`].
    pub fn api_key(&self, provider: &str) -> Option<String> {
        let configured = self.auth_configs.get(provider).and_then(|config| config.api_key.as_deref());
        configured.and_then(resolve_config_value).or_else(|| get_env_api_key(provider))
    }

    /// Whether `provider` has usable auth. Uses the recorded configured providers when set,
    /// otherwise a `models.json` key or an environment variable, without running commands.
    pub fn has_api_key(&self, provider: &str) -> bool {
        match &self.configured {
            Some(configured) => configured.contains(provider),
            None => {
                self.auth_configs.get(provider).is_some_and(|config| config.api_key.is_some())
                    || get_env_api_key(provider).is_some()
                    || crate::env::find_env_keys(provider, None).is_some()
            }
        }
    }
}

/// Resolve a configuration value against the process environment. See
/// [`crate::auth::resolve_value::resolve_config_value`].
pub fn resolve_config_value(value: &str) -> Option<String> {
    crate::auth::resolve_value::resolve_config_value(value, None)
}

/// Whether `model` is a chat model (no `type`, or `chat`), as opposed to image or classifier models.
pub fn is_chat_model(model: &Model) -> bool {
    model.model_type.as_deref().is_none_or(|kind| kind == "chat")
}

pub use crate::simple_options::{clamp_thinking_level, supported_thinking_levels};

/// Whether two models are the same catalog entry.
pub fn models_are_equal(a: &Model, b: &Model) -> bool {
    a.provider == b.provider && a.id == b.id && a.model_type == b.model_type
}

#[cfg(test)]
#[path = "models_tests.rs"]
mod tests;
