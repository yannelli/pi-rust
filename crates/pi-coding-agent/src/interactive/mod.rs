//! The interactive TUI (upstream `modes/interactive/interactive-mode.ts`). Tests drive
//! [`InteractiveMode`] with a virtual terminal through [`InteractiveOptions::terminal`].

mod acp_actions;
mod acp_history;
mod acp_session;
mod acp_view;
mod auth;
mod autocomplete;
mod aws_mfa;
mod background;
pub mod bridge;
mod bug;
mod chat;
mod command_arguments;
mod commands;
pub mod components;
mod context_usage;
mod dialogs;
mod events;
mod extension_bind;
mod extension_editor_slot;
mod extension_editor_status;
mod extension_overlay;
mod extension_transcript;
pub mod extension_ui;
mod extension_view;
mod extensions_view;
pub mod footer_data;
mod git_diff;
mod hotkeys;
mod info;
mod init;
mod input;
mod layout;
mod llama;
mod mcp;
mod message_display;
mod message_patches;
mod mode;
mod model_refresh;
mod moved_features;
mod navigation;
mod notify;
mod program_resume;
pub mod prompt_history;
mod prompts;
pub mod renderers;
mod resources_view;
mod retry;
mod review;
pub mod selector;
mod settings;
mod share;
mod shutdown;
mod startup;
mod startup_editor;
pub mod startup_ui;
mod status;
mod tmux;
mod undo;
mod usage;
pub mod util;
mod widget_stack;
mod widgets;

use std::path::PathBuf;
use std::sync::Arc;

use pi_ai::ContentBlock;
use pi_tui::TerminalRef;

pub use autocomplete::BUILTIN_SLASH_COMMANDS;
pub use hotkeys::hotkeys_markdown;
pub use mode::InteractiveMode;
pub use program_resume::take_program_resume_token;
pub use shutdown::FatalErrorReported;
pub use startup_editor::InteractiveStartup;

use crate::agent_session::{AgentSessionRuntime, RuntimeDiagnostic};
use crate::settings::schema::TuiMode;

/// What the interactive mode starts with (upstream `InteractiveModeOptions`).
#[derive(Clone, Default)]
pub struct InteractiveOptions {
    /// Sent once the UI is ready, with `initial_images` attached.
    pub initial_message: Option<String>,
    pub initial_images: Vec<ContentBlock>,
    /// Further messages, sent one after another.
    pub initial_messages: Vec<String>,
    /// `--verbose`: show the full startup header even with `quietStartup`.
    pub verbose: bool,
    /// `--tui-mode`; the `tuiMode` setting when `None`.
    pub tui_mode: Option<TuiMode>,
    /// `--use-theme` for this run, in place of the `theme` setting.
    pub initial_theme_setting: Option<String>,
    /// Warnings and errors collected before the UI existed.
    pub startup_diagnostics: Vec<RuntimeDiagnostic>,
    /// Why the restored model could not be used.
    pub model_fallback_message: Option<String>,
    /// "What's New" since the last run (`startup::startup_changelog_once`).
    pub changelog_markdown: Option<String>,
    /// The terminal to draw on; the process terminal when `None`.
    pub terminal: Option<TerminalRef>,
    /// The agent directory; `PI_CODING_AGENT_DIR` or `~/.pi/agent` when `None`.
    pub agent_dir: Option<PathBuf>,
    /// Skip the release and package update checks after startup, as tests do.
    pub skip_update_checks: bool,
    /// Upstream `autoTrustOnReloadCwd` ([`crate::startup::auto_trust_on_reload_cwd`]).
    pub auto_trust_on_reload_cwd: Option<PathBuf>,
    /// The `OSC7577_TOKEN` the terminal set, from [`take_program_resume_token`]. When set, pi tells
    /// the terminal how to resume the session after the terminal restarts.
    pub program_resume_token: Option<String>,
}

/// Run the interactive mode for `runtime` until the user quits: installs the keybindings of
/// `keybindings.json` and runs the UI in a `LocalSet`.
pub async fn run_interactive(runtime: Arc<AgentSessionRuntime>, mut options: InteractiveOptions) -> anyhow::Result<()> {
    let agent_dir = options.agent_dir.get_or_insert_with(crate::config::agent_dir);
    if let Err(message) = crate::appearance::init(agent_dir) {
        options.startup_diagnostics.push(RuntimeDiagnostic::warning(message));
    }
    crate::keybindings::KeybindingsManager::create(agent_dir).install();
    InteractiveStartup::default().run(runtime, options).await
}
