//! Typed `settings.json` keys (upstream `core/settings-schema.ts`). Every key is optional;
//! accessors on [`super::SettingsManager`] apply the defaults. Keys whose type is a union
//! (for example `quietStartup: true | "header"`) keep the raw JSON value.

use std::collections::BTreeMap;

use pi_agent::QueueMode;
use pi_ai::{ThinkingLevel, Transport};
pub use pi_tui::list_overflow::ListOverflow;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::resources::ContextExposure;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactionModelOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_recent_tokens: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactionSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_recent_tokens: Option<u64>,
    /// Keyed by exact `provider/modelId`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_overrides: Option<BTreeMap<String, CompactionModelOverride>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchSummarySettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve_tokens: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_prompt: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderRetrySettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_retries: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_retry_delay_ms: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetrySettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_retries: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_delay_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_agent_delay_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderRetrySettings>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_images: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_width_cells: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_on_shrink: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_terminal_progress: Option<bool>,
    /// `true`, `false`, or `"auto"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hyperlinks: Option<Value>,
    /// `"kitty"`, `"iterm2"`, `"auto"`, or `false`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<Value>,
    /// `true`, `false`, or `"auto"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub true_color: Option<Value>,
    /// pi-rust extension: how to notify when a long run finishes; `auto` by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify_on_finish: Option<NotifyOnFinish>,
    /// pi-rust extension: the shortest run in seconds that notifies; 10 by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify_min_seconds: Option<f64>,
    /// Legacy pi-rust key: `true`, `false`, or an object of iTerm2 features. `marketplace:iterm2` reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iterm2: Option<Value>,
}

/// Legacy `terminal.iterm2`: the iTerm2 features to use. `true` turns on all of them; in an
/// object, a feature that is not named is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ITerm2Features {
    pub tab_color: bool,
    pub badge: bool,
    pub user_vars: bool,
    pub attention: bool,
    pub cwd: bool,
}

impl ITerm2Features {
    pub fn from_value(value: Option<&Value>) -> Self {
        let on = |key: &str| match value {
            Some(Value::Bool(enabled)) => *enabled,
            Some(Value::Object(object)) => object.get(key).and_then(Value::as_bool).unwrap_or(true),
            _ => false,
        };
        Self {
            tab_color: on("tabColor"),
            badge: on("badge"),
            user_vars: on("userVars"),
            attention: on("attention"),
            cwd: on("cwd"),
        }
    }

    pub fn any(&self) -> bool {
        self.tab_color || self.badge || self.user_vars || self.attention || self.cwd
    }
}

/// `terminal.notifyOnFinish` (pi-rust extension): `auto` picks OSC 777, OSC 99, OSC 9, or BEL
/// for the terminal, `osc` always sends an OSC notification, and `bell` sends BEL.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotifyOnFinish {
    #[default]
    Auto,
    Off,
    Bell,
    Osc,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_resize: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_images: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThinkingBudgetsSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimal: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub medium: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MermaidRenderingMode {
    Off,
    Final,
    #[default]
    Streaming,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkdownSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_block_indent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mermaid: Option<MermaidRenderingMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_link_urls: Option<bool>,
}

/// A transcript notice of the `notices` setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// A response re-bills a significant part of the prompt cache.
    CacheMisses,
    /// The cost of cache warming requests.
    CacheWarming,
    /// The cost of compactions and branch summaries.
    CompactionCosts,
    /// A provider drops reasoning items from a request.
    ReasoningDrops,
}

impl Notice {
    pub const ALL: [Notice; 4] =
        [Notice::CacheMisses, Notice::CacheWarming, Notice::CompactionCosts, Notice::ReasoningDrops];

    /// The key in `notices`, such as `cacheMisses`.
    pub fn key(self) -> &'static str {
        match self {
            Notice::CacheMisses => "cacheMisses",
            Notice::CacheWarming => "cacheWarming",
            Notice::CompactionCosts => "compactionCosts",
            Notice::ReasoningDrops => "reasoningDrops",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|notice| notice.key() == key)
    }
}

/// `notices`: which transcript notices to show (upstream `NoticeSettings`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoticeSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_misses: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_warming: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction_costs: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_drops: Option<bool>,
}

