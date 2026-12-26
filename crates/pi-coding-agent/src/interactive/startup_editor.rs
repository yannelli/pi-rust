//! Let a slow session start with an editable prompt. Trust and setup dialogs run first.
use std::cell::{Cell, OnceCell, RefCell};
use std::io::IsTerminal;
use std::path::Path;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pi_tui::{ComponentRef, EditorOptions, ProcessTerminal, TerminalRef, Text, Tui, component, ui_loop};

use super::components::{CustomEditor, EditorHandle};
use super::layout::create_tui;
use super::{InteractiveMode, InteractiveOptions};
use crate::agent_session::AgentSessionRuntime;
use crate::app::{AppOptions, create_runtime_with_settings};
use crate::extensions::startup_output::{STARTUP_OUTPUT, StartupOutput};
use crate::files::{ProcessedFiles, process_cli_file_args};
use crate::session::SessionManager;
use crate::settings::SettingsManager;
use crate::settings::schema::TuiMode;
use crate::theme::get_editor_theme;

/// Owns the terminal until the session takes over, including on startup errors.
#[derive(Default)]
pub struct InteractiveStartup {
    prompt: Option<StartupEditor>,
    output: Option<Arc<StartupOutput>>,
}

impl InteractiveStartup {
    /// The project trust pass may create the runner that loads the remaining extensions.
    pub async fn capture_output<T>(&mut self, work: impl Future<Output = T>) -> T {
        let output = self.output.get_or_insert_with(|| Arc::new(StartupOutput::new()));
        STARTUP_OUTPUT.scope(output.clone(), work).await
    }

    /// Wait one frame before mounting anything. Fast startups go straight to the full UI.
    pub async fn create_runtime(
        &mut self,
        options: AppOptions,
        manager: SessionManager,
        mode: Option<TuiMode>,
        files: Vec<String>,
        cwd: &Path,
    ) -> anyhow::Result<Option<(AgentSessionRuntime, ProcessedFiles)>> {
        let agent_dir = options.agent_dir.clone();
        let cwd = cwd.to_owned();
        let output = self.output.get_or_insert_with(|| Arc::new(StartupOutput::new())).clone();
        let (send, settings) = tokio::sync::oneshot::channel();
        let cancel = tokio_util::sync::CancellationToken::new();
        let guard = cancel.clone().drop_guard();
        // Node startup and @file reads can both block the calling thread.
        let mut startup = tokio::task::spawn_blocking(move || {
            let create = async {
                let runtime = create_runtime_with_settings(options, manager, Some(send)).await?;
                crate::diagnostics::time("createAgentSessionRuntime");
                Ok((runtime, process_cli_file_args(&files, &cwd)?))
            };
            tokio::runtime::Handle::current().block_on(STARTUP_OUTPUT.scope(output, cancel.run_until_cancelled(create)))
        });
        let work = async { (&mut startup).await?.ok_or_else(|| anyhow::anyhow!("Startup cancelled"))? };
        tokio::pin!(work);
        let settings = tokio::select! {
            biased;
            result = &mut work => return result.map(Some),
            Ok(settings) = async {
                tokio::time::sleep(Duration::from_millis(16)).await;
                settings.await
            } => settings,
        };
        crate::keybindings::KeybindingsManager::create(&agent_dir).install();
        crate::signals::install_dead_terminal_exit();
        super::layout::apply_capability_overrides(&settings);
        let terminal = Rc::new(RefCell::new(ProcessTerminal::new()));
        let mut prompt =
            StartupEditor::new(terminal, mode.unwrap_or_else(|| settings.tui_mode()), &settings, &agent_dir);
        let result = prompt.drive(&mut work).await?;
        if result.is_some() {
            self.prompt = Some(prompt);
        } else {
            drop(guard);
            crate::signals::kill_tracked_detached_children();
            // Give the backend time to reap a stopped child without waiting on a blocked file.
            let _ = tokio::time::timeout(Duration::from_millis(250), &mut work).await;
        }
        Ok(result)
    }

