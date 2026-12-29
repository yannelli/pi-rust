//! `ctx.ui` in the interactive mode (upstream `createExtensionUIContext`). Extensions call
//! [`TuiExtensionUi`] from any thread: each call runs on the UI thread through the event bridge,
//! and reads come from a mirror the UI loop refreshes.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use async_trait::async_trait;
use pi_tui::program_status::{BlockedKind, ProgramState};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::bridge::EventBridge;
use super::extension_view::Widget;
use super::mode::InteractiveMode;
use super::status::dialog_blocked_status;
use crate::extension_ui::{
    ChatStyle, DialogOptions, ExtensionUi, NotifyType, ThemeInfo, WidgetPlacement, WorkingIndicatorOptions,
};
use crate::extensions::{ComponentFactory, CustomRequest};
use crate::interactive_components::{ExternalEditorResult, edit_in_external_editor};

#[derive(Default)]
struct CursorState {
    enabled: bool,
    pending: usize,
}

/// UI state extensions read without waiting for the UI thread.
#[derive(Default)]
pub(super) struct UiMirror {
    pub editor_text: Mutex<String>,
    pub editor_event_pending: AtomicBool,
    pub tools_expanded: AtomicBool,
    pub fullscreen: AtomicBool,
    cursor: Mutex<CursorState>,
    pub size: Mutex<(u16, u16)>,
    pub git_branch: Mutex<Option<String>>,
    pub statuses: Mutex<BTreeMap<String, String>>,
    pub provider_count: AtomicUsize,
    pub session_stats: Mutex<Value>,
    pub run_state: Mutex<&'static str>,
    pub editor_actions: Mutex<Vec<String>>,
    pub overlays: Mutex<std::collections::HashMap<u64, super::extension_overlay::OverlayMirror>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl UiMirror {
    pub fn set_overlay(&self, id: u64, state: Option<super::extension_overlay::OverlayMirror>) {
        match state {
            Some(state) => lock(&self.overlays).insert(id, state),
            None => lock(&self.overlays).remove(&id),
        };
    }

    fn overlay(&self, id: u64) -> Option<super::extension_overlay::OverlayMirror> {
        lock(&self.overlays).get(&id).cloned()
    }

    pub fn sync_cursor(&self, enabled: bool) {
        let mut cursor = lock(&self.cursor);
        if cursor.pending == 0 {
            cursor.enabled = enabled;
        }
    }

    pub fn editor_text(&self) -> String {
        lock(&self.editor_text).clone()
    }

    pub fn set_editor_text(&self, text: &str) {
        *lock(&self.editor_text) = text.to_string();
    }

    /// Returns whether the size changed.
    pub fn set_size(&self, columns: usize, rows: usize) -> bool {
        let size = (columns.min(u16::MAX as usize) as u16, rows.min(u16::MAX as usize) as u16);
        std::mem::replace(&mut *lock(&self.size), size) != size
    }

    pub fn set_footer(&self, branch: Option<String>, statuses: &BTreeMap<String, String>, providers: usize) {
        *lock(&self.git_branch) = branch;
        *lock(&self.statuses) = statuses.clone();
        self.provider_count.store(providers, Ordering::SeqCst);
    }

    pub fn set_editor_actions(&self, actions: Vec<String>) {
        *lock(&self.editor_actions) = actions;
    }

    pub fn set_run_footer(&self, session_stats: Value, run_state: &'static str) {
        *lock(&self.session_stats) = session_stats;
        *lock(&self.run_state) = run_state;
    }
}

/// `data` as written for `ctx.ui.writeTerminal`: wrapped for tmux when asked and inside tmux.
pub(super) fn terminal_bytes(data: &str, tmux_passthrough: bool, in_tmux: bool) -> String {
    super::tmux::passthrough(data, tmux_passthrough && in_tmux)
}

/// The `getRunState()` name of a program state.
fn run_state_name(state: ProgramState) -> &'static str {
    match state {
        ProgramState::Idle | ProgramState::Clear => "idle",
        ProgramState::Working => "working",
        ProgramState::Blocked => "blocked",
        ProgramState::Done => "done",
        ProgramState::Error => "error",
    }
}

