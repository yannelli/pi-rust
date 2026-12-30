//! Data and callbacks of the settings selector (upstream `SettingsConfig` and
//! `SettingsCallbacks`).

use std::collections::BTreeMap;

use pi_agent::QueueMode;
use pi_ai::{Model, ThinkingLevel, Transport};
use pi_tui::list_overflow::ListOverflow;

use crate::settings::defaults::{
    DEFAULT_HTTP_IDLE_TIMEOUT_MS, DEFAULT_THINKING_LEVEL, PROVIDER_MAX_RETRY_DELAY_MS, RETRY_BASE_DELAY_MS,
    RETRY_ENABLED, RETRY_MAX_AGENT_DELAY_MS, RETRY_MAX_RETRIES,
};
use crate::settings::schema::{
    CacheWarmingMode, DoubleEscapeAction, FullscreenExitOutput, FullscreenScrollbar, MermaidRenderingMode, Notice,
    NoticeSettings, ProviderIdentity, ReleaseChannel, SessionShareDestination, SessionShareExpiry, SessionShareViewer,
    SessionShareVisibility, TreeFilterMode, TuiMode,
};
use crate::settings::{ProviderRetryConfig, QuietStartup, RetryConfig};
use crate::theme::{SYSTEM_THEME_NAME, TerminalTheme};

/// HTTP idle timeout choices of the selector, with their labels (upstream `HTTP_IDLE_TIMEOUT_CHOICES`).
pub const HTTP_IDLE_TIMEOUT_CHOICES: [(&str, u64); 5] =
    [("30 sec", 30_000), ("1 min", 60_000), ("2 min", 120_000), ("5 min", 300_000), ("disabled", 0)];

/// The choice label of a timeout, or `<seconds> sec`.
pub fn format_http_idle_timeout_ms(timeout_ms: u64) -> String {
    if let Some((label, _)) = HTTP_IDLE_TIMEOUT_CHOICES.iter().find(|(_, ms)| *ms == timeout_ms) {
        return (*label).to_string();
    }
    if timeout_ms.is_multiple_of(1000) {
        format!("{} sec", timeout_ms / 1000)
    } else {
        format!("{} sec", timeout_ms as f64 / 1000.0)
    }
}

/// `defaultProjectTrust`: what happens when nothing else decides project trust.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DefaultProjectTrust {
    #[default]
    Ask,
    Always,
    Never,
}

impl DefaultProjectTrust {
    pub const ALL: [Self; 3] = [Self::Ask, Self::Always, Self::Never];

    /// The settings value: `ask`, `always`, or `never`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Always => "always",
            Self::Never => "never",
        }
    }

    /// The label shown in the selector.
    pub fn label(self) -> &'static str {
        match self {
            Self::Ask => "Ask",
            Self::Always => "Always trust",
            Self::Never => "Never trust",
        }
    }

    /// Parses a settings value; anything else is `Ask`.
    pub fn from_setting(value: &str) -> Self {
        Self::ALL.into_iter().find(|trust| trust.as_str() == value).unwrap_or_default()
    }
}

