//! The session's extensions in the interactive mode (upstream `bindCurrentSessionExtensions`,
//! `setupExtensionShortcuts`, `showExtensionError`, and the extension renderers and commands the
//! chat and autocomplete use).

use std::rc::{Rc, Weak};
use std::sync::Arc;

use pi_tui::autocomplete::CommandEntry;
use pi_tui::{AutocompleteItem, ComponentRef, SlashCommand, component};
use serde_json::{Value, json};

use super::autocomplete::{BUILTIN_SLASH_COMMANDS, prefixed_description};
use super::components::{CustomEntryComponent, CustomEntryRenderer, CustomMessageRenderer, ThemedText};
use super::extension_ui::TuiExtensionUi;
use super::mode::InteractiveMode;
use super::renderers::{
    ToolRenderContext, ToolRenderer, ToolResultExpander, ToolResultView, format_tool_call_with_args, get_text_output,
    text,
};
use crate::extension_ui::ExtensionMode;
use crate::extensions::{ExtensionBindings, ExtensionError, ExtensionRunner, ToolRenderRequest, ToolRendererInfo};
use crate::markdown_transform::MarkdownTransformer;
use crate::messages::CustomMessage;
use crate::platform::process::NextProgram;
use crate::resources::SourceInfo;
use crate::theme::{ThemeColor, theme};

/// An extension tool renderer; parts it lacks come from the built-in renderer or the generic look.
struct JsToolRenderer {
    mode: Weak<InteractiveMode>,
    runner: std::sync::Weak<ExtensionRunner>,
    tool_name: String,
    info: ToolRendererInfo,
    builtin: Option<Rc<dyn ToolRenderer>>,
}

/// The render request of a row; registers the row's invalidator so `ui.invalidateTool` reaches it.
fn render_request(mode: &Weak<InteractiveMode>, context: &ToolRenderContext<'_>) -> ToolRenderRequest {
    if let Some(mode) = mode.upgrade()
        && let Ok(mut state) = mode.state.try_borrow_mut()
    {
        let invalidators = &mut state.extensions.tool_invalidators;
        invalidators.insert(context.tool_call_id.to_string(), context.invalidate.clone());
    }
    ToolRenderRequest {
        tool_call_id: context.tool_call_id.to_string(),
        args: context.args.clone(),
        cwd: context.cwd.display().to_string(),
        execution_started: context.execution_started,
        args_complete: context.args_complete,
        is_partial: context.is_partial,
        expanded: context.expanded,
        show_images: context.show_images,
        is_error: context.is_error,
        duration_ms: context.duration_ms,
        output_pad: context.output_pad,
    }
}

fn result_value(result: &ToolResultView) -> Value {
    json!({"content": result.content, "details": result.details, "isError": result.is_error})
}

impl JsToolRenderer {
    fn request(&self, context: &ToolRenderContext<'_>) -> ToolRenderRequest {
        render_request(&self.mode, context)
    }
}

/// The extensions' expanded bodies of tool results (`registerToolResultExpander`).
struct JsToolResultExpander {
    mode: Weak<InteractiveMode>,
    runner: std::sync::Weak<ExtensionRunner>,
}

impl ToolResultExpander for JsToolResultExpander {
    fn expand(
        &self,
        tool_name: &str,
        result: &ToolResultView,
        context: &mut ToolRenderContext<'_>,
    ) -> Option<(ComponentRef, usize)> {
        let runner = self.runner.upgrade()?;
        let value = result_value(result);
        let max_height = runner.tool_result_expansion(tool_name, &value)?;
        let request = render_request(&self.mode, context);
        let body = runner.render_tool_result_expanded(tool_name, &value, &request)?;
        Some((component(body), max_height))
    }
}

impl ToolRenderer for JsToolRenderer {
    fn self_shell(&self) -> bool {
        self.info.self_shell
    }

    fn render_call(&self, context: &mut ToolRenderContext<'_>) -> ComponentRef {
        let runner = self.runner.upgrade().filter(|_| self.info.call);
        let request = self.request(context);
        if let Some(js) = runner.and_then(|runner| runner.render_tool_call(&self.tool_name, &request)) {
            return component(js);
        }
        match &self.builtin {
            Some(builtin) => builtin.render_call(context),
            None => text(&format_tool_call_with_args(&self.tool_name, context.args, context.expanded)),
        }
    }

    fn render_result(&self, result: &ToolResultView, context: &mut ToolRenderContext<'_>) -> Option<ComponentRef> {
        let runner = self.runner.upgrade().filter(|_| self.info.result);
        let request = self.request(context);
        let value = result_value(result);
        if let Some(js) = runner.and_then(|runner| runner.render_tool_result(&self.tool_name, &value, &request)) {
            return Some(component(js));
        }
        if let Some(builtin) = &self.builtin {
            return builtin.render_result(result, context);
        }
        let output = get_text_output(result, context.show_images);
        (!output.is_empty()).then(|| text(&theme().fg(ThemeColor::ToolOutput, &output)))
    }

    fn refresh_call_after_result(&self) -> bool {
        self.info.call || self.builtin.as_ref().is_some_and(|builtin| builtin.refresh_call_after_result())
    }
}

