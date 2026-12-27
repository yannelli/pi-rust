//! [`FirstTimeSetupComponent`]: the analytics opt-in on first start (upstream
//! `first-time-setup.ts`), plus the startup checks from upstream `startup-ui.ts`.

use std::path::Path;

use pi_tui::{Component, Container, get_keybindings};

use super::common::{border, spacer, text};
use super::{key_hint, raw_key_hint};
use crate::interactive::components::pi_logo::{pi_logo_lines, pi_wordmark, supports_pi_logo};
use crate::resources::brand::{APP_NAME, CONFIG_DIR_NAME};
use crate::settings::SettingsManager;
use crate::theme::{ThemeColor, theme};

/// What the user picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstTimeSetupResult {
    pub share_analytics: bool,
}

/// The question the dialog asks.
pub const FIRST_TIME_SETUP_QUESTION: &str = "Opt-in to anonymous usage data sharing?";

const ANALYTICS_OPTIONS: [(bool, &str); 2] = [(true, "Share anonymous usage data"), (false, "Don't share")];

const ANALYTICS_DESCRIPTION: &str = "Opting in stores a tracking identifier in settings.json and enables anonymous\nusage analytics. This helps us to better debug, reproduce, and resolve issues\nand bugs within Pi. You can observe what is shared using /privacy and make\nchanges anytime in settings.json.";

/// First-time setup dialog: analytics opt-in.
pub struct FirstTimeSetupComponent {
    container: Container,
    analytics_index: usize,
    on_submit: Box<dyn FnMut(FirstTimeSetupResult)>,
    on_cancel: Box<dyn FnMut()>,
}

impl FirstTimeSetupComponent {
    pub fn new(on_submit: impl FnMut(FirstTimeSetupResult) + 'static, on_cancel: impl FnMut() + 'static) -> Self {
        let mut component = Self {
            container: Container::new(),
            analytics_index: 0,
            on_submit: Box::new(on_submit),
            on_cancel: Box::new(on_cancel),
        };
        component.update();
        component
    }

    fn update(&mut self) {
        let theme = theme();
        let container = &mut self.container;
        container.clear();
        container.add_child(border());
        container.add_child(spacer(1));
        let logo = if supports_pi_logo() { pi_logo_lines().join("\n") } else { pi_wordmark() };
        container.add_child(text(&logo, 1, 0));
        container.add_child(spacer(1));
        let welcome = format!("Welcome to {APP_NAME}, the minimal coding agent.");
        container.add_child(text(&theme.fg(ThemeColor::Accent, &theme.bold(&welcome)), 1, 0));
        container.add_child(spacer(1));

        container.add_child(text(&theme.fg(ThemeColor::Text, FIRST_TIME_SETUP_QUESTION), 1, 0));
        container.add_child(text(&theme.fg(ThemeColor::Muted, ANALYTICS_DESCRIPTION), 1, 0));
        container.add_child(spacer(1));
        let labels: Vec<&str> = ANALYTICS_OPTIONS.iter().map(|(_, label)| *label).collect();
        add_option_list(container, &labels, self.analytics_index);

        container.add_child(spacer(1));
        let hints = format!(
            "{}  {}  {}",
            raw_key_hint("↑↓", "navigate"),
            key_hint("tui.select.confirm", "finish"),
            key_hint("tui.select.cancel", "skip setup"),
        );
        container.add_child(text(&hints, 1, 0));
        container.add_child(spacer(1));
        container.add_child(border());
    }

    fn move_selection(&mut self, delta: isize) {
        self.analytics_index = self.analytics_index.saturating_add_signed(delta).min(ANALYTICS_OPTIONS.len() - 1);
        self.update();
    }
}

fn add_option_list(container: &mut Container, labels: &[&str], selected_index: usize) {
    let theme = theme();
    for (index, label) in labels.iter().enumerate() {
        let selected = index == selected_index;
        let prefix = if selected { theme.fg(ThemeColor::Accent, "→ ") } else { "  ".to_string() };
        let label = theme.fg(if selected { ThemeColor::Accent } else { ThemeColor::Text }, label);
        container.add_child(text(&format!("{prefix}{label}"), 1, 0));
    }
}

impl Component for FirstTimeSetupComponent {
    fn render(&mut self, width: usize) -> Vec<String> {
        self.container.render(width)
    }

    fn handle_input(&mut self, data: &str) {
        let kb = get_keybindings();
        if kb.matches(data, "tui.select.up") || data == "k" {
            self.move_selection(-1);
        } else if kb.matches(data, "tui.select.down") || data == "j" {
            self.move_selection(1);
        } else if kb.matches(data, "tui.select.confirm") || data == "\n" {
            (self.on_submit)(FirstTimeSetupResult { share_analytics: ANALYTICS_OPTIONS[self.analytics_index].0 });
        } else if kb.matches(data, "tui.select.cancel") {
            (self.on_cancel)();
        }
    }

    fn handles_input(&self) -> bool {
        true
    }

    /// Rebuild on theme changes, e.g. when the system theme receives the terminal's colors.
    fn invalidate(&mut self) {
        self.update();
        self.container.invalidate();
    }
}

/// Persists a setup result the way upstream `showFirstTimeSetup` does.
pub fn apply_first_time_setup_result(settings: &SettingsManager, result: &FirstTimeSetupResult) {
    settings.set_enable_analytics(result.share_analytics);
    settings.flush();
}

/// Package, app, and config directory names of a build; forks and rebrands differ from the official ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DistributionMetadata<'a> {
    pub package_name: &'a str,
    pub app_name: &'a str,
    pub config_dir_name: &'a str,
}

const OFFICIAL_PACKAGE_NAME: &str = "@earendil-works/pi-coding-agent";

/// The package name of this build: the official one unless the build sets `PI_PACKAGE_NAME`.
pub const PACKAGE_NAME: &str = match option_env!("PI_PACKAGE_NAME") {
    Some(name) => name,
    None => OFFICIAL_PACKAGE_NAME,
};

/// This build's distribution metadata.
pub const DISTRIBUTION: DistributionMetadata<'static> =
    DistributionMetadata { package_name: PACKAGE_NAME, app_name: APP_NAME, config_dir_name: CONFIG_DIR_NAME };

fn is_official_distribution(distribution: &DistributionMetadata<'_>) -> bool {
    distribution.package_name == OFFICIAL_PACKAGE_NAME
        && distribution.app_name == "pi"
        && distribution.config_dir_name == ".pi"
}

/// Whether to run first-time setup: the official distribution, `PI_EXPERIMENTAL=1`, no custom agent
/// directory, and no `settings.json` yet.
pub fn should_run_first_time_setup(settings_path: &Path) -> bool {
    should_run_first_time_setup_with(&DISTRIBUTION, pi_ai::env::process_env_value, settings_path)
}

/// [`should_run_first_time_setup`] with an explicit distribution and environment lookup.
pub fn should_run_first_time_setup_with(
    distribution: &DistributionMetadata<'_>,
    env: impl Fn(&str) -> Option<String>,
    settings_path: &Path,
) -> bool {
    if !is_official_distribution(distribution) {
        return false;
    }
    if env("PI_EXPERIMENTAL").as_deref() != Some("1") {
        return false;
    }
    if env(&crate::resources::brand::agent_dir_env_var()).is_some_and(|dir| !dir.is_empty()) {
        return false;
    }
    !settings_path.exists()
}
