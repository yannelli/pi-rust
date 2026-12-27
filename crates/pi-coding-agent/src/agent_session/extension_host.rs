//! Extensions in a session (upstream `bindExtensions`, `_bindExtensionCore`, `sendCustomMessage`,
//! `sendUserMessage`, and the prompt hooks): the runner and its bindings, messages and commands
//! from extensions, and the context previews boundary handlers see.

use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, RwLock};

use futures::FutureExt;
use futures::future::BoxFuture;
use pi_ai::{ContentBlock, Message, UserContent};
use serde_json::{Value, json};
use tokio::sync::watch;

use super::prompt::{RunStart, RunTrigger};
use super::{AgentSession, BashResult, PromptOptions, StreamingBehavior, lock};
use crate::extensions::convert::{prompt_options_from_json, prompt_options_to_json, user_content};
use crate::extensions::{ExtensionBindings, ExtensionRunner};
use crate::messages::{CustomMessage, CustomRole};
use crate::resources::context_entries::context_entries_from_json;
use crate::resources::{ExtensionResourcePaths, PathMetadata, SourceOrigin, SourceScope};
use crate::system_prompt::BuildSystemPromptOptions;

/// Extension state of a session.
pub(crate) struct ExtensionState {
    runner: RwLock<Option<Arc<ExtensionRunner>>>,
    /// The `session_start` event the next bind emits.
    start_event: Mutex<Value>,
    /// False while a bind runs; prompts from modes wait for it.
    bound: watch::Sender<bool>,
    /// Whether `session_start` was emitted; later binds only replace the bindings.
    started: std::sync::atomic::AtomicBool,
    pub(crate) turn_index: AtomicU64,
    /// Timestamps of assistant messages whose `turn_end` ran from `finish_turn`.
    pub(crate) dispatched: Mutex<Vec<i64>>,
    pub(crate) outcome: Mutex<&'static str>,
    /// What the mode bound, kept for extensions loaded later (reload, replacement).
    bindings: Mutex<Option<ExtensionBindings>>,
    /// Events the next bind emits after `session_start` (pi-rust `cwd_changed`).
    after_start: Mutex<Vec<Value>>,
    /// `Some` while `session_start` handlers run; holds the session a handler switches to.
    start_switch: Mutex<Option<Option<PathBuf>>>,
    /// The entry id for the message of the last `message_end`. The extension runtime puts the
    /// message object its handlers saw in that entry, as upstream entries hold that object.
    pub(crate) message_entry_id: Mutex<Option<String>>,
    /// The run of deltas whose message the extension runtime keeps a live copy of; 0 for none.
    pub(crate) mirrored_run: AtomicU64,
    /// The fields around the content that copy has, so a delta carries them only when they change.
    pub(crate) sent_meta: Mutex<Option<pi_ai::AssistantMessage>>,
}

impl Default for ExtensionState {
    fn default() -> Self {
        Self {
            runner: RwLock::default(),
            start_event: Mutex::new(json!({"type": "session_start", "reason": "startup"})),
            bound: watch::channel(true).0,
            started: std::sync::atomic::AtomicBool::new(false),
            turn_index: AtomicU64::new(0),
            dispatched: Mutex::default(),
            outcome: Mutex::new("completed"),
            bindings: Mutex::default(),
            after_start: Mutex::default(),
            start_switch: Mutex::default(),
            message_entry_id: Mutex::default(),
            mirrored_run: AtomicU64::new(0),
            sent_meta: Mutex::default(),
        }
    }
}

/// `extension:<file name>` (upstream `getExtensionSourceLabel`).
fn extension_source_label(extension_path: &str) -> String {
    if extension_path.starts_with('<') || extension_path.starts_with("builtin:") {
        return format!("extension:{}", extension_path.replace(['<', '>'], ""));
    }
    let name = std::path::Path::new(extension_path).file_name().map(|name| name.to_string_lossy().into_owned());
    let name = name.unwrap_or_default();
    let name = name.strip_suffix(".ts").or_else(|| name.strip_suffix(".js")).unwrap_or(&name).to_string();
    format!("extension:{name}")
}

