//! Extensions and the session they act on: loading the extensions resources list, the registry
//! snapshot and the tools it registers, MCP servers, and event emission.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use pi_agent::SharedTool;
use serde_json::{Value, json};

use super::backend::RunnerSelection;
use super::inline::InlineExtension;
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
    selection: RunnerSelection,
    /// What the runner loaded, in order.
    inline: Vec<Arc<dyn InlineExtension>>,
    entries: Vec<LoadEntry>,
    /// Whether the flags and the providers of the extensions were applied.
    finished: bool,
}

/// Load the extensions of `services` (`-e`, settings, packages, `.pi/extensions` when trusted)
/// and register their providers; attach the runner to the session created next.
pub async fn load_extensions(services: &AgentSessionServices, options: &LoadOptions) -> LoadedExtensions {
    load_extensions_after(services, options, LoadedExtensions::default()).await
}

/// [`load_extensions`] that leaves the flags and the providers of the extensions to a
/// [`load_extensions_after`] that continues it, such as the `project_trust` pass over the
/// extensions that need no project trust (upstream `loadProjectTrustExtensions`). Its load
/// errors are reported there too.
pub async fn load_extensions_unfinished(services: &AgentSessionServices, options: &LoadOptions) -> LoadedExtensions {
    start_and_load(services, options, LoadedExtensions::default()).await
}

/// [`load_extensions`] that keeps the runner of `first`, an unfinished load (upstream
/// `preTrustExtensions`), when the backend stays the same and every loaded file remains. Then only
/// the other files load, and the extensions take the order of the list. Flag defaults, providers,
/// and MCP servers keep the order the files loaded in, as in upstream `loadFinalExtensionSet`.
/// Otherwise `first` shuts down and everything loads again. `services` must share the model
/// runtime of `first`.
pub async fn load_extensions_after(
    services: &AgentSessionServices,
    options: &LoadOptions,
    first: LoadedExtensions,
) -> LoadedExtensions {
    load_with_flags(services, options, first, &options.flag_values).await
}

/// Loaders may see raw flags before registration. Only apply validated flags to the runtime.
pub(crate) async fn load_with_flags(
    services: &AgentSessionServices,
    options: &LoadOptions,
    first: LoadedExtensions,
    flags: &BTreeMap<String, Value>,
) -> LoadedExtensions {
    let mut loaded = start_and_load(services, options, first).await;
    let Some(runner) = &loaded.runner else { return loaded };
    for (name, value) in flags {
        let _ = runner.call_json("setFlag", vec![json!(name), value.clone()]).await;
    }
    let _ = services.model_runtime.bind_extension_models(runner.call_json("bindModels", Vec::new())).await;
    runner.add_conflicts().await;
    if loaded.selection.wants_node {
        super::backend::report_engine(runner.js().node_version(), &loaded.entries, &mut loaded.diagnostics);
    }
    loaded.diagnostics.extend(runner.load_errors().into_iter().map(|error| {
        RuntimeDiagnostic::error(format!("Failed to load extension \"{}\": {}", error.path, error.error))
    }));
    loaded.finished = true;
    loaded
}

fn load_entries_of(services: &AgentSessionServices, options: &LoadOptions) -> Vec<LoadEntry> {
    match &options.entries {
        Some(entries) => entries.clone(),
        None => loader::load_entries(&services.resources().resources().extensions),
    }
}

/// Recheck the backend with the entries this pass is allowed to load.
async fn start_and_load(
    services: &AgentSessionServices,
    options: &LoadOptions,
    mut first: LoadedExtensions,
) -> LoadedExtensions {
    let entries = load_entries_of(services, options);
    if let Some(runner) = &first.runner
        && !can_continue(&first, runner, services, options, &entries)
    {
        runner.unregister_models();
        runner.shutdown();
        first = LoadedExtensions::default();
    }
    if entries.is_empty() && options.inline.is_empty() {
        return LoadedExtensions::default();
    }
    if first.runner.is_some() {
        crate::diagnostics::resume_timings(crate::diagnostics::timings::EXTENSIONS);
    } else {
        crate::diagnostics::reset_timings(crate::diagnostics::timings::EXTENSIONS);
    }
    let (started, mut diagnostics) =
        first.selection.start(services, options.runtime, &entries, first.runner.as_ref()).await;
    if let Some(runner) = &first.runner {
        if started.as_ref().is_ok_and(|next| Arc::ptr_eq(runner, next)) {
            let rest: Vec<_> = entries.iter().filter(|entry| !first.entries.contains(entry)).cloned().collect();
            runner.load_batch(&rest, options).await;
            runner.order_extensions(&entries).await;
            return LoadedExtensions { entries, diagnostics, ..first };
        }
        runner.unregister_models();
        runner.shutdown();
    }
    let runner = match started {
        Ok(runner) => runner,
        Err(error) => {
            diagnostics.push(RuntimeDiagnostic::error(format!("Failed to start the extension host: {error:#}")));
            return LoadedExtensions { diagnostics, ..LoadedExtensions::default() };
        }
    };
    if let Some(mode) = options.mode {
        runner.set_load_mode(mode);
    }
    runner.load_inline(&options.inline).await;
    runner.load_prefetched(&entries, Some(options)).await;
    runner.end_prefetch();
    LoadedExtensions { runner: Some(runner), diagnostics, inline: options.inline.clone(), entries, ..first }
}

/// Whether `runner` of `first` can take the rest of `entries`: `first` is unfinished, loaded the
/// same inline extensions and only files that `entries` has unchanged, in the same mode and with
/// the same requested runtime, cwd and model runtime, and no load call failed. Two entries with
/// one path, such as native programs of the same name, cannot be told apart once they are loaded.
fn can_continue(
    first: &LoadedExtensions,
    runner: &ExtensionRunner,
    services: &AgentSessionServices,
    options: &LoadOptions,
    entries: &[LoadEntry],
) -> bool {
    let same_inline = first.inline.len() == options.inline.len()
        && first.inline.iter().zip(&options.inline).all(|(loaded, wanted)| Arc::ptr_eq(loaded, wanted));
    let distinct =
        |list: &[LoadEntry]| list.iter().map(|entry| &entry.path).collect::<BTreeSet<_>>().len() == list.len();
    !first.finished
        && same_inline
        && first.entries.iter().all(|entry| entries.contains(entry))
        && distinct(&first.entries)
        && distinct(entries)
        && runner.load_mode() == options.mode
        && runner.requested_runtime() == options.runtime
        && runner.cwd() == services.cwd
        && Arc::ptr_eq(runner.model_runtime(), &services.model_runtime)
        && !runner.load_errors().iter().any(|error| error.path == RUNTIME_LOAD_ERROR_PATH)
}

impl ExtensionRunner {
    /// Store the registry JavaScript published; tool changes reach the bound session.
    pub(crate) fn apply_registry(&self, value: Value) {
        let Ok(registry) = serde_json::from_value::<Registry>(value) else { return };
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);
        let mut views_changed = false;
        let tools_changed = {
            let mut current = self.registry.write().unwrap_or_else(|poisoned| poisoned.into_inner());
            let changed = current.tools != registry.tools;
            if current.transcript_views != registry.transcript_views {
                let generation = if registry.transcript_views.is_empty() {
                    0
                } else {
                    NEXT_GENERATION.fetch_add(1, Ordering::Relaxed)
                };
                self.transcript_generation.store(generation, Ordering::Release);
                views_changed = true;
            }
            *current = registry;
            changed
        };
        if views_changed {
            self.bindings().ui.transcript_views_changed();
        }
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
