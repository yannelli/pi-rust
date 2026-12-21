//! Prompts shown before the session exists, such as the project trust question (upstream
//! `cli/startup-ui.ts` `showStartupSelector` and `core/project-trust.ts`).

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use async_trait::async_trait;
use pi_tui::program_status::{BlockedKind, ProgramState, ProgramStatus};
use pi_tui::{ProcessTerminal, TerminalRef, Tui, TuiOptions, component, ui_loop};
use tokio::sync::{mpsc, oneshot};

use super::status::dialog_blocked_status;
use crate::config::home_dir;
use crate::extension_ui::{DialogOptions, ExtensionUi, NotifyType, WidgetPlacement};
use crate::interactive_components::{
    ExtensionInput, ExtensionInputOptions, ExtensionSelector, ExtensionSelectorOptions,
};
use crate::resources::brand::APP_NAME;
use crate::resources::trust::{
    DefaultProjectTrust, ExtensionTrustDecision, ProjectTrustRequest, ProjectTrustResolution, ProjectTrustStore,
    apply_project_trust_choice, resolve_project_trust,
};
use crate::settings::{SettingsManager, SettingsOptions};
use crate::theme::{get_terminal_theme, init_theme, resolve_theme_setting};

/// A selector on the main screen of `terminal`; `None` when dismissed. It reports pi as blocked
/// with `kind` on the first line of `title`. Runs inside a `LocalSet`.
pub async fn show_startup_selector(
    terminal: TerminalRef,
    settings: &SettingsManager,
    title: &str,
    options: Vec<String>,
    kind: BlockedKind,
) -> Option<String> {
    let blocked = dialog_blocked_status(kind, title);
    let title = title.to_string();
    show_startup_dialog(terminal, settings, blocked, move |tui, answer| {
        let (selected, cancelled) = (answer.clone(), answer);
        component(ExtensionSelector::new(
            &title,
            options,
            move |option| *selected.borrow_mut() = Some(Some(option.to_string())),
            move || *cancelled.borrow_mut() = Some(None),
            ExtensionSelectorOptions { tui: Some(tui), ..Default::default() },
        ))
    })
    .await
}

/// A one-line input on the main screen of `terminal` (upstream `showStartupInput`). `prefill` is
/// the initial text; `secret` shows `*` for each character.
pub async fn show_startup_input(
    terminal: TerminalRef,
    settings: &SettingsManager,
    title: &str,
    prefill: Option<String>,
    secret: bool,
    kind: BlockedKind,
) -> Option<String> {
    let blocked = dialog_blocked_status(kind, title);
    let title = title.to_string();
    show_startup_dialog(terminal, settings, blocked, move |tui, answer| {
        let (submitted, cancelled) = (answer.clone(), answer);
        component(ExtensionInput::new(
            &title,
            None,
            move |value| *submitted.borrow_mut() = Some(Some(value.to_string())),
            move || *cancelled.borrow_mut() = Some(None),
            ExtensionInputOptions {
                tui: Some(tui),
                initial_value: prefill,
                secret,
                ..ExtensionInputOptions::default()
            },
        ))
    })
    .await
}

type Answer = Rc<RefCell<Option<Option<String>>>>;

/// Report pi as blocked on a startup dialog (OSC 7501). Interactive mode is not running yet, so
/// its status reporter cannot do this; stopping the startup TUI clears the report.
pub(crate) fn report_startup_blocked(terminal: &TerminalRef, (kind, message): (BlockedKind, String)) {
    let status = ProgramStatus {
        state: ProgramState::Blocked,
        app: Some(APP_NAME.to_string()),
        kind: Some(kind),
        message: Some(message),
    };
    terminal.borrow_mut().set_program_status(&status);
}

async fn show_startup_dialog<C: pi_tui::Component + 'static>(
    terminal: TerminalRef,
    settings: &SettingsManager,
    blocked: (BlockedKind, String),
    create: impl FnOnce(Tui, Answer) -> Rc<RefCell<C>>,
) -> Option<String> {
    pi_tui::list_overflow::set_list_overflow(settings.list_overflow());
    let setting = settings.theme_setting();
    init_theme(resolve_theme_setting(setting.as_deref(), get_terminal_theme()).as_deref(), false);
    let tui = Tui::new_main_screen(
        terminal.clone(),
        TuiOptions { show_hardware_cursor: Some(settings.show_hardware_cursor()), log_directory: None, env: None },
    );
    tui.set_clear_on_shrink(settings.clear_on_shrink());
    let answer: Answer = Rc::default();
    let dialog: pi_tui::ComponentRef = create(tui.clone(), answer.clone());
    tui.add_child(dialog.clone());
    tui.set_focus(Some(dialog));
    report_startup_blocked(&terminal, blocked);
    tui.start();
    tui.request_render(false);
    while answer.borrow().is_none() {
        if ui_loop::run_once_async().await.is_err() {
            break;
        }
    }
    tui.clear();
    let _ = tui.render_now(false);
    tui.stop(pi_tui::TuiStopOptions::default());
    answer.borrow_mut().take().flatten()
}

