//! Extensions and the session they act on: loading the extensions resources list, the registry
//! snapshot and the tools it registers, MCP servers, and event emission.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use pi_agent::SharedTool;
use pi_js::JsBackend;
use serde_json::{Value, json};

use super::inline::{InlineExtension, inline_path};
use super::loader::{self, LoadEntry};
use super::registry::Registry;
use super::runner::{ExtensionError, ExtensionRunner, RUNTIME_LOAD_ERROR_PATH};
use super::tool::ExtensionTool;
use crate::agent_session::{AgentSessionServices, RuntimeDiagnostic, ToolSource, lock};

/// What [`load_extensions`] loads besides the resources list.
#[derive(Clone, Default)]
pub struct LoadOptions {
    /// Values of extension flags (`--name value` on the command line).
    pub flag_values: BTreeMap<String, Value>,
    /// Extensions supplied by the host program, loaded before the files.
    pub inline: Vec<Arc<dyn InlineExtension>>,
    /// Files to load in place of the resources list.
    pub entries: Option<Vec<LoadEntry>>,
    /// `--extension-runtime`; `None` reads `PI_EXTENSION_RUNTIME`, then the settings.
    pub runtime: Option<super::backend::ExtensionRuntime>,
    /// The mode the session binds the extensions in, when known before they load.
    pub mode: Option<crate::extension_ui::ExtensionMode>,
}

#[derive(Default)]
pub struct LoadedExtensions {
    /// `None` when there is nothing to load.
    pub runner: Option<Arc<ExtensionRunner>>,
    pub diagnostics: Vec<RuntimeDiagnostic>,
}

/// Load the extensions of `services` (`-e`, settings, packages, `.pi/extensions` when trusted)
/// and register their providers; attach the runner to the session created next.
pub async fn load_extensions(services: &AgentSessionServices, options: &LoadOptions) -> LoadedExtensions {
    load_extensions_after(services, options, LoadedExtensions::default()).await
}

/// [`load_extensions`] that keeps what `first` loaded, such as the `project_trust` pass over the
/// extensions that need no project trust, and loads only the rest (upstream
/// `loadFinalExtensionSet`). `services` must share the model runtime of `first`; otherwise, or
/// when the extensions need another engine, `first` shuts down and everything loads again.
pub async fn load_extensions_after(
    services: &AgentSessionServices,
    options: &LoadOptions,
    first: LoadedExtensions,
) -> LoadedExtensions {
    let entries = match &options.entries {
        Some(entries) => entries.clone(),
        None => loader::load_entries(&services.resources().resources().extensions),
    };
    let empty = entries.is_empty() && options.inline.is_empty();
    if let Some(runner) = first.runner {
        if !empty && can_extend(&runner, services, options, &entries) {
            return extend(runner, services, options, &entries, first.diagnostics).await;
        }
        runner.unregister_models();
        runner.shutdown();
    }
    if empty {
        return LoadedExtensions::default();
    }
    crate::diagnostics::reset_timings(crate::diagnostics::timings::EXTENSIONS);
    let (started, mut diagnostics) = super::backend::start_runner(services, options.runtime, &entries).await;
    let runner = match started {
        Ok(runner) => runner,
        Err(error) => {
            diagnostics.push(RuntimeDiagnostic::error(format!("Failed to start the extension host: {error:#}")));
            return LoadedExtensions { runner: None, diagnostics };
        }
    };
    if let Some(mode) = options.mode {
        runner.set_load_mode(mode);
    }
    runner.load_inline(&options.inline).await;
    runner.load_entries(&entries).await;
    finish_load(runner, services, options, diagnostics, 0).await
}

/// Whether the runner of an earlier pass can take the rest of `entries`: same cwd and model
/// runtime, the engine a new load would pick, and no failed load call.
fn can_extend(
    runner: &ExtensionRunner,
    services: &AgentSessionServices,
    options: &LoadOptions,
    entries: &[LoadEntry],
) -> bool {
    let (runtime, _) = super::backend::requested_runtime(services, options.runtime);
    runner.cwd() == services.cwd
        && Arc::ptr_eq(runner.model_runtime(), &services.model_runtime)
        && super::backend::wants_node_backend(runtime, entries) == matches!(runner.backend(), JsBackend::Node { .. })
        && !runner.load_errors().iter().any(|error| error.path == RUNTIME_LOAD_ERROR_PATH)
}