fn resource_paths(found: &Value, key: &str) -> Vec<(PathBuf, PathMetadata)> {
    let entries = found[key].as_array().cloned().unwrap_or_default();
    entries
        .iter()
        .filter_map(|entry| {
            let path = entry["path"].as_str()?;
            let extension_path = entry["extensionPath"].as_str().unwrap_or_default();
            let mut metadata = PathMetadata::new(
                &extension_source_label(extension_path),
                SourceScope::Temporary,
                SourceOrigin::TopLevel,
            );
            if !extension_path.starts_with('<') {
                metadata.base_dir = std::path::Path::new(extension_path).parent().map(PathBuf::from);
            }
            Some((PathBuf::from(path), metadata))
        })
        .collect()
}

/// `cache_warming_decision` handlers: the action they settle on, when any is registered.
fn cache_warming_decider(runner: &Arc<ExtensionRunner>) -> super::CacheWarmingDecider {
    let runner = Arc::downgrade(runner);
    Arc::new(move |event: crate::cache_warmer::CacheWarmingDecisionEvent| {
        let runner = runner.upgrade().filter(|runner| runner.has_handlers("cache_warming_decision"));
        async move {
            let action = runner?.call_json("emitCacheWarmingDecision", vec![event.to_json()]).await.ok()?;
            match action.as_str()? {
                "warm" => Some(crate::cache_warmer::CacheWarmingAction::Warm),
                "stop" => Some(crate::cache_warmer::CacheWarmingAction::Stop),
                _ => None,
            }
        }
        .boxed()
    })
}

impl AgentSession {
    /// The extensions of this session, when it has any.
    pub fn extension_runner(&self) -> Option<Arc<ExtensionRunner>> {
        self.extensions.runner.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    /// Attach loaded extensions: their tools register and their actions reach this session.
    pub async fn attach_extensions(&self, runner: Arc<ExtensionRunner>) {
        let Some(this) = self.weak.upgrade() else { return };
        runner.set_session(&this);
        *self.extensions.runner.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(runner.clone());
        // Built-in tools an extension replaces leave before its tools register.
        self.install_builtin_tools();
        runner.sync_tools();
        let _ = runner.call_json("bind", Vec::new()).await;
        self.install_request_hooks(&runner);
        self.set_cache_warming_decider(Some(cache_warming_decider(&runner)));
    }

    /// The `session_start` event the next [`Self::bind_extensions`] emits.
    pub(crate) fn set_session_start_event(&self, event: Value) {
        *lock(&self.extensions.start_event) = event;
    }

    /// Bind the mode's UI and handlers, then emit `session_start`, report MCP servers nothing
    /// connects, and add resources from `resources_discover` (upstream `bindExtensions`).
    pub async fn bind_extensions(&self, bindings: ExtensionBindings) {
        crate::acp_client::host::set_ui(bindings.ui.clone(), bindings.mode);
        self.bind_extension_handlers(bindings).await;
    }

    /// [`Self::bind_extensions`] that leaves the ACP host's UI alone, for SDK child sessions.
    pub(crate) async fn bind_extension_handlers(&self, bindings: ExtensionBindings) {
        *lock(&self.extensions.bindings) = Some(bindings.clone());
        let Some(runner) = self.extension_runner() else { return };
        runner.set_bindings(bindings);
        if self.extensions.started.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        self.extensions.bound.send_replace(false);
        let event = lock(&self.extensions.start_event).clone();
        let reason = if event["reason"] == "reload" { "reload" } else { "startup" };
        let start_reason = event["reason"].as_str().unwrap_or("startup").to_string();
        *lock(&self.extensions.start_switch) = Some(None);
        runner.emit(event).await;
        let queued = lock(&self.extensions.start_switch).take().flatten();
        if let Some(path) = queued
            && self.run_start_switch(path).await
        {
            self.extensions.bound.send_replace(true);
            return;
        }
        self.emit_instructions_loaded(&runner, &start_reason);
        for event in std::mem::take(&mut *lock(&self.extensions.after_start)) {
            runner.emit_detached(event);
        }
        runner.report_unconnected_mcp();
        self.discover_extension_resources(&runner, reason).await;
        self.extensions.bound.send_replace(true);
    }

    /// An event the next bind emits right after `session_start`.
    pub(crate) fn queue_after_session_start(&self, event: Value) {
        lock(&self.extensions.after_start).push(event);
    }

    /// pi-rust `ctx.switchSession()` of `session_start` handlers: the last path queued wins.
    pub(crate) fn queue_start_switch(&self, path: PathBuf) -> Result<(), String> {
        match lock(&self.extensions.start_switch).as_mut() {
            Some(queued) => {
                *queued = Some(path);
                Ok(())
            }
            None => Err("ctx.switchSession() of an event context works only during session_start".into()),
        }
    }

    /// Switch to the session a `session_start` handler queued; true when the switch happened.
    fn run_start_switch(&self, path: PathBuf) -> BoxFuture<'_, bool> {
        async move {
            let runtime = self.extension_bindings().and_then(|bindings| bindings.runtime);
            let Some(runtime) = runtime.and_then(|runtime| runtime.upgrade()) else {
                self.notify("ctx.switchSession(): this mode cannot switch sessions", super::NotifyLevel::Warning);
                return false;
            };
            match runtime.switch_session(&path, None).await {
                Ok(result) => !result.cancelled,
                Err(error) => {
                    self.notify(&format!("ctx.switchSession(): {error:#}"), super::NotifyLevel::Error);
                    false
                }
            }
        }
        .boxed()
    }