/// Current values shown by the settings selector.
#[derive(Clone, Debug)]
pub struct SettingsConfig {
    pub auto_compact: bool,
    /// `provider/modelId`, or `not set`.
    pub default_model: String,
    pub current_model: Option<Model>,
    pub available_default_models: Vec<Model>,
    pub show_images: bool,
    pub image_width_cells: u64,
    pub auto_resize_images: bool,
    pub block_images: bool,
    pub enable_skill_commands: bool,
    pub steering_mode: QueueMode,
    pub follow_up_mode: QueueMode,
    pub transport: Transport,
    pub session_share_destination: SessionShareDestination,
    pub session_share_viewer: SessionShareViewer,
    pub session_share_expiry: SessionShareExpiry,
    pub session_share_visibility: SessionShareVisibility,
    pub http_idle_timeout_ms: u64,
    pub cache_warming_mode: CacheWarmingMode,
    pub retry: RetryConfig,
    pub provider_retry: ProviderRetryConfig,
    pub disabled_providers: Vec<String>,
    pub available_providers: Vec<(String, String)>,
    /// The global default thinking level.
    pub thinking_level: ThinkingLevel,
    pub available_thinking_levels: Vec<ThinkingLevel>,
    /// Per-model overrides keyed by `provider/modelId`.
    pub model_thinking_levels: BTreeMap<String, ThinkingLevel>,
    pub remember_last_model: bool,
    /// The theme setting: a name or a `light/dark` pair.
    pub current_theme: String,
    pub terminal_theme: TerminalTheme,
    pub available_themes: Vec<String>,
    pub hide_thinking_block: bool,
    pub mermaid_rendering_mode: MermaidRenderingMode,
    pub show_link_urls: bool,
    pub collapse_changelog: bool,
    pub enable_install_telemetry: bool,
    pub release_channel: ReleaseChannel,
    pub provider_identity: ProviderIdentity,
    pub double_escape_action: DoubleEscapeAction,
    pub tree_filter_mode: TreeFilterMode,
    pub show_hardware_cursor: bool,
    pub editor_padding_x: u64,
    /// `0` or `1`.
    pub output_pad: u8,
    pub autocomplete_max_visible: u64,
    pub list_overflow: ListOverflow,
    pub quiet_startup: QuietStartup,
    pub default_project_trust: DefaultProjectTrust,
    pub clear_on_shrink: bool,
    pub show_terminal_progress: bool,
    pub tui_mode: TuiMode,
    pub fullscreen_exit_output: FullscreenExitOutput,
    pub fullscreen_scrollbar: FullscreenScrollbar,
    pub fullscreen_copy_on_select: bool,
    /// Lines per wheel event; `None` is `auto`.
    pub fullscreen_wheel_scroll_lines: Option<u64>,
    /// Unset notices show their defaults.
    pub notices: NoticeSettings,
}

/// Upstream `SETTINGS_DEFAULTS`, with no models and no themes.
impl Default for SettingsConfig {
    fn default() -> Self {
        Self {
            auto_compact: true,
            default_model: "not set".into(),
            current_model: None,
            available_default_models: Vec::new(),
            show_images: true,
            image_width_cells: 60,
            auto_resize_images: true,
            block_images: false,
            enable_skill_commands: true,
            steering_mode: QueueMode::OneAtATime,
            follow_up_mode: QueueMode::OneAtATime,
            transport: Transport::Auto,
            session_share_destination: SessionShareDestination::Auto,
            session_share_viewer: SessionShareViewer::PiDev,
            session_share_expiry: SessionShareExpiry::Never,
            session_share_visibility: SessionShareVisibility::Link,
            http_idle_timeout_ms: DEFAULT_HTTP_IDLE_TIMEOUT_MS,
            cache_warming_mode: CacheWarmingMode::Idle,
            retry: RetryConfig {
                enabled: RETRY_ENABLED,
                max_retries: RETRY_MAX_RETRIES,
                base_delay_ms: RETRY_BASE_DELAY_MS,
                max_agent_delay_ms: RETRY_MAX_AGENT_DELAY_MS,
            },
            provider_retry: ProviderRetryConfig {
                max_retry_delay_ms: PROVIDER_MAX_RETRY_DELAY_MS,
                ..ProviderRetryConfig::default()
            },
            disabled_providers: Vec::new(),
            available_providers: Vec::new(),
            thinking_level: DEFAULT_THINKING_LEVEL,
            available_thinking_levels: ThinkingLevel::ALL.to_vec(),
            model_thinking_levels: BTreeMap::new(),
            remember_last_model: true,
            current_theme: SYSTEM_THEME_NAME.into(),
            terminal_theme: TerminalTheme::Dark,
            available_themes: Vec::new(),
            hide_thinking_block: false,
            mermaid_rendering_mode: MermaidRenderingMode::Streaming,
            show_link_urls: false,
            collapse_changelog: false,
            enable_install_telemetry: false,
            release_channel: ReleaseChannel::Stable,
            provider_identity: ProviderIdentity::Pi,
            double_escape_action: DoubleEscapeAction::Tree,
            tree_filter_mode: TreeFilterMode::Default,
            show_hardware_cursor: false,
            editor_padding_x: 0,
            output_pad: 1,
            autocomplete_max_visible: 5,
            list_overflow: ListOverflow::Truncate,
            quiet_startup: QuietStartup::Off,
            default_project_trust: DefaultProjectTrust::Ask,
            clear_on_shrink: false,
            show_terminal_progress: false,
            tui_mode: TuiMode::Fullscreen,
            fullscreen_exit_output: FullscreenExitOutput::Transcript,
            fullscreen_scrollbar: FullscreenScrollbar::Auto,
            fullscreen_copy_on_select: true,
            fullscreen_wheel_scroll_lines: None,
            notices: NoticeSettings::DEFAULTS,
        }
    }
}