impl NoticeSettings {
    /// Upstream `SETTINGS_DEFAULTS.notices`: every notice is off.
    pub const DEFAULTS: NoticeSettings = NoticeSettings {
        cache_misses: Some(false),
        cache_warming: Some(false),
        compaction_costs: Some(false),
        reasoning_drops: Some(false),
    };

    pub fn get(&self, notice: Notice) -> Option<bool> {
        match notice {
            Notice::CacheMisses => self.cache_misses,
            Notice::CacheWarming => self.cache_warming,
            Notice::CompactionCosts => self.compaction_costs,
            Notice::ReasoningDrops => self.reasoning_drops,
        }
    }

    pub fn set(&mut self, notice: Notice, shown: Option<bool>) {
        match notice {
            Notice::CacheMisses => self.cache_misses = shown,
            Notice::CacheWarming => self.cache_warming = shown,
            Notice::CompactionCosts => self.compaction_costs = shown,
            Notice::ReasoningDrops => self.reasoning_drops = shown,
        }
    }

    /// Whether `notice` is shown; an unset notice follows its default.
    pub fn shown(&self, notice: Notice) -> bool {
        self.get(notice).or(Self::DEFAULTS.get(notice)).unwrap_or(false)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodemodeMode {
    #[default]
    On,
    Only,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodemodeSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<CodemodeMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline_budget: Option<f64>,
}

/// `promptHistory` (pi-rust extension): prompts saved in `<agent dir>/prompt-history.jsonl`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptHistorySettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_entries: Option<f64>,
}

/// Legacy pi-rust `statusLine`, read by `marketplace:statusline`. `type` is `"builtin"`,
/// `"command"`, `"claude"`, `"cursor"`, `"codex"`, or `"off"`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusLineSettings {
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_interval: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// The chip shape; `style` is its older name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icons: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
    /// Segment names for one line, or a list of lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segments: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub separator: Option<String>,
    /// Segment name to a theme color token or `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors: Option<BTreeMap<String, String>>,
}

/// A `packages` entry: a source string, or an object with resource filters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PackageSource {
    Source(String),
    Filtered(PackageFilter),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageFilter {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autoload: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompts: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub themes: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DoubleEscapeAction {
    Fork,
    #[default]
    Tree,
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TreeFilterMode {
    #[default]
    Default,
    NoTools,
    UserOnly,
    LabeledOnly,
    All,
}

/// Where `/share` uploads: `auto` uses the pi-rust.com account when signed in, else Radius when
/// signed in, else a GitHub gist. `pi-rust` is a pi-rust extension.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionShareDestination {
    #[default]
    Auto,
    Gist,
    Radius,
    #[serde(rename = "pi-rust")]
    PiRust,
}

/// `sessionShareViewer` (pi-rust extension): the viewer that gist links from `/share` open. The
/// default is upstream's pi.dev, so `/share` works as in upstream pi until the user picks pi-rust.com.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionShareViewer {
    #[serde(rename = "pi-rust")]
    PiRust,
    #[default]
    #[serde(rename = "pi.dev")]
    PiDev,
}

/// `sessionShareExpiry` (pi-rust extension): when shares to a pi-rust.com account expire.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionShareExpiry {
    #[default]
    #[serde(rename = "never")]
    Never,
    #[serde(rename = "1h")]
    Hour,
    #[serde(rename = "1d")]
    Day,
    #[serde(rename = "7d")]
    Week,
    #[serde(rename = "30d")]
    Month,
}

impl SessionShareExpiry {
    /// Seconds until a new share expires; `None` when it never does.
    pub fn seconds(self) -> Option<u64> {
        const HOUR: u64 = 60 * 60;
        match self {
            Self::Never => None,
            Self::Hour => Some(HOUR),
            Self::Day => Some(24 * HOUR),
            Self::Week => Some(7 * 24 * HOUR),
            Self::Month => Some(30 * 24 * HOUR),
        }
    }
}