impl InteractiveMode {
    /// Copy the built-in footer data and program state into `mirror`.
    pub(super) fn sync_run_footer(&self, mirror: &UiMirror) {
        let Ok(mut footer) = self.footer.try_borrow_mut() else { return };
        let snapshot = footer.snapshot();
        drop(footer);
        let totals = snapshot.totals;
        let stats = json!({
            "input": totals.input,
            "output": totals.output,
            "cacheRead": totals.cache_read,
            "cacheWrite": totals.cache_write,
            "cost": totals.cost,
            "contextTokens": snapshot.context.as_ref().and_then(|usage| usage.tokens),
            "contextWindow": snapshot.context_window,
            "contextPercent": snapshot.context_percent(),
            "autoCompact": snapshot.auto_compact,
            "cacheHitRate": snapshot.cache_hit_rate,
            "subscription": snapshot.subscription,
            "fastMode": snapshot.fast,
            "fastModeAvailable": snapshot.fast_available,
            "routedModel": snapshot.routed.as_ref().map(|(id, level)| json!({"id": id, "thinkingLevel": level})),
            "authProvider": snapshot.auth_provider,
        });
        let state = self.program_status.borrow().status(None).state;
        mirror.set_run_footer(stats, run_state_name(state));
    }

    /// Call the extension `onBranchChange` listeners after the mirror has the new branch.
    pub(super) fn notify_branch_change(&self) {
        self.sync_extension_mirror();
        let listeners = self.footer_data.borrow().branch_listeners();
        for (key, factory) in listeners {
            tokio::task::spawn_local(async move {
                let _ = factory.invoke_callback(key, Value::Null).await;
            });
        }
    }
}

/// The interactive mode's [`ExtensionUi`].
pub struct TuiExtensionUi {
    bridge: Weak<EventBridge>,
    mirror: Arc<UiMirror>,
}

impl TuiExtensionUi {
    pub(super) fn new(bridge: &Arc<EventBridge>, mirror: Arc<UiMirror>) -> Self {
        Self { bridge: Arc::downgrade(bridge), mirror }
    }

    /// Run `f` on the UI thread; nothing happens once the mode is gone.
    fn run(&self, f: impl FnOnce(&Rc<InteractiveMode>) + Send + 'static) {
        if let Some(bridge) = self.bridge.upgrade() {
            bridge.call(f);
        }
    }

    /// Open a dialog on the UI thread and wait for its answer; `default` when the UI is gone.
    async fn ask<T: Send + 'static>(
        &self,
        default: T,
        cancelled: bool,
        open: impl FnOnce(&Rc<InteractiveMode>) -> oneshot::Receiver<T> + Send + 'static,
    ) -> T {
        if cancelled {
            return default;
        }
        let (sender, receiver) = oneshot::channel();
        self.run(move |mode| {
            let answer = open(mode);
            tokio::task::spawn_local(async move {
                if let Ok(value) = answer.await {
                    let _ = sender.send(value);
                }
            });
        });
        receiver.await.unwrap_or(default)
    }
}

fn is_cancelled(opts: &DialogOptions) -> bool {
    opts.cancel.as_ref().is_some_and(|cancel| cancel.is_cancelled())
}

#[async_trait]
impl ExtensionUi for TuiExtensionUi {
    async fn select(&self, title: &str, options: &[String], opts: DialogOptions) -> Option<String> {
        let (title, options) = (title.to_string(), options.to_vec());
        let cancelled = is_cancelled(&opts);
        self.ask(None, cancelled, move |mode| {
            let blocked = dialog_blocked_status(opts.blocked_kind.unwrap_or(BlockedKind::Question), &title);
            mode.ask_choice_within(&title, options, blocked, opts.timeout, opts.cancel)
        })
        .await
    }

    async fn confirm(&self, title: &str, message: &str, opts: DialogOptions) -> bool {
        let (title, message) = (title.to_string(), message.to_string());
        let cancelled = is_cancelled(&opts);
        let choice = self
            .ask(None, cancelled, move |mode| {
                let options = vec!["Yes".to_string(), "No".to_string()];
                let blocked = dialog_blocked_status(opts.blocked_kind.unwrap_or(BlockedKind::Permission), &title);
                mode.ask_choice_within(&format!("{title}\n{message}"), options, blocked, opts.timeout, opts.cancel)
            })
            .await;
        choice.as_deref() == Some("Yes")
    }