/// A change callback.
pub type OnChange<T> = Box<dyn FnMut(T)>;
/// A callback receiving text, such as a theme setting.
pub type OnText = Box<dyn FnMut(&str)>;
/// Receives a provider, a model id, and a thinking level.
pub type OnModelLevel = Box<dyn FnMut(&str, &str, ThinkingLevel)>;
/// Receives a provider and a model id.
pub type OnModel = Box<dyn FnMut(&str, &str)>;
/// Receives a notice and whether it is shown.
pub type OnNotice = Box<dyn FnMut(Notice, bool)>;

/// Called when the user changes a setting. They run on the UI thread while the selector is
/// borrowed; use [`super::SettingsSelector::value_updater`] to correct a shown value.
pub struct SettingsCallbacks {
    pub on_auto_compact_change: OnChange<bool>,
    pub on_show_images_change: OnChange<bool>,
    pub on_image_width_cells_change: OnChange<u64>,
    pub on_auto_resize_images_change: OnChange<bool>,
    pub on_block_images_change: OnChange<bool>,
    pub on_enable_skill_commands_change: OnChange<bool>,
    pub on_steering_mode_change: OnChange<QueueMode>,
    pub on_follow_up_mode_change: OnChange<QueueMode>,
    pub on_transport_change: OnChange<Transport>,
    pub on_session_share_destination_change: OnChange<SessionShareDestination>,
    pub on_session_share_viewer_change: OnChange<SessionShareViewer>,
    pub on_session_share_expiry_change: OnChange<SessionShareExpiry>,
    pub on_session_share_visibility_change: OnChange<SessionShareVisibility>,
    pub on_http_idle_timeout_ms_change: OnChange<u64>,
    pub on_cache_warming_mode_change: OnChange<CacheWarmingMode>,
    pub on_retry_enabled_change: OnChange<bool>,
    pub on_retry_max_retries_change: OnChange<u32>,
    pub on_retry_base_delay_ms_change: OnChange<u64>,
    pub on_retry_max_agent_delay_ms_change: OnChange<u64>,
    pub on_provider_timeout_ms_change: OnChange<Option<u64>>,
    pub on_provider_max_retries_change: OnChange<Option<u32>>,
    pub on_provider_max_retry_delay_ms_change: OnChange<u64>,
    pub on_disabled_providers_change: OnChange<Vec<String>>,
    pub on_remember_last_model_change: OnChange<bool>,
    /// Receives the provider, the model id, and the level.
    pub on_model_thinking_level_change: OnModelLevel,
    /// Receives the provider and the model id.
    pub on_model_thinking_level_remove: OnModel,
    /// Receives the new theme setting.
    pub on_theme_change: OnText,
    /// Receives a theme setting to show while browsing; the host routes it to
    /// `InteractiveThemeController::preview`.
    pub on_theme_preview: Option<OnText>,
    pub on_hide_thinking_block_change: OnChange<bool>,
    pub on_mermaid_rendering_mode_change: OnChange<MermaidRenderingMode>,
    pub on_show_link_urls_change: OnChange<bool>,
    pub on_collapse_changelog_change: OnChange<bool>,
    pub on_enable_install_telemetry_change: OnChange<bool>,
    pub on_release_channel_change: OnChange<ReleaseChannel>,
    pub on_provider_identity_change: OnChange<ProviderIdentity>,
    pub on_double_escape_action_change: OnChange<DoubleEscapeAction>,
    pub on_tree_filter_mode_change: OnChange<TreeFilterMode>,
    pub on_show_hardware_cursor_change: OnChange<bool>,
    pub on_editor_padding_x_change: OnChange<u64>,
    pub on_output_pad_change: OnChange<u8>,
    pub on_autocomplete_max_visible_change: OnChange<u64>,
    pub on_list_overflow_change: OnChange<ListOverflow>,
    pub on_quiet_startup_change: OnChange<QuietStartup>,
    pub on_default_project_trust_change: OnChange<DefaultProjectTrust>,
    pub on_clear_on_shrink_change: OnChange<bool>,
    pub on_show_terminal_progress_change: OnChange<bool>,
    pub on_tui_mode_change: OnChange<TuiMode>,
    pub on_fullscreen_exit_output_change: OnChange<FullscreenExitOutput>,
    pub on_fullscreen_scrollbar_change: OnChange<FullscreenScrollbar>,
    pub on_fullscreen_copy_on_select_change: OnChange<bool>,
    /// `None` is `auto`.
    pub on_fullscreen_wheel_scroll_lines_change: OnChange<Option<u64>>,
    /// Receives the notice and whether it is shown.
    pub on_notice_change: OnNotice,
    pub on_cancel: Box<dyn FnMut()>,
}