    /// pi-rust `instructions_loaded`, one per context file of the system prompt.
    fn emit_instructions_loaded(&self, runner: &ExtensionRunner, reason: &str) {
        if !runner.has_handlers("instructions_loaded") {
            return;
        }
        let events: Vec<Value> = {
            let services = self.services();
            let loader = services.resources();
            let agent_dir = loader.options.agent_dir.clone();
            let files = &loader.resources().context_files;
            files
                .iter()
                .map(|file| {
                    let scope = if file.path.starts_with(&agent_dir) { "user" } else { "project" };
                    json!({
                        "type": "instructions_loaded",
                        "path": file.path.display().to_string(),
                        "scope": scope,
                        "reason": reason,
                    })
                })
                .collect()
        };
        for event in events {
            runner.emit_detached(event);
        }
    }

    /// What the mode last bound with [`Self::bind_extensions`].
    pub fn extension_bindings(&self) -> Option<ExtensionBindings> {
        lock(&self.extensions.bindings).clone()
    }

    /// Make prompts wait for a [`Self::bind_extensions`] that is about to start.
    pub fn mark_binding_extensions(&self) {
        if self.extension_runner().is_some() && !self.extensions.started.load(std::sync::atomic::Ordering::SeqCst) {
            self.extensions.bound.send_replace(false);
        }
    }

    /// Wait until a running [`Self::bind_extensions`] emitted `session_start`.
    pub(crate) async fn wait_extensions_bound(&self) {
        let mut receiver = self.extensions.bound.subscribe();
        let _ = receiver.wait_for(|bound| *bound).await;
    }

    async fn discover_extension_resources(&self, runner: &ExtensionRunner, reason: &str) {
        let found = if runner.has_handlers("resources_discover") {
            let cwd = json!(self.cwd().display().to_string());
            let Ok(found) = runner.call_json("emitResourcesDiscover", vec![cwd, json!(reason)]).await else { return };
            found
        } else {
            Value::Null
        };
        let paths = ExtensionResourcePaths {
            skill_paths: resource_paths(&found, "skillPaths"),
            prompt_paths: resource_paths(&found, "promptPaths"),
            theme_paths: resource_paths(&found, "themePaths"),
        };
        let entries = context_entries_from_json(&found["contextEntries"]);
        let has_paths =
            !(paths.skill_paths.is_empty() && paths.prompt_paths.is_empty() && paths.theme_paths.is_empty());
        let entries_changed = {
            let services = self.services();
            let mut loader = services.resources();
            let changed = loader.resources().context_entries != entries;
            if changed {
                loader.set_context_entries(entries);
            }
            if has_paths {
                loader.extend_resources(paths);
            }
            changed
        };
        if has_paths || entries_changed {
            self.rebuild_system_prompt();
        }
    }

    /// Use the catalog entry of the current model after providers changed.
    pub(crate) fn refresh_model_from_registry(&self) {
        let Some(model) = self.model() else { return };
        if let Some(refreshed) = self.model_runtime().get_model(&model.provider, &model.id)
            && refreshed != model
        {
            self.agent.update_state(|state| state.model = refreshed);
        }
    }