/// Load what `runner` has not tried yet, then order its extensions as `entries` and drop the
/// ones `entries` left out, as a single load would have.
async fn extend(
    runner: Arc<ExtensionRunner>,
    services: &AgentSessionServices,
    options: &LoadOptions,
    entries: &[LoadEntry],
    diagnostics: Vec<RuntimeDiagnostic>,
) -> LoadedExtensions {
    // The time since the first pass went to other work, such as the trust prompt.
    crate::diagnostics::resume_timings(crate::diagnostics::timings::EXTENSIONS);
    let reported = runner.load_errors();
    let tried: HashSet<String> =
        runner.extension_paths().into_iter().chain(reported.iter().map(|error| error.path.clone())).collect();
    let inline: Vec<_> =
        options.inline.iter().filter(|extension| !tried.contains(&inline_path(extension.as_ref()))).cloned().collect();
    runner.load_inline(&inline).await;
    let rest: Vec<LoadEntry> = entries.iter().filter(|entry| !tried.contains(&entry.path)).cloned().collect();
    runner.load_entries(&rest).await;
    let order: Vec<String> = options
        .inline
        .iter()
        .map(|extension| inline_path(extension.as_ref()))
        .chain(entries.iter().map(|entry| entry.path.clone()))
        .collect();
    let _ = runner.call_json("arrange", vec![json!(order)]).await;
    finish_load(runner, services, options, diagnostics, reported.len()).await
}

/// Set the flags, register providers, and report the load errors after the first `reported`.
async fn finish_load(
    runner: Arc<ExtensionRunner>,
    services: &AgentSessionServices,
    options: &LoadOptions,
    mut diagnostics: Vec<RuntimeDiagnostic>,
    reported: usize,
) -> LoadedExtensions {
    for (name, value) in &options.flag_values {
        let _ = runner.call_json("setFlag", vec![json!(name), value.clone()]).await;
    }
    let _ = runner.call_json("bindModels", Vec::new()).await;
    // Registered providers and virtual models started offline refreshes; list their models.
    services.model_runtime.wait_for_offline_refreshes().await;
    diagnostics.extend(runner.load_errors().into_iter().skip(reported).map(|error| {
        RuntimeDiagnostic::error(format!("Failed to load extension \"{}\": {}", error.path, error.error))
    }));
    LoadedExtensions { runner: Some(runner), diagnostics }
}

impl ExtensionRunner {
    /// Store the registry JavaScript published; tool changes reach the bound session.
    pub(crate) fn apply_registry(&self, value: Value) {
        let Ok(registry) = serde_json::from_value::<Registry>(value) else { return };
        let tools_changed = {
            let mut current = self.registry.write().unwrap_or_else(|poisoned| poisoned.into_inner());
            let changed = current.tools != registry.tools;
            *current = registry;
            changed
        };
        if tools_changed {
            self.sync_tools();
        }
    }

    /// Register the tools of every extension with the session, replacing earlier ones.
    pub(crate) fn sync_tools(&self) {
        let Some(session) = self.session() else { return };
        let registry = self.registry().clone();
        let mut by_path: BTreeMap<String, Vec<SharedTool>> = BTreeMap::new();
        let this = self.this();
        for descriptor in &registry.tools {
            let tool: SharedTool = Arc::new(ExtensionTool::new(&this, descriptor.clone()));
            by_path.entry(descriptor.extension_path.clone()).or_default().push(tool);
        }
        for (path, tools) in self.inline_tools() {
            by_path.entry(path).or_default().extend(tools);
        }
        let paths: BTreeSet<String> = {
            let mut known = lock(&self.tool_paths);
            known.extend(by_path.keys().cloned());
            known.clone()
        };
        for path in paths {
            let tools = by_path.remove(&path).unwrap_or_default();
            let source = ToolSource::extension(path.clone(), registry.source_of(&path));
            session.replace_source_tools(tools, &source);
        }
    }