fn ignore<T>() -> OnChange<T> {
    Box::new(|_| {})
}

/// Callbacks that do nothing; set the ones the host needs.
impl Default for SettingsCallbacks {
    fn default() -> Self {
        Self {
            on_auto_compact_change: ignore(),
            on_show_images_change: ignore(),
            on_image_width_cells_change: ignore(),
            on_auto_resize_images_change: ignore(),
            on_block_images_change: ignore(),
            on_enable_skill_commands_change: ignore(),
            on_steering_mode_change: ignore(),
            on_follow_up_mode_change: ignore(),
            on_transport_change: ignore(),
            on_session_share_destination_change: ignore(),
            on_session_share_viewer_change: ignore(),
            on_session_share_expiry_change: ignore(),
            on_session_share_visibility_change: ignore(),
            on_http_idle_timeout_ms_change: ignore(),
            on_cache_warming_mode_change: ignore(),
            on_retry_enabled_change: ignore(),
            on_retry_max_retries_change: ignore(),
            on_retry_base_delay_ms_change: ignore(),
            on_retry_max_agent_delay_ms_change: ignore(),
            on_provider_timeout_ms_change: ignore(),
            on_provider_max_retries_change: ignore(),
            on_provider_max_retry_delay_ms_change: ignore(),
            on_disabled_providers_change: ignore(),
            on_remember_last_model_change: ignore(),
            on_model_thinking_level_change: Box::new(|_, _, _| {}),
            on_model_thinking_level_remove: Box::new(|_, _| {}),
            on_theme_change: Box::new(|_| {}),
            on_theme_preview: None,
            on_hide_thinking_block_change: ignore(),
            on_mermaid_rendering_mode_change: ignore(),
            on_show_link_urls_change: ignore(),
            on_collapse_changelog_change: ignore(),
            on_enable_install_telemetry_change: ignore(),
            on_release_channel_change: ignore(),
            on_provider_identity_change: ignore(),
            on_double_escape_action_change: ignore(),
            on_tree_filter_mode_change: ignore(),
            on_show_hardware_cursor_change: ignore(),
            on_editor_padding_x_change: ignore(),
            on_output_pad_change: ignore(),
            on_autocomplete_max_visible_change: ignore(),
            on_list_overflow_change: ignore(),
            on_quiet_startup_change: ignore(),
            on_default_project_trust_change: ignore(),
            on_clear_on_shrink_change: ignore(),
            on_show_terminal_progress_change: ignore(),
            on_tui_mode_change: ignore(),
            on_fullscreen_exit_output_change: ignore(),
            on_fullscreen_scrollbar_change: ignore(),
            on_fullscreen_copy_on_select_change: ignore(),
            on_fullscreen_wheel_scroll_lines_change: ignore(),
            on_notice_change: Box::new(|_, _| {}),
            on_cancel: Box::new(|| {}),
        }
    }
}