/// Asks whether to trust `cwd` when nothing else decides it, saving a remembered answer.
/// `None` when no prompt was needed; otherwise whether the project is trusted.
pub async fn prompt_project_trust(cwd: &Path, agent_dir: &Path, trust_override: Option<bool>) -> Option<bool> {
    let terminal: TerminalRef = Rc::new(RefCell::new(ProcessTerminal::new()));
    prompt_project_trust_on(terminal, cwd, agent_dir, trust_override).await
}

/// [`prompt_project_trust`] on `terminal`.
pub async fn prompt_project_trust_on(
    terminal: TerminalRef,
    cwd: &Path,
    agent_dir: &Path,
    trust_override: Option<bool>,
) -> Option<bool> {
    let settings = SettingsManager::create(cwd, agent_dir, SettingsOptions { project_trusted: false });
    prompt_project_trust_with(terminal, cwd, agent_dir, trust_override, None, &settings).await
}

/// [`prompt_project_trust_on`] after the `project_trust` handlers of extensions: their decision
/// counts as the answer. `None` when neither they nor a prompt decided. `settings` are the
/// startup settings, with `--use-theme` applied, that style the prompt.
pub async fn prompt_project_trust_with(
    terminal: TerminalRef,
    cwd: &Path,
    agent_dir: &Path,
    trust_override: Option<bool>,
    extension_decision: Option<ExtensionTrustDecision>,
    settings: &SettingsManager,
) -> Option<bool> {
    let global = settings;
    let store = ProjectTrustStore::new(agent_dir);
    let home = home_dir();
    let request = ProjectTrustRequest {
        cwd,
        home: &home,
        trust_override,
        default_project_trust: DefaultProjectTrust::parse(global.default_project_trust()),
        extension_decision,
        has_ui: true,
    };
    let prompt = match resolve_project_trust(&store, &request) {
        Ok(ProjectTrustResolution::Prompt(prompt)) => prompt,
        Ok(ProjectTrustResolution::Decided(trusted)) if extension_decision.is_some() => return Some(trusted),
        _ => return None,
    };
    let labels: Vec<String> = prompt.options.iter().map(|option| option.label.clone()).collect();
    let chosen = show_startup_selector(terminal, global, &prompt.message, labels, BlockedKind::Permission).await;
    let option = chosen.and_then(|label| prompt.options.iter().find(|option| option.label == label));
    Some(apply_project_trust_choice(&store, option).unwrap_or(false))
}

/// A dialog a `project_trust` handler asked for before the session exists.
enum StartupRequest {
    Select {
        title: String,
        options: Vec<String>,
        kind: BlockedKind,
        reply: oneshot::Sender<Option<String>>,
    },
    Input {
        title: String,
        prefill: Option<String>,
        secret: bool,
        kind: BlockedKind,
        reply: oneshot::Sender<Option<String>>,
    },
}

/// `ctx.ui` of `project_trust` handlers at startup (upstream `createProjectTrustContext`):
/// select, confirm, and input show startup dialogs; the other calls do nothing.
struct StartupExtensionUi {
    requests: mpsc::UnboundedSender<StartupRequest>,
}

impl StartupExtensionUi {
    async fn ask(&self, request: impl FnOnce(oneshot::Sender<Option<String>>) -> StartupRequest) -> Option<String> {
        let (reply, answer) = oneshot::channel();
        self.requests.send(request(reply)).ok()?;
        answer.await.ok().flatten()
    }
}

#[async_trait]
impl ExtensionUi for StartupExtensionUi {
    async fn select(&self, title: &str, options: &[String], opts: DialogOptions) -> Option<String> {
        let (title, options) = (title.to_string(), options.to_vec());
        let kind = opts.blocked_kind.unwrap_or(BlockedKind::Question);
        self.ask(|reply| StartupRequest::Select { title, options, kind, reply }).await
    }