    async fn input(&self, title: &str, _placeholder: Option<&str>, opts: DialogOptions) -> Option<String> {
        let title = title.to_string();
        let cancelled = is_cancelled(&opts);
        self.ask(None, cancelled, move |mode| mode.ask_input_within(&title, opts)).await
    }

    async fn editor(&self, title: &str, prefill: Option<&str>, _opts: DialogOptions) -> Option<String> {
        let (title, prefill) = (title.to_string(), prefill.map(str::to_string));
        self.ask(None, false, move |mode| mode.ask_editor(&title, prefill)).await
    }

    fn notify(&self, message: &str, kind: Option<NotifyType>) {
        let message = message.to_string();
        self.run(move |mode| match kind.unwrap_or_default() {
            NotifyType::Error => mode.show_error(&message),
            NotifyType::Warning => mode.show_warning(&message),
            NotifyType::Info => mode.show_status(&message),
        });
    }

    fn set_status(&self, key: &str, text: Option<&str>) {
        let (key, text) = (key.to_string(), text.map(str::to_string));
        {
            let mut statuses = lock(&self.mirror.statuses);
            match &text {
                Some(text) => statuses.insert(key.clone(), text.clone()),
                None => statuses.remove(&key),
            };
        }
        self.run(move |mode| {
            mode.footer_data.borrow_mut().set_extension_status(&key, text.as_deref());
            mode.request_render();
        });
    }

    fn set_widget(&self, key: &str, lines: Option<&[String]>, placement: Option<WidgetPlacement>) {
        let key = key.to_string();
        let widget = lines.map(|lines| Widget::Lines(lines.to_vec()));
        self.run(move |mode| mode.set_extension_widget(&key, widget, placement.unwrap_or_default()));
    }

    fn set_widget_component(&self, key: &str, factory: Option<ComponentFactory>, placement: Option<WidgetPlacement>) {
        let key = key.to_string();
        self.run(move |mode| {
            mode.set_extension_widget(&key, factory.map(Widget::Factory), placement.unwrap_or_default())
        });
    }

    fn set_title(&self, title: &str) {
        let title = title.to_string();
        self.run(move |mode| mode.terminal.borrow_mut().set_title(&title));
    }

    fn set_editor_text(&self, text: &str) {
        self.mirror.set_editor_text(text);
        let text = text.to_string();
        self.run(move |mode| mode.set_extension_editor_text(&text));
    }

    fn paste_to_editor(&self, text: &str) {
        let text = text.to_string();
        self.run(move |mode| mode.paste_to_extension_editor(&text));
    }

    fn get_editor_text(&self) -> String {
        self.mirror.editor_text()
    }

    fn set_working_message(&self, message: Option<&str>) {
        let message = message.map(str::to_string);
        self.run(move |mode| mode.set_working_message(message));
    }

    fn set_working_visible(&self, visible: bool) {
        self.run(move |mode| mode.set_working_visible(visible));
    }

    fn set_working_indicator(&self, options: Option<WorkingIndicatorOptions>) {
        self.run(move |mode| mode.set_working_indicator(options));
    }

    fn set_message_patches(&self, user: bool, assistant: bool) {
        self.run(move |mode| mode.set_message_patches(user, assistant));
    }

    fn set_chat_style(&self, style: ChatStyle) {
        self.run(move |mode| mode.set_chat_style(style));
    }

    fn set_hidden_thinking_label(&self, label: Option<&str>) {
        let label = label.map(str::to_string);
        self.run(move |mode| mode.set_hidden_thinking_label(label));
    }

    fn get_all_themes(&self) -> Vec<ThemeInfo> {
        let themes = crate::theme::get_available_themes_with_paths();
        themes.into_iter().map(|theme| ThemeInfo { name: theme.name, path: theme.path }).collect()
    }

    fn set_theme(&self, name: &str) -> Result<(), String> {
        let known = name == crate::theme::SYSTEM_THEME_NAME || crate::theme::get_theme_by_name(name).is_some();
        if !known {
            return Err(format!("Theme not found: {name}"));
        }
        let name = name.to_string();
        self.run(move |mode| mode.set_extension_theme(&name));
        Ok(())
    }

    fn get_tools_expanded(&self) -> bool {
        self.mirror.tools_expanded.load(Ordering::SeqCst)
    }

    fn transcript_views_changed(&self) {
        self.run(|mode| mode.view_registry_changed.set(true));
    }