impl InteractiveMode {
    pub(super) fn extension_ui(&self) -> Arc<TuiExtensionUi> {
        Arc::new(TuiExtensionUi::new(&self.bridge, self.state.borrow().extensions.mirror.clone()))
    }

    /// What the extensions of every session of this mode bind to.
    fn extension_bindings(&self) -> ExtensionBindings {
        let bridge = Arc::downgrade(&self.bridge);
        let (shutdown, abort, reload, errors) = (bridge.clone(), bridge.clone(), bridge.clone(), bridge);
        ExtensionBindings {
            ui: self.extension_ui(),
            mode: ExtensionMode::Tui,
            runtime: Some(Arc::downgrade(&self.runtime)),
            shutdown: Some(Arc::new(move |next| {
                if let Some(bridge) = shutdown.upgrade() {
                    bridge.call(move |mode| mode.request_extension_shutdown(next));
                }
            })),
            abort: Some(Arc::new(move || {
                if let Some(bridge) = abort.upgrade() {
                    bridge.call(|mode| {
                        mode.restore_queued_messages_to_editor(true, None);
                    });
                }
            })),
            reload: Some(Arc::new(move || {
                let (done, finished) = tokio::sync::oneshot::channel();
                // A closed UI drops the call, and `done` with it.
                drop(reload.upgrade().map(|bridge| bridge.call_and_wait(move |mode| mode.reload(done))));
                Box::pin(async move { finished.await.unwrap_or_default() })
            })),
            on_error: Some(Arc::new(move |error: &ExtensionError| {
                let error = error.clone();
                if let Some(bridge) = errors.upgrade() {
                    bridge.call(move |mode| mode.show_extension_error(&error));
                }
            })),
        }
    }

    /// Bind the current session's extensions to this UI; prompts wait until `session_start` ran.
    pub(super) fn bind_current_extensions(&self) {
        let session = self.session();
        let mirror = self.state.borrow().extensions.mirror.clone();
        mirror.set_editor_actions(self.editor.action_ids());
        self.sync_extension_mirror();
        session.mark_binding_extensions();
        let bindings = self.extension_bindings();
        let bridge = self.bridge.clone();
        tokio::spawn(async move {
            session.bind_extensions(bindings).await;
            bridge.call(|mode| mode.after_extensions_bound());
        });
    }

    /// Commands and shortcuts of freshly bound extensions.
    pub(super) fn after_extensions_bound(&self) {
        if self.state.borrow().shutting_down {
            return;
        }
        self.setup_autocomplete_provider();
        self.setup_extension_shortcuts();
        self.finish_startup_input();
        self.request_render();
        self.resume_acp_session();
    }

    /// The handler is there even without shortcuts, because an extension may register one later.
    fn setup_extension_shortcuts(&self) {
        if self.session().extension_runner().is_none() {
            return self.editor.set_on_extension_shortcut(None);
        }
        let weak = self.weak.clone();
        self.editor.set_on_extension_shortcut(Some(Rc::new(move |data: &str| {
            let Some(mode) = weak.upgrade() else { return false };
            let runner = mode.session().extension_runner();
            runner.is_some_and(|runner| runner.dispatch_shortcut(data, || mode.editor.get_text().is_empty()))
        })));
    }

    /// `ctx.shutdown()`: quit now when idle, else once the agent settles.
    fn request_extension_shutdown(&self, next: Option<NextProgram>) {
        self.extensions_state().shutdown_next = next;
        if self.session().is_streaming() {
            self.extensions_state().shutdown_requested = true;
        } else {
            self.request_shutdown();
        }
    }

    pub(super) fn check_shutdown_requested(&self) {
        if self.state.borrow().extensions.shutdown_requested {
            self.request_shutdown();
        }
    }

    pub(super) fn show_extension_error(&self, error: &ExtensionError) {
        let message = format!("Extension \"{}\" error: {}", error.extension_path, error.error);
        self.add_to_chat(component(ThemedText::new(move || theme().fg(ThemeColor::Error, &message), 1, 0)));
        let stack: Vec<String> =
            error.stack.iter().flat_map(|stack| stack.lines().skip(1)).map(str::to_string).collect();
        if !stack.is_empty() {
            let render = move || {
                let lines = stack.iter().map(|line| theme().fg(ThemeColor::Dim, &format!("  {}", line.trim())));
                lines.collect::<Vec<_>>().join("\n")
            };
            self.add_to_chat(component(ThemedText::new(render, 1, 0)));
        }
        self.request_render();
    }

    /// Whether an extension registered `/<name>`.
    pub(super) fn has_extension_command(&self, name: &str) -> bool {
        self.session().extension_runner().is_some_and(|runner| runner.registry().command(name).is_some())
    }