    async fn confirm(&self, title: &str, message: &str, opts: DialogOptions) -> bool {
        let (title, options) = (format!("{title}\n{message}"), vec!["Yes".to_string(), "No".to_string()]);
        let kind = opts.blocked_kind.unwrap_or(BlockedKind::Permission);
        self.ask(|reply| StartupRequest::Select { title, options, kind, reply }).await.as_deref() == Some("Yes")
    }

    async fn input(&self, title: &str, _placeholder: Option<&str>, opts: DialogOptions) -> Option<String> {
        let (title, prefill, secret) = (title.to_string(), opts.prefill, opts.secret);
        let kind = opts.blocked_kind.unwrap_or(BlockedKind::Question);
        self.ask(|reply| StartupRequest::Input { title, prefill, secret, kind, reply }).await
    }

    async fn editor(&self, _title: &str, _prefill: Option<&str>, _opts: DialogOptions) -> Option<String> {
        None
    }

    fn notify(&self, _message: &str, _kind: Option<NotifyType>) {}

    fn set_status(&self, _key: &str, _text: Option<&str>) {}

    fn set_widget(&self, _key: &str, _lines: Option<&[String]>, _placement: Option<WidgetPlacement>) {}

    fn set_title(&self, _title: &str) {}

    fn set_editor_text(&self, _text: &str) {}
}

/// Run `work` with an extension UI whose dialogs show on `terminal` before the session exists.
/// Call inside a `LocalSet`.
pub async fn run_with_startup_ui<T, Fut: Future<Output = T>>(
    terminal: TerminalRef,
    settings: &SettingsManager,
    work: impl FnOnce(Arc<dyn ExtensionUi>) -> Fut,
) -> T {
    let (requests, mut receiver) = mpsc::unbounded_channel();
    let work = work(Arc::new(StartupExtensionUi { requests }));
    tokio::pin!(work);
    loop {
        tokio::select! {
            result = &mut work => return result,
            Some(request) = receiver.recv() => match request {
                StartupRequest::Select { title, options, kind, reply } => {
                    let _ = reply.send(show_startup_selector(terminal.clone(), settings, &title, options, kind).await);
                }
                StartupRequest::Input { title, prefill, secret, kind, reply } => {
                    let answer = show_startup_input(terminal.clone(), settings, &title, prefill, secret, kind).await;
                    let _ = reply.send(answer);
                }
            },
        }
    }
}