    fn set_transcript_block(&self, id: &str, open: Value) {
        let id = id.to_owned();
        self.run(move |mode| mode.set_transcript_block(&id, &open));
    }

    fn refresh_transcript(&self, turns: Option<Vec<String>>) {
        self.run(move |mode| mode.refresh_transcript(turns.as_deref()));
    }

    fn set_tools_expanded(&self, expanded: bool) {
        self.mirror.tools_expanded.store(expanded, Ordering::SeqCst);
        self.run(move |mode| mode.set_tools_expanded(expanded));
    }

    async fn login(&self, provider: &str) -> Result<bool, String> {
        let (sender, receiver) = oneshot::channel();
        let provider = provider.to_string();
        self.run(move |mode| mode.login_for_extension(provider, sender));
        receiver.await.unwrap_or(Ok(false))
    }

    async fn custom(&self, request: CustomRequest) -> Result<Option<Value>, String> {
        let (sender, receiver) = oneshot::channel();
        self.run(move |mode| mode.show_extension_custom(request, sender));
        match receiver.await {
            Ok(result) => result.map(Some),
            Err(_) => Ok(None),
        }
    }

    fn overlay(&self, id: u64, method: &str, arg: &Value) -> Value {
        let Some(state) = self.mirror.overlay(id) else { return Value::Null };
        match method {
            "isHidden" => json!(state.hidden),
            "isFocused" => json!(state.focused),
            "getBounds" => state.bounds,
            "hide" | "setHidden" | "focus" | "unfocus" => {
                if method == "setHidden" {
                    let hidden = arg.as_bool().unwrap_or(false);
                    self.mirror.set_overlay(id, Some(super::extension_overlay::OverlayMirror { hidden, ..state }));
                }
                let (method, arg) = (method.to_string(), arg.clone());
                self.run(move |mode| mode.extension_overlay_action(id, &method, &arg));
                Value::Null
            }
            _ => Value::Null,
        }
    }

    async fn autocomplete_base(
        &self,
        request: crate::extension_ui::AutocompleteRequest,
    ) -> Option<pi_tui::autocomplete::AutocompleteSuggestions> {
        let (sender, receiver) = oneshot::channel();
        self.run(move |mode| mode.base_autocomplete_suggestions(request, sender));
        receiver.await.ok().flatten()
    }

    fn fatal_runtime_error(&self, prefix: &str, message: &str, stack: &str) {
        let error = crate::diagnostics::StackError { message: message.to_string(), stack: Some(stack.to_string()) };
        let (prefix, error) = (prefix.to_string(), anyhow::Error::new(error));
        self.run(move |mode| mode.handle_fatal_runtime_error(&prefix, &error));
    }

    fn add_autocomplete_provider(&self, factory: ComponentFactory) {
        self.run(move |mode| mode.add_extension_autocomplete(factory));
    }

    fn set_footer(&self, factory: Option<ComponentFactory>) {
        self.run(move |mode| mode.set_extension_footer(factory));
    }

    fn set_header(&self, factory: Option<ComponentFactory>) {
        self.run(move |mode| mode.set_extension_header(factory));
    }

    fn set_editor_component(&self, factory: Option<ComponentFactory>) {
        self.run(move |mode| mode.set_custom_editor(factory));
    }

    fn set_side_panel(&self, factory: Option<ComponentFactory>, width: Option<usize>) {
        self.run(move |mode| mode.set_extension_side_panel(factory, width));
    }

    fn set_bottom_bar(&self, factory: Option<ComponentFactory>) {
        self.run(move |mode| mode.set_extension_bottom_bar(factory));
    }

    fn set_terminal_input_listening(&self, listening: bool) {
        self.run(move |mode| mode.set_extension_terminal_input(listening));
    }

    fn flash(&self, message: &str, duration: Option<std::time::Duration>) {
        let message = message.to_owned();
        self.run(move |mode| mode.tui().flash(&message, duration));
    }

    fn show_hardware_cursor(&self) -> bool {
        lock(&self.mirror.cursor).enabled
    }

    fn set_show_hardware_cursor(&self, enabled: bool) {
        // A factory can read the value back before the UI thread drains the event.
        let mirror = self.mirror.clone();
        {
            let mut cursor = lock(&mirror.cursor);
            cursor.enabled = enabled;
            cursor.pending += 1;
        }
        self.run(move |mode| {
            mode.tui().set_show_hardware_cursor(enabled);
            lock(&mirror.cursor).pending -= 1;
        });
    }