    /// `pi.sendMessage`: delivery happens now; a returned run starts a turn.
    pub(crate) fn send_extension_message(
        self: &Arc<Self>,
        message: Value,
        options: &Value,
    ) -> Result<Option<BoxFuture<'static, anyhow::Result<()>>>, String> {
        self.send_extension_message_at(message, options, self.abort_epoch())
    }

    /// [`Self::send_extension_message`] requested at abort count `epoch`: after a later abort the
    /// message joins the conversation without starting a turn.
    fn send_extension_message_at(
        self: &Arc<Self>,
        message: Value,
        options: &Value,
        epoch: u64,
    ) -> Result<Option<BoxFuture<'static, anyhow::Result<()>>>, String> {
        let raw = message.clone();
        let mut custom: CustomMessage =
            serde_json::from_value(message).map_err(|error| format!("Invalid message: {error}"))?;
        custom.timestamp = pi_ai::now_ms();
        let message = custom.clone().into_message();
        let deliver_as = options["deliverAs"].as_str();
        let trigger = options["triggerTurn"].as_bool();
        let behavior = match deliver_as {
            Some("followUp") => StreamingBehavior::FollowUp,
            _ => StreamingBehavior::Steer,
        };
        if deliver_as == Some("nextTurn") {
            lock(&self.state).pending_next_turn.push(message);
            return Ok(None);
        }
        if trigger != Some(false) && self.queue_if_running(&message, Some(behavior)) {
            return Ok(None);
        }
        if trigger == Some(true) {
            let session = self.clone();
            if self.is_compacting() || lock(&self.state).emitting_agent_settled {
                // A run now would overlap the compaction and miss its result, so the message is sent again
                // once compaction ends, as after a run (upstream issue 10982). Upstream also defers it
                // while `agent_settled` handlers run.
                let options = options.clone();
                return Ok(Some(
                    async move {
                        session.wait_while_compacting().await;
                        session.wait_while_settling().await;
                        match session.send_extension_message_at(raw, &options, epoch).map_err(anyhow::Error::msg)? {
                            Some(run) => run.await,
                            None => Ok(()),
                        }
                    }
                    .boxed(),
                ));
            }
            let options = options.clone();
            let run = async move {
                match session.start_run(&RunTrigger::Custom(custom.clone()), Some(epoch), &mut None, || {}).await? {
                    RunStart::Ended => {}
                    RunStart::Cancelled => session.append_custom_message(custom.into_message()),
                    // Another run started meanwhile, so the message joins it.
                    RunStart::Busy => {
                        let sent = session.send_extension_message_at(raw, &options, epoch);
                        if let Some(run) = sent.map_err(anyhow::Error::msg)? {
                            run.await?;
                        }
                    }
                }
                Ok(())
            };
            return Ok(Some(run.boxed()));
        }
        if !self.queue_if_running(&message, None) {
            self.append_custom_message(message);
        }
        Ok(None)
    }

    /// `pi.sendUserMessage`: a prompt from an extension (upstream `sendUserMessage`).
    /// Count a `pi.sendUserMessage` prompt as busy until the guard drops. The action returns before
    /// the prompt starts, so print mode and `ctx.waitForIdle()` wait for it (upstream issue 11238).
    pub(crate) fn begin_extension_prompt(self: &Arc<Self>) -> ExtensionPromptGuard {
        let epoch = {
            let mut state = lock(&self.state);
            state.pending_extension_prompts += 1;
            state.abort_epoch
        };
        self.notify_idle();
        ExtensionPromptGuard(self.clone(), epoch)
    }

    /// Whether a `pi.sendUserMessage` prompt or a `triggerTurn` message has not finished; the
    /// run it starts counts until it ends.
    pub(crate) fn has_pending_extension_prompts(&self) -> bool {
        lock(&self.state).pending_extension_prompts > 0
    }

    /// `epoch`: the abort count when the extension asked; a later abort cancels the prompt.
    pub(crate) async fn send_extension_user_message(
        &self,
        content: Value,
        options: &Value,
        epoch: u64,
    ) -> anyhow::Result<()> {
        let (text, images) = user_content(&content);
        let streaming_behavior = match options["deliverAs"].as_str() {
            Some("followUp") => Some(StreamingBehavior::FollowUp),
            Some("steer") => Some(StreamingBehavior::Steer),
            _ => None,
        };
        let options = PromptOptions {
            expand_prompt_templates: options["expandPromptTemplates"].as_bool().unwrap_or(false),
            images,
            streaming_behavior,
            source: Some("extension".into()),
            abort_epoch: Some(epoch),
            ..PromptOptions::default()
        };
        self.prompt_with(&text, options).await.map(|_| ())
    }

    /// Slash commands as `pi.getCommands()` lists them: extension commands, then prompt
    /// templates, then skills.
    pub fn extension_command_infos(&self) -> Value {
        let mut commands: Vec<Value> = Vec::new();
        if let Some(runner) = self.extension_runner() {
            for command in &runner.registry().commands {
                commands.push(json!({
                    "name": command.invocation_name,
                    "description": command.description,
                    "source": "extension",
                    "sourceInfo": command.source_info,
                }));
            }
        }
        let loader = self.services().resources();
        let resources = loader.resources();
        for template in &resources.prompts {
            commands.push(json!({
                "name": template.name,
                "description": template.description,
                "source": "prompt",
                "sourceInfo": template.source_info,
            }));
        }
        for skill in &resources.skills {
            commands.push(json!({
                "name": format!("skill:{}", skill.name),
                "description": skill.description,
                "source": "skill",
                "sourceInfo": skill.source_info,
            }));
        }
        Value::Array(commands)
    }

    /// `ctx.getSystemPromptOptions()`.
    pub(crate) fn extension_prompt_options(&self) -> Value {
        prompt_options_to_json(&self.effective_prompt_options())
    }

    /// Whether `text` is `/name args` for a command an extension registered, which a prompt of
    /// `text` runs (see [`Self::try_extension_command`]).
    pub(crate) fn is_extension_command(&self, text: &str) -> bool {
        let Some(body) = text.strip_prefix('/') else { return false };
        let name = body.split_once(' ').map_or(body, |(name, _)| name);
        self.extension_runner().is_some_and(|runner| runner.registry().command(name).is_some())
    }

    /// Run `/name args` when an extension registered `name`; true when it did.
    pub(crate) async fn try_extension_command(&self, text: &str) -> bool {
        let Some(runner) = self.extension_runner() else { return false };
        let body = &text[1..];
        let (name, args) = body.split_once(' ').unwrap_or((body, ""));
        if runner.registry().command(name).is_none() {
            return false;
        }
        matches!(runner.call_json("runCommand", vec![json!(name), json!(args)]).await, Ok(Value::Bool(true)))
    }

    /// Upstream `_throwIfExtensionCommand`: extension commands run, they are never queued.
    pub(crate) fn ensure_not_extension_command(&self, text: &str) -> anyhow::Result<()> {
        let Some(runner) = self.extension_runner() else { return Ok(()) };
        let body = text.strip_prefix('/').unwrap_or(text);
        let name = body.split_once(' ').map_or(body, |(name, _)| name);
        if runner.registry().command(name).is_some() {
            anyhow::bail!(
                "Extension command \"/{name}\" cannot be queued. Use prompt() or execute the command when not streaming."
            );
        }
        Ok(())
    }

    /// `input` handlers: `None` when one handled the input, else the text and images to use.
    pub(crate) async fn run_input_handlers(
        &self,
        text: &str,
        images: Vec<ContentBlock>,
        source: &str,
        behavior: Option<StreamingBehavior>,
    ) -> Option<(String, Vec<ContentBlock>)> {
        let Some(runner) = self.extension_runner().filter(|runner| runner.has_handlers("input")) else {
            return Some((text.to_string(), images));
        };
        let behavior = behavior.map(|behavior| match behavior {
            StreamingBehavior::Steer => "steer",
            StreamingBehavior::FollowUp => "followUp",
        });
        let images_json = if images.is_empty() { Value::Null } else { json!(images) };
        let args = vec![json!(text), images_json, json!(source), json!(behavior)];
        let Ok(result) = runner.call_json("emitInput", args).await else { return Some((text.to_string(), images)) };
        match result["action"].as_str() {
            Some("handled") => None,
            Some("transform") => {
                let text = result["text"].as_str().unwrap_or(text).to_string();
                let images = serde_json::from_value(result["images"].clone()).unwrap_or(images);
                Some((text, images))
            }
            _ => Some((text.to_string(), images)),
        }
    }

    /// `before_agent_start`: prompt options to run with, the tool loadout to apply, and custom
    /// messages to send along. Handlers of an ACP run see only the tools its agent can call, and
    /// the returned options keep that list, because a `systemPrompt` they set was rendered with it.
    pub(crate) async fn run_before_agent_start(
        &self,
        trigger: &RunTrigger,
        mut options: BuildSystemPromptOptions,
    ) -> (BuildSystemPromptOptions, Vec<String>, Vec<Message>) {
        let Some(runner) = self.extension_runner().filter(|runner| runner.has_handlers("before_agent_start")) else {
            let loadout = options.selected_tools.clone();
            return (options, loadout, Vec::new());
        };
        let exposed = self.acp_exposed_tools();
        let is_acp = exposed.is_some();
        let live = match exposed {
            Some(exposed) => std::mem::replace(&mut options.selected_tools, exposed),
            None => options.selected_tools.clone(),
        };
        let args = vec![trigger.event_fields(), prompt_options_to_json(&options)];
        let Ok(result) = runner.call_json("emitBeforeAgentStart", args).await else {
            return (options, live, Vec::new());
        };
        let mut edited = prompt_options_from_json(&result["systemPromptOptions"], self.cwd());
        edited.context_entries = options.context_entries.clone();
        edited.context_exposure = options.context_exposure.clone();
        // An explicit edit of `selectedTools` wins; otherwise the live loadout stays.
        let loadout = if edited.selected_tools == options.selected_tools {
            self.active_tool_names()
        } else if is_acp {
            // The handler did not see the other active tools, so its edit does not deactivate them.
            let mut names = self.active_tool_names();
            names.retain(|name| edited.selected_tools.contains(name) || !options.selected_tools.contains(name));
            names.extend(edited.selected_tools.iter().filter(|name| !options.selected_tools.contains(name)).cloned());
            names
        } else {
            edited.selected_tools.clone()
        };
        let messages = result["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|message| {
                let content =
                    serde_json::from_value(message["content"].clone()).unwrap_or(UserContent::Blocks(Vec::new()));
                CustomMessage {
                    custom_type: message["customType"].as_str().unwrap_or_default().to_string(),
                    content,
                    display: message["display"].as_bool(),
                    details: Some(message["details"].clone()).filter(|details| !details.is_null()),
                    timestamp: pi_ai::now_ms(),
                }
                .into_message()
            })
            .collect();
        (edited, loadout, messages)
    }

    /// `user_bash` handlers (`!cmd`): a result one of them produced, or the command run through
    /// the operations one supplied; `None` runs it locally. The result is not recorded yet.
    pub async fn extension_user_bash(&self, command: &str, exclude_from_context: bool) -> Option<BashResult> {
        self.extension_user_bash_with(command, exclude_from_context, &|_| {}).await
    }

    /// [`Self::extension_user_bash`] that also passes output to `on_chunk` as it arrives.
    pub async fn extension_user_bash_with(
        &self,
        command: &str,
        exclude_from_context: bool,
        on_chunk: &(dyn Fn(&str) + Send + Sync),
    ) -> Option<BashResult> {
        let runner = self.extension_runner().filter(|runner| runner.has_handlers("user_bash"))?;
        let cwd = self.session_manager().cwd().to_path_buf();
        let event = json!({
            "type": "user_bash",
            "command": command,
            "excludeFromContext": exclude_from_context,
            "cwd": cwd.display().to_string(),
        });
        let failed = |output: String| BashResult {
            output,
            exit_code: Some(1),
            cancelled: false,
            truncated: false,
            full_output_path: None,
            full_output_error: None,
        };
        let value = match runner.call_json("emitUserBash", vec![event]).await {
            Ok(value) => value,
            Err(error) => return Some(failed(error.message)),
        };
        if let Some(result) = value.get("result").filter(|result| result.is_object()) {
            return Some(BashResult {
                output: result["output"].as_str().unwrap_or_default().to_string(),
                exit_code: result["exitCode"].as_i64().map(|code| code as i32),
                cancelled: result["cancelled"].as_bool().unwrap_or(false),
                truncated: result["truncated"].as_bool().unwrap_or(false),
                full_output_path: result["fullOutputPath"].as_str().map(PathBuf::from),
                full_output_error: result["fullOutputError"].as_str().map(str::to_string),
            });
        }
        let key = value["operations"].as_u64()?;
        let cancel = tokio_util::sync::CancellationToken::new();
        let slot = {
            let mut state = lock(&self.state);
            state.next_bash += 1;
            let slot = state.next_bash;
            state.bash.push((slot, cancel.clone()));
            slot
        };
        let forward = |delta: &str| {
            on_chunk(delta);
            self.emit(&super::AgentSessionEvent::BashExecutionUpdate { id: None, delta: delta.to_string() });
        };
        let result = crate::extensions::shell::run_user_bash(&runner, key, command, &cwd, cancel, &forward).await;
        lock(&self.state).bash.retain(|(running, _)| *running != slot);
        Some(result)
    }

    /// Unload extensions after `session_shutdown` (reload, replacement, or quit).
    pub(crate) async fn shutdown_extensions(&self, reason: &str, target: Option<&str>) {
        self.emit_session_shutdown(reason, target).await;
        self.invalidate_extensions().await;
    }

    /// `session_shutdown` to the extensions (upstream `emitSessionShutdownEvent`).
    pub(crate) async fn emit_session_shutdown(&self, reason: &str, target: Option<&str>) {
        let Some(runner) = self.extension_runner() else { return };
        if runner.has_handlers("session_shutdown") {
            let mut event = json!({"type": "session_shutdown", "reason": reason});
            if let Some(target) = target {
                event["targetSessionFile"] = json!(target);
            }
            runner.emit(event).await;
        }
    }

    /// Make the extension contexts of this session stale.
    pub(crate) async fn invalidate_extensions(&self) {
        if let Some(runner) = self.extension_runner() {
            runner.invalidate(None).await;
        }
    }

    /// Unload and load the extensions again (upstream `reload`). Fails while a run or a compaction
    /// is active, whose tools and hooks still use the contexts of the loaded extensions.
    pub async fn reload_extensions(&self) -> anyhow::Result<()> {
        if self.is_streaming() {
            anyhow::bail!("Wait for the current response to finish before reloading.");
        }
        if self.is_compacting() {
            anyhow::bail!("Wait for compaction to finish before reloading.");
        }
        let old = self.extension_runner();
        let bindings = self.extension_bindings();
        let inline = old.as_ref().map(|runner| lock(&runner.inline).clone()).unwrap_or_default();
        let flags = match &old {
            Some(runner) => runner.call_json("flagValues", Vec::new()).await.unwrap_or(Value::Null),
            None => Value::Null,
        };
        self.shutdown_extensions("reload", None).await;
        if let Some(old) = &old {
            old.unregister_models();
            old.remove_tools();
            old.shutdown();
        }
        *self.extensions.runner.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        let package_error = self.reload_resources().await;
        let flags = flags.as_object().map(|flags| flags.clone().into_iter().collect()).unwrap_or_default();
        let runtime = old.as_ref().and_then(|runner| runner.requested_runtime());
        let mode = bindings.as_ref().map(|bindings| bindings.mode);
        let options =
            crate::extensions::LoadOptions { flag_values: flags, inline, runtime, mode, ..Default::default() };
        let loaded = crate::extensions::load_extensions(self.services(), &options).await;
        for diagnostic in package_error.iter().chain(&loaded.diagnostics) {
            if let Some(bindings) = &bindings
                && let Some(on_error) = &bindings.on_error
            {
                on_error(&crate::extensions::ExtensionError {
                    extension_path: "<reload>".into(),
                    event: "load".into(),
                    error: diagnostic.message.clone(),
                    stack: None,
                });
            }
        }
        if let Some(runner) = loaded.runner {
            self.attach_extensions(runner).await;
            self.set_session_start_event(json!({"type": "session_start", "reason": "reload"}));
            self.extensions.started.store(false, std::sync::atomic::Ordering::SeqCst);
            if let Some(bindings) = bindings {
                self.bind_extensions(bindings).await;
            }
        }
        Ok(())
    }
}

/// Keeps an extension prompt counted by [`AgentSession::begin_extension_prompt`], with the abort
/// count when it was requested.
pub(crate) struct ExtensionPromptGuard(Arc<AgentSession>, u64);

impl ExtensionPromptGuard {
    pub(crate) fn epoch(&self) -> u64 {
        self.1
    }
}

impl Drop for ExtensionPromptGuard {
    fn drop(&mut self) {
        {
            let mut state = lock(&self.0.state);
            state.pending_extension_prompts = state.pending_extension_prompts.saturating_sub(1);
        }
        self.0.notify_idle();
    }
}