/// The project trust decision at interactive startup: `project_trust` handlers of extensions
/// first, with startup dialogs as their UI, then the trust prompt. `settings` are the startup
/// settings (upstream `startupSettingsManager`). The extensions the handlers needed come back
/// for `AppOptions::startup_trust_pass`. Call inside a `LocalSet`.
pub async fn startup_project_trust(
    options: &crate::app::AppOptions,
    cwd: &Path,
    settings: &SettingsManager,
) -> (Option<bool>, Vec<crate::agent_session::RuntimeDiagnostic>, Option<crate::app::PreTrustExtensions>) {
    let terminal: TerminalRef = Rc::new(RefCell::new(ProcessTerminal::new()));
    let (pass, diagnostics) = run_with_startup_ui(terminal.clone(), settings, |ui| {
        let mut options = options.clone();
        options.project_trust_ui = Some((ui, crate::extension_ui::ExtensionMode::Tui));
        async move { crate::app::extension_trust_pass(&options, cwd).await }
    })
    .await;
    let decision = pass.as_ref().and_then(crate::app::PreTrustExtensions::decision);
    let override_ = options.project_trust_override;
    let trusted = prompt_project_trust_with(terminal, cwd, &options.agent_dir, override_, decision, settings).await;
    (trusted, diagnostics, pass)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use pi_tui::testing::VirtualTerminal;

    use super::*;
    use crate::theme::tests::global_state;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn startup_input_masks_secret_text_and_keeps_prefill() {
        let _theme = global_state();
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let dir = tempfile::tempdir().unwrap();
                let settings =
                    SettingsManager::create(dir.path(), dir.path(), SettingsOptions { project_trusted: false });
                let terminal = VirtualTerminal::shared(80, 24);
                let input = terminal.clone();
                tokio::task::spawn_local(async move {
                    for key in ["\x1b[F", "Z", "\r"] {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        input.borrow().send_input(key);
                    }
                });
                let answer = run_with_startup_ui(terminal.clone(), &settings, |ui| async move {
                    let opts =
                        DialogOptions { prefill: Some("hunter".into()), secret: true, ..DialogOptions::default() };
                    ui.input("Token", None, opts).await
                })
                .await;
                assert_eq!(answer.as_deref(), Some("hunterZ"));
                let writes = terminal.borrow().writes();
                assert!(writes.contains("Token") && writes.contains("******"), "{writes}");
                assert!(!writes.contains("hunter"), "{writes}");
            })
            .await;
    }

    /// Run `show` with `keys` typed once the dialog is drawn, and the program status reports.
    async fn reports_of<T>(
        keys: &'static [&'static str],
        show: impl AsyncFnOnce(TerminalRef, &SettingsManager) -> T,
    ) -> (T, Vec<ProgramStatus>) {
        let _theme = global_state();
        let local = tokio::task::LocalSet::new();
        local
            .run_until(async {
                let dir = tempfile::tempdir().unwrap();
                let settings =
                    SettingsManager::create(dir.path(), dir.path(), SettingsOptions { project_trusted: false });
                let terminal = VirtualTerminal::shared(80, 24);
                let input = terminal.clone();
                tokio::task::spawn_local(async move {
                    for key in keys {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        input.borrow().send_input(key);
                    }
                });
                let result = show(terminal.clone(), &settings).await;
                let reports = terminal.borrow().program_statuses().to_vec();
                (result, reports)
            })
            .await
    }

    fn blocked(kind: BlockedKind, message: &str) -> Vec<ProgramStatus> {
        vec![ProgramStatus {
            state: ProgramState::Blocked,
            app: Some(APP_NAME.to_string()),
            kind: Some(kind),
            message: Some(message.to_string()),
        }]
    }

    // Upstream #12439: startup dialogs run before interactive mode and its status reporter exist.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_startup_selector_reports_blocked_on_the_first_line_of_its_title() {
        let (answer, reports) = reports_of(&["\r"], async |terminal, settings| {
            let title = "Trust project folder?\n/work/project\n\nDetails";
            show_startup_selector(terminal, settings, title, vec!["Trust".into()], BlockedKind::Question).await
        })
        .await;
        assert_eq!(answer.as_deref(), Some("Trust"));
        assert_eq!(reports, blocked(BlockedKind::Question, "Trust project folder?"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_project_trust_confirm_reports_a_permission_request() {
        let (answer, reports) = reports_of(&["\r"], async |terminal, settings| {
            run_with_startup_ui(terminal, settings, |ui| async move {
                ui.confirm("Load project extensions?", "They run with your permissions.", DialogOptions::default())
                    .await
            })
            .await
        })
        .await;
        assert!(answer);
        assert_eq!(reports, blocked(BlockedKind::Permission, "Load project extensions?"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_project_trust_select_reports_the_kind_it_passes() {
        let (answer, reports) = reports_of(&["\r"], async |terminal, settings| {
            run_with_startup_ui(terminal, settings, |ui| async move {
                let options = ["Run".to_string(), "Skip".to_string()];
                let opts = DialogOptions { blocked_kind: Some(BlockedKind::Permission), ..DialogOptions::default() };
                ui.select("Run project hooks?", &options, opts).await
            })
            .await
        })
        .await;
        assert_eq!(answer.as_deref(), Some("Run"));
        assert_eq!(reports, blocked(BlockedKind::Permission, "Run project hooks?"));
    }

    // Trusting a folder lets pi run its extensions, so the prompt asks for a permission.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_project_trust_prompt_reports_a_permission_request() {
        let (trusted, reports) = reports_of(&["\r"], async |terminal, _settings| {
            let root = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(root.path().join(".pi")).unwrap();
            std::fs::write(root.path().join(".pi/settings.json"), "{}").unwrap();
            prompt_project_trust_on(terminal, root.path(), root.path(), None).await
        })
        .await;
        assert_eq!(trusted, Some(true));
        assert_eq!(reports, blocked(BlockedKind::Permission, "Trust project folder?"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_startup_input_reports_blocked_on_its_title() {
        let (answer, reports) = reports_of(&["demo", "\r"], async |terminal, settings| {
            show_startup_input(terminal, settings, "Project name", None, false, BlockedKind::Question).await
        })
        .await;
        assert_eq!(answer.as_deref(), Some("demo"));
        assert_eq!(reports, blocked(BlockedKind::Question, "Project name"));
    }
}