    /// Remove this runner's tools from its session, before it shuts down for a reload.
    pub(crate) fn remove_tools(&self) {
        let Some(session) = self.session() else { return };
        let registry = self.registry().clone();
        let paths = std::mem::take(&mut *lock(&self.tool_paths));
        for path in paths {
            let source = ToolSource::extension(path.clone(), registry.source_of(&path));
            session.replace_source_tools(Vec::new(), &source);
        }
    }

    /// Run the handlers of `event`; the result is what `session_before_*` handlers returned.
    pub async fn emit(&self, event: Value) -> Value {
        let kind = event["type"].as_str().unwrap_or_default().to_string();
        if !self.has_handlers(&kind) {
            return Value::Null;
        }
        if kind != "notification" {
            return self.call_json("emit", vec![event]).await.unwrap_or(Value::Null);
        }
        self.notifying.store(true, std::sync::atomic::Ordering::SeqCst);
        let result = self.call_json("emit", vec![event]).await.unwrap_or(Value::Null);
        self.notifying.store(false, std::sync::atomic::Ordering::SeqCst);
        result
    }

    /// pi-rust `notification` for a notice from `source` (`extension` or `pi`); `extension` is
    /// the path of the extension that sent it, when known.
    pub(crate) fn emit_notification(&self, message: &str, level: &str, source: &str, extension: Option<&str>) {
        if self.notifying.load(std::sync::atomic::Ordering::SeqCst) || !self.has_handlers("notification") {
            return;
        }
        let mut event = json!({"type": "notification", "message": message, "level": level, "source": source});
        if let Some(extension) = extension {
            event["extension"] = json!(extension);
        }
        self.emit_detached(event);
    }

    /// Emit without waiting, for events upstream does not await.
    pub fn emit_detached(&self, event: Value) {
        let kind = event["type"].as_str().unwrap_or_default();
        if !self.has_handlers(kind) {
            return;
        }
        let Ok(handle) = tokio::runtime::Handle::try_current() else { return };
        // One queue keeps the order events happened in, as upstream's single event loop does.
        let sender = self.detached.get_or_init(|| {
            let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel::<Value>();
            let weak = Arc::downgrade(&self.this());
            handle.spawn(async move {
                while let Some(event) = receiver.recv().await {
                    let Some(runner) = weak.upgrade() else { break };
                    runner.emit(event).await;
                }
            });
            sender
        });
        let _ = sender.send(event);
    }

    /// Servers registered while nothing connects them become extension errors.
    pub(crate) fn report_unconnected_mcp(&self) {
        if self.has_handlers("mcp_servers_change") {
            return;
        }
        if self.session().is_some_and(|session| session.builtin_extension_enabled("mcp")) {
            return;
        }
        for (extension_path, error) in self.mcp.take_unconnected_reports() {
            self.emit_error(ExtensionError { extension_path, event: "register_mcp_server".into(), error, stack: None });
        }
    }

    /// `mcp_servers_change` after every registry change, once bound.
    pub(crate) fn watch_mcp_servers(&self) {
        let weak = self.weak();
        self.mcp.subscribe(move || {
            let Some(runner) = weak.upgrade() else { return };
            if runner.session().is_none() {
                return;
            }
            runner.emit_detached(json!({"type": "mcp_servers_change", "servers": runner.mcp_servers_json()}));
            runner.report_unconnected_mcp();
        });
    }

    /// `pi.getMcpServers()`.
    pub(crate) fn mcp_servers_json(&self) -> Value {
        let servers: Vec<Value> = self
            .mcp
            .list()
            .into_iter()
            .map(|server| json!({"name": server.name, "config": server.config, "extensionPath": server.extension_path}))
            .collect();
        Value::Array(servers)
    }
}