    /// Run the session on the same terminal and editor, without restarting input.
    pub async fn run(mut self, runtime: Arc<AgentSessionRuntime>, options: InteractiveOptions) -> anyhow::Result<()> {
        let agent_dir = options.agent_dir.clone().unwrap_or_else(crate::config::agent_dir);
        if self.prompt.is_none() {
            crate::keybindings::KeybindingsManager::create(&agent_dir).install();
        }
        let options = InteractiveOptions { agent_dir: Some(agent_dir), ..options };
        let timing = if self.prompt.is_some() && std::io::stderr().is_terminal() {
            crate::diagnostics::timings::timer().format()
        } else {
            if options.terminal.is_none() {
                crate::diagnostics::print_timings();
            }
            String::new()
        };
        tokio::task::LocalSet::new()
            .run_until(async move {
                let mode = InteractiveMode::with_startup(runtime, options, self.prompt.take());
                // Keep the drop guard if session_start shuts down before the first bind.
                mode.state.borrow_mut().startup_output = self.output.clone();
                if !timing.is_empty() {
                    mode.add_to_chat(component(Text::new(timing.trim_end(), 0, 0)));
                }
                mode.run().await
            })
            .await
    }
}

impl Drop for InteractiveStartup {
    fn drop(&mut self) {
        drop(self.prompt.take());
        if let Some(output) = self.output.take() {
            output.flush_to_terminal();
        }
    }
}

pub(super) struct StartupEditor {
    pub tui: Tui,
    pub editor: EditorHandle,
    pub component: ComponentRef,
    owner: Rc<OnceCell<Weak<InteractiveMode>>>,
    started: bool,
    pub last_clear: Rc<Cell<Option<Instant>>>,
    pub signal: Option<futures::future::BoxFuture<'static, i32>>,
}

impl StartupEditor {
    pub fn new(terminal: TerminalRef, mode: TuiMode, settings: &SettingsManager, agent_dir: &Path) -> Self {
        let owner = Rc::new(OnceCell::new());
        let target = owner.clone();
        let tui = create_tui(mode, terminal, settings, agent_dir, move || target.get().and_then(Weak::upgrade));
        tui.set_clear_on_shrink(settings.clear_on_shrink());
        let options = EditorOptions {
            padding_x: settings.editor_padding_x() as usize,
            autocomplete_max_visible: settings.autocomplete_max_visible() as usize,
        };
        let editor = CustomEditor::new(&tui, get_editor_theme(), options, true);
        Self {
            tui,
            editor: editor.handle(),
            component: component(editor),
            owner,
            started: false,
            last_clear: Rc::default(),
            signal: None,
        }
    }

    async fn drive<T>(&mut self, work: impl Future<Output = anyhow::Result<T>>) -> anyhow::Result<Option<T>> {
        let quit = Rc::new(Cell::new(false));
        let exit = quit.clone();
        self.editor.set_on_ctrl_d(Some(Rc::new(move || exit.set(true))));
        let exit = quit.clone();
        let editor = self.editor.editor().clone();
        let last_clear = self.last_clear.clone();
        self.editor.on_action("app.clear", move || {
            let now = Instant::now();
            if last_clear.replace(Some(now)).is_some_and(|last| now - last < super::input::DOUBLE_PRESS) {
                exit.set(true);
            } else {
                editor.discard_draft();
            }
        });
        self.editor.editor().set_disable_submit(true);
        self.tui.add_child(self.component.clone());
        self.tui.add_child(component(Text::new("Starting pi…", 1, 0)));
        self.tui.set_focus(Some(self.component.clone()));
        let signal = self.signal.insert(Box::pin(crate::signals::termination_signal()));
        self.tui.start();
        self.started = true;
        tokio::pin!(work);
        loop {
            tokio::select! {
                biased;
                _ = &mut *signal => break,
                result = &mut work => return result.map(Some),
                event = ui_loop::run_once_async() => {
                    event.map_err(|error| anyhow::anyhow!("{error}"))?;
                    if quit.get() {
                        break;
                    }
                }
            }
        }
        Ok(None)
    }

    pub fn attach(&mut self, owner: Weak<InteractiveMode>) -> bool {
        self.owner.set(owner).expect("one owner per editor");
        if self.started {
            self.tui.clear();
        }
        std::mem::take(&mut self.started)
    }
}

#[cfg(test)]
mod tests;

pub(super) fn stop_startup(tui: &Tui) {
    if !tui.is_viewport() {
        while tui.has_overlay() {
            tui.hide_overlay();
        }
        tui.clear();
        let _ = tui.render_now(false);
    }
    tui.stop(pi_tui::TuiStopOptions { preserve_screen: true });
}

impl Drop for StartupEditor {
    fn drop(&mut self) {
        if self.started {
            stop_startup(&self.tui);
        }
    }
}