/// `sessionShareVisibility` (pi-rust extension): who can open shares on a pi-rust.com account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionShareVisibility {
    /// Anyone with the unlisted link.
    #[default]
    #[serde(rename = "link")]
    Link,
    /// Only the owner, signed in to pi-rust.com.
    #[serde(rename = "private")]
    Private,
}

/// `providerIdentity` (pi-rust extension): how model provider requests identify the client.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderIdentity {
    /// Upstream pi at the version this port has parity with, attributed to pi.dev.
    #[default]
    Pi,
    /// pi-rust at its own version, attributed to pi-rust.com.
    PiRust,
}

/// `releaseChannel` (pi-rust extension): the releases that the update check and `pi update --self`
/// follow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReleaseChannel {
    #[default]
    Stable,
    /// The newest dev build, once a day.
    Nightly,
    /// A build after merges to main.
    Dev,
}

impl ReleaseChannel {
    pub const NAMES: &[&str] = &["stable", "nightly", "dev"];

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "stable" => Some(Self::Stable),
            "nightly" => Some(Self::Nightly),
            "dev" => Some(Self::Dev),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Nightly => "nightly",
            Self::Dev => "dev",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CacheWarmingMode {
    Off,
    Streaming,
    #[default]
    Idle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TuiMode {
    Regular,
    #[default]
    Fullscreen,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FullscreenExitOutput {
    #[default]
    Transcript,
    ResumeHint,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FullscreenScrollbar {
    #[default]
    Auto,
    Always,
    Hidden,
}

/// `extensionRuntime` (pi-rust extension): the engine that runs extensions. `auto` picks Node
/// when a loaded package asks for it (`pi.runtime: "node"`) or ships a `.node` addon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExtensionRuntime {
    #[default]
    QuickJs,
    Node,
    Auto,
}

impl ExtensionRuntime {
    pub const NAMES: &[&str] = &["quickjs", "node", "auto"];

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "quickjs" => Some(Self::QuickJs),
            "node" => Some(Self::Node),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::QuickJs => "quickjs",
            Self::Node => "node",
            Self::Auto => "auto",
        }
    }
}

/// Every `settings.json` key. `extra` keeps keys this version does not know.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default, rename = "$schema", skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_changelog_version: Option<String>,
    /// Last seen changelog version per extension package, keyed by `get_source_package_key`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extension_changelog_versions: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_thinking_level: Option<ThinkingLevel>,
    /// pi-rust extension: fast mode for models that support it; off by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast_mode: Option<bool>,
    /// pi-rust extension: every user model switch saves the default model; on by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remember_last_model: Option<bool>,
    /// Keyed by `provider/modelId`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_thinking_levels: Option<BTreeMap<String, ThinkingLevel>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<Transport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_share_destination: Option<SessionShareDestination>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_share_viewer: Option<SessionShareViewer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_share_expiry: Option<SessionShareExpiry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_share_visibility: Option<SessionShareVisibility>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steering_mode: Option<QueueMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_up_mode: Option<QueueMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction: Option<CompactionSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_summary: Option<BranchSummarySettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry: Option<RetrySettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_thinking_block: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_editor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell_path: Option<String>,
    /// `true`, `false`, or `"header"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_startup: Option<Value>,
    /// `"ask"`, `"always"`, or `"never"`; read from global settings only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_project_trust: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell_command_prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npm_command: Option<Vec<String>>,
    /// Global only. Argv `pi update` runs to update pi itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_update_command: Option<Vec<String>>,
    /// Global only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_channel: Option<ReleaseChannel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapse_changelog: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_install_telemetry: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_identity: Option<ProviderIdentity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_analytics: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracking_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packages: Option<Vec<PackageSource>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompts: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub themes: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_skill_commands: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<TerminalSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<ImageSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled_models: Option<Vec<String>>,
    /// Global-only provider ids excluded from model selection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled_providers: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_tools: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub double_escape_action: Option<DoubleEscapeAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree_filter_mode: Option<TreeFilterMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_budgets: Option<ThinkingBudgetsSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_padding_x: Option<f64>,
    /// `0` or `1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_pad: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autocomplete_max_visible: Option<f64>,
    /// pi-rust extension: fitting of selectable list rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_overflow: Option<ListOverflow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_history: Option<PromptHistorySettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_line: Option<StatusLineSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_hardware_cursor: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markdown: Option<MarkdownSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notices: Option<NoticeSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codemode: Option<CodemodeSettings>,
    /// pi-rust extension: `direct` or `deferred` for each context kind, such as `skill` or `agent`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_exposure: Option<BTreeMap<String, ContextExposure>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_dir: Option<String>,
    /// Global only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_proxy: Option<String>,
    /// Milliseconds, or `"disabled"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_idle_timeout_ms: Option<Value>,
    /// Global only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_warming: Option<CacheWarmingMode>,
    /// Milliseconds, or `"disabled"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub websocket_connect_timeout_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tui_mode: Option<TuiMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fullscreen_exit_output: Option<FullscreenExitOutput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fullscreen_scrollbar: Option<FullscreenScrollbar>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fullscreen_copy_on_select: Option<bool>,
    /// Lines per wheel event (1 to 100), or `"auto"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fullscreen_wheel_scroll_lines: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extension_runtime: Option<ExtensionRuntime>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Top-level keys of upstream `SettingsSchema` and the pi-rust additions. Extensions cannot
/// write them through `settings.set`.
pub const PI_SETTINGS_KEYS: &[&str] = &[
    "$schema",
    "lastChangelogVersion",
    "extensionChangelogVersions",
    "defaultProvider",
    "defaultModel",
    "defaultThinkingLevel",
    "modelThinkingLevels",
    "transport",
    "sessionShareDestination",
    "sessionShareViewer",
    "sessionShareExpiry",
    "sessionShareVisibility",
    "steeringMode",
    "followUpMode",
    "theme",
    "compaction",
    "branchSummary",
    "retry",
    "hideThinkingBlock",
    "externalEditor",
    "shellPath",
    "quietStartup",
    "defaultProjectTrust",
    "shellCommandPrefix",
    "npmCommand",
    "selfUpdateCommand",
    "releaseChannel",
    "collapseChangelog",
    "enableInstallTelemetry",
    "providerIdentity",
    "enableAnalytics",
    "trackingId",
    "packages",
    "extensions",
    "deviceId",
    "skills",
    "prompts",
    "themes",
    "enableSkillCommands",
    "terminal",
    "images",
    "enabledModels",
    "defaultTools",
    "doubleEscapeAction",
    "treeFilterMode",
    "thinkingBudgets",
    "editorPaddingX",
    "outputPad",
    "autocompleteMaxVisible",
    "listOverflow",
    "showHardwareCursor",
    "markdown",
    "warnings",
    "notices",
    "codemode",
    "contextExposure",
    "sessionDir",
    "httpProxy",
    "httpIdleTimeoutMs",
    "cacheWarming",
    "websocketConnectTimeoutMs",
    "tuiMode",
    "fullscreenExitOutput",
    "fullscreenScrollbar",
    "fullscreenCopyOnSelect",
    "fullscreenWheelScrollLines",
    "queueMode",
    "websockets",
    "showCacheMissNotices",
    "extensionRuntime",
    "fastMode",
    "rememberLastModel",
    "disabledProviders",
    "acpAgents",
    "acpRegistryUrl",
];

/// Typed settings from a JSON object. Keys that do not match the schema are dropped and
/// reported as `(key, message)`; unknown keys go to `extra`.
pub fn parse_settings(map: &Map<String, Value>) -> (Settings, Vec<(String, String)>) {
    if let Ok(settings) = serde_json::from_value::<Settings>(Value::Object(map.clone())) {
        return (settings, Vec::new());
    }
    let mut valid = Map::new();
    let mut problems = Vec::new();
    for (key, value) in map {
        let single = Map::from_iter([(key.clone(), value.clone())]);
        match serde_json::from_value::<Settings>(Value::Object(single)) {
            Ok(_) => {
                valid.insert(key.clone(), value.clone());
            }
            Err(error) => {
                let message = error.to_string();
                let message = message.split(" at line ").next().unwrap_or(&message).to_string();
                problems.push((key.clone(), message));
            }
        }
    }
    (serde_json::from_value(Value::Object(valid)).unwrap_or_default(), problems)
}