    /// Commands extensions registered, except those named like a built-in one. An extension's `/clear` replaces
    /// the built-in one, which upstream pi does not have.
    pub(super) fn extension_slash_commands(&self) -> Vec<CommandEntry> {
        let Some(runner) = self.session().extension_runner() else { return Vec::new() };
        let commands = runner.registry().commands.clone();
        let mcp = self.session().builtin_extension_enabled("mcp");
        let builtin = |name: &str| {
            name != "clear"
                && BUILTIN_SLASH_COMMANDS.iter().any(|(builtin, _, _)| *builtin == name && (name != "mcp" || mcp))
        };
        commands
            .into_iter()
            .filter(|command| !builtin(&command.name))
            .map(|command| {
                let mut entry = SlashCommand::new(command.invocation_name.clone(), None);
                let description = command.description.clone().unwrap_or_default();
                entry.description = match serde_json::from_value::<SourceInfo>(command.source_info.clone()) {
                    Ok(source) => prefixed_description(&description, &source),
                    Err(_) => command.description.clone(),
                };
                if command.has_completions {
                    let (runner, name) = (Arc::downgrade(&runner), command.invocation_name.clone());
                    entry = entry.with_async_argument_completions(move |prefix| {
                        let (runner, name, prefix) = (runner.upgrade(), name.clone(), prefix.to_string());
                        Box::pin(async move {
                            let items = runner?.command_completions(&name, &prefix).await?;
                            Some(items.iter().filter_map(autocomplete_item).collect())
                        })
                    });
                }
                entry.into()
            })
            .collect()
    }

    /// The renderer of a custom message type an extension registered one for.
    pub(super) fn extension_message_renderer(&self, message: &CustomMessage) -> Option<CustomMessageRenderer> {
        let runner =
            self.session().extension_runner().filter(|runner| runner.has_message_renderer(&message.custom_type))?;
        let mut value = serde_json::to_value(message).ok()?;
        value["role"] = json!("custom");
        let (runner, custom_type) = (Arc::downgrade(&runner), message.custom_type.clone());
        Some(Rc::new(move |expanded: bool, output_pad: usize| {
            let js = runner.upgrade()?.render_message(&custom_type, &value, expanded, output_pad)?;
            Some(component(js) as ComponentRef)
        }))
    }

    /// A `custom` entry drawn by its extension renderer, before the streaming message if one
    /// is open (upstream `addCustomEntryToChat`).
    pub(super) fn add_custom_entry_to_chat(&self, entry: &Value) {
        let custom_type = entry["customType"].as_str().unwrap_or_default();
        let Some(runner) = self.session().extension_runner().filter(|runner| runner.has_entry_renderer(custom_type))
        else {
            return;
        };
        let (runner, value) = (Arc::downgrade(&runner), entry.clone());
        let renderer: CustomEntryRenderer = Rc::new(move |expanded: bool| {
            let Some(runner) = runner.upgrade() else { return Ok(None) };
            Ok(runner.render_entry(&value, expanded)?.map(|js| component(js) as ComponentRef))
        });
        let (expanded, pad) = {
            let state = self.state.borrow();
            (state.tool_output_expanded, state.output_pad)
        };
        let mut drawn = CustomEntryComponent::new(custom_type, renderer, pad);
        drawn.set_expanded(expanded);
        if !drawn.has_content() {
            return;
        }
        let drawn = pi_tui::component(drawn);
        let streaming = self.state.borrow().streaming_component.clone();
        let mut chat = self.ui.chat.borrow_mut();
        let index = streaming.and_then(|streaming| {
            chat.children.iter().position(|child| std::ptr::addr_eq(Rc::as_ptr(child), Rc::as_ptr(&streaming)))
        });
        match index {
            Some(index) => chat.children.insert(index, drawn),
            None => chat.children.push(drawn),
        }
    }

    /// An extension's renderer for `tool_name`, over the built-in one.
    pub(super) fn extension_tool_renderer(&self, tool_name: &str) -> Option<Rc<dyn ToolRenderer>> {
        let runner = self.session().extension_runner()?;
        let info = runner.tool_renderer_info(tool_name)?;
        Some(Rc::new(JsToolRenderer {
            mode: self.weak.clone(),
            runner: Arc::downgrade(&runner),
            tool_name: tool_name.to_string(),
            info,
            builtin: super::renderers::builtin_renderer(tool_name),
        }))
    }

    /// The expander of tool results, when an extension registered one.
    pub(super) fn extension_result_expander(&self) -> Option<Rc<dyn ToolResultExpander>> {
        let runner = self.session().extension_runner()?;
        if runner.registry().tool_result_expanders == 0 {
            return None;
        }
        Some(Rc::new(JsToolResultExpander { mode: self.weak.clone(), runner: Arc::downgrade(&runner) }))
    }

    pub(super) fn extension_markdown_transformers(&self) -> Vec<MarkdownTransformer> {
        self.session().extension_runner().and_then(|runner| runner.markdown_transformer()).into_iter().collect()
    }
}

/// An `AutocompleteItem` from its JSON form.
fn autocomplete_item(value: &Value) -> Option<AutocompleteItem> {
    let item_value = value["value"].as_str()?;
    let label = value["label"].as_str().unwrap_or(item_value);
    let item = AutocompleteItem::new(item_value, label);
    Some(match value["description"].as_str() {
        Some(description) => item.with_description(description),
        None => item,
    })
}