    fn invalidate(&self) {
        self.run(|mode| mode.tui().invalidate());
    }

    fn request_render(&self, force: bool) {
        self.run(move |mode| if force { mode.request_full_render() } else { mode.request_render() });
    }

    fn stop_tui(&self) {
        self.run(|mode| mode.tui().stop(pi_tui::TuiStopOptions::default()));
    }

    fn start_tui(&self) {
        self.run(|mode| mode.tui().start());
    }

    async fn external_editor(&self, command: &str, content: &str) -> Result<String, String> {
        let (command, content) = (command.to_string(), content.to_string());
        // Posted to the UI thread after a preceding `stop_tui`, so the editor gets the terminal.
        let gone = Err("The terminal UI has closed".to_string());
        self.ask(gone, false, move |_mode| {
            let (sender, receiver) = oneshot::channel();
            tokio::task::spawn_local(async move {
                let result = match edit_in_external_editor(&command, &content).await {
                    ExternalEditorResult::Complete(text) => Ok(text),
                    ExternalEditorResult::Failed(message) => Err(message),
                };
                let _ = sender.send(result);
            });
            receiver
        })
        .await
    }

    fn terminal_size(&self) -> (u16, u16) {
        *lock(&self.mirror.size)
    }

    fn tui_mode(&self) -> &'static str {
        if self.mirror.fullscreen.load(Ordering::SeqCst) { "fullscreen" } else { "regular" }
    }

    fn footer_data(&self, kind: &str) -> Value {
        match kind {
            "gitBranch" => json!(*lock(&self.mirror.git_branch)),
            "statuses" => json!(*lock(&self.mirror.statuses)),
            "providerCount" => json!(self.mirror.provider_count.load(Ordering::SeqCst)),
            "sessionStats" => lock(&self.mirror.session_stats).clone(),
            "runState" => json!(match *lock(&self.mirror.run_state) {
                "" => "idle",
                state => state,
            }),
            _ => Value::Null,
        }
    }

    fn on_branch_change(&self, factory: ComponentFactory, key: u64) {
        self.run(move |mode| mode.footer_data.borrow_mut().add_branch_listener(factory, key));
    }

    fn off_branch_change(&self, target: u64, key: u64) {
        self.run(move |mode| mode.footer_data.borrow_mut().remove_branch_listener(target, key));
    }

    fn write_terminal(&self, data: &str, tmux_passthrough: bool) -> bool {
        let in_tmux = pi_tui::env::EnvLookup::non_empty(&pi_tui::env::ProcessEnv, "TMUX").is_some();
        let bytes = terminal_bytes(data, tmux_passthrough, in_tmux);
        self.run(move |mode| mode.terminal.borrow_mut().write(&bytes));
        true
    }

    fn editor_event(&self, kind: &str, value: Option<&str>) {
        if kind == "change" {
            self.mirror.set_editor_text(value.unwrap_or_default());
            return;
        }
        let (kind, value) = (kind.to_string(), value.map(str::to_string));
        self.run(move |mode| mode.handle_custom_editor_event(&kind, value));
        self.mirror.editor_event_pending.store(true, Ordering::Release);
    }

    fn editor_actions(&self) -> Vec<String> {
        lock(&self.mirror.editor_actions).clone()
    }

    fn refresh_tool_renderers(&self) {
        self.run(|mode| mode.refresh_tool_renderers());
    }

    fn invalidate_tool(&self, render_key: u64) {
        self.run(move |mode| mode.invalidate_extension_tool(render_key));
    }
}

#[cfg(test)]
mod tests {
    use super::terminal_bytes;

    #[test]
    fn wraps_terminal_writes_for_tmux_only_when_asked_inside_tmux() {
        assert_eq!(terminal_bytes("\x1b]9;x\x07", false, true), "\x1b]9;x\x07");
        assert_eq!(terminal_bytes("\x1b]9;x\x07", true, false), "\x1b]9;x\x07");
        assert_eq!(terminal_bytes("\x1b]9;x\x07", true, true), "\x1bPtmux;\x1b\x1b]9;x\x07\x1b\\");
    }
}
