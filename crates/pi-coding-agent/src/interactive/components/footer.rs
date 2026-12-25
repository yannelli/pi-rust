//! The footer: cwd, git branch, session name, token and cost totals, context use, and the model
//! with its thinking level (upstream `components/footer.ts`).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pi_ai::{Message, ThinkingLevel};
use pi_tui::utils::truncate_to_width_with;
use pi_tui::{Component, visible_width};

use crate::agent_session::AgentSession;
use crate::compaction::ContextUsage;
use crate::config::home_dir;
use crate::interactive::footer_data::FooterData;
use crate::interactive::util::{format_tokens, resolve_lexically};
use crate::session::EntryData;
use crate::session::usage::UsageTotals;
use crate::theme::{ThemeColor, theme};

/// Newlines, tabs, and repeated spaces collapse to single spaces.
fn sanitize_status_text(text: &str) -> String {
    text.split(['\r', '\n', '\t', ' ']).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

/// `cwd` with the home directory shown as `~`.
pub fn format_cwd_for_footer(cwd: &Path, home: Option<&Path>) -> String {
    let Some(home) = home else { return cwd.display().to_string() };
    let resolved_cwd = resolve_lexically(cwd, Path::new("/"));
    let resolved_home = resolve_lexically(home, Path::new("/"));
    match resolved_cwd.strip_prefix(&resolved_home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        Err(_) => cwd.display().to_string(),
    }
}

/// The model fields the footer shows.
#[derive(Clone, Debug, PartialEq)]
pub struct FooterModel {
    pub provider: String,
    pub id: String,
    pub reasoning: bool,
}

/// What the footer knows about the session, rebuilt on every render.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FooterSnapshot {
    pub cwd: PathBuf,
    pub home: Option<PathBuf>,
    pub branch: Option<String>,
    pub session_name: Option<String>,
    pub totals: UsageTotals,
    pub cache_hit_rate: Option<f64>,
    pub context: Option<ContextUsage>,
    pub context_window: Option<u64>,
    pub auto_compact: bool,
    pub model: Option<FooterModel>,
    pub thinking: ThinkingLevel,
    /// Fast mode is on and the model supports it.
    pub fast: bool,
    pub fast_available: bool,
    pub routed: Option<(String, Option<ThinkingLevel>)>,
    /// The login of the latest request for the provider of the limits model, such as `anthropic-2`.
    pub auth_provider: Option<String>,
    pub subscription: bool,
}

impl FooterSnapshot {
    /// Context use in percent, when known.
    pub fn context_percent(&self) -> Option<f64> {
        self.context.as_ref().and_then(|usage| usage.percent)
    }
}

#[derive(Clone, PartialEq)]
struct StatsKey {
    session_id: String,
    leaf_id: Option<String>,
    entry_count: usize,
    limits_model: Option<(String, String)>,
}

struct SessionStats {
    key: StatsKey,
    session: usize,
    totals: UsageTotals,
    latest_cache_hit_rate: Option<f64>,
    context_usage: Option<ContextUsage>,
    /// The key `context_usage` was computed for, and when.
    context_computed: Option<(StatsKey, Instant)>,
}

/// During a run, context use is computed again at most this often. Each computation projects the
/// whole context while it holds the session lock that the agent loop also needs.
const CONTEXT_USAGE_INTERVAL: Duration = Duration::from_millis(500);

/// Whether the context use computed at `computed` is out of date for `key`.
fn context_usage_due(computed: Option<&(StatsKey, Instant)>, key: &StatsKey, run_active: bool, now: Instant) -> bool {
    match computed {
        Some((computed_key, _)) if computed_key == key => false,
        Some((_, at)) if run_active => now.saturating_duration_since(*at) >= CONTEXT_USAGE_INTERVAL,
        _ => true,
    }
}

/// The physical model and level a virtual model routed the latest request to.
fn routed_model(session: &AgentSession) -> Option<(String, Option<ThinkingLevel>)> {
    session.routed_model().map(|routed| (routed.model.id, routed.thinking_level))
}

pub struct FooterComponent {
    session: Arc<AgentSession>,
    data: Rc<RefCell<FooterData>>,
    auto_compact_enabled: bool,
    stats: Option<SessionStats>,
}

impl FooterComponent {
    pub fn new(session: Arc<AgentSession>, data: Rc<RefCell<FooterData>>) -> Self {
        Self { session, data, auto_compact_enabled: true, stats: None }
    }

    pub fn set_session(&mut self, session: Arc<AgentSession>) {
        self.session = session;
    }

    pub fn set_auto_compact_enabled(&mut self, enabled: bool) {
        self.auto_compact_enabled = enabled;
    }

    fn session_stats(&mut self) -> &SessionStats {
        let session = &self.session;
        let limits_model = session.limits_model().map(|model| (model.provider, model.id));
        let key = {
            let manager = session.session_manager();
            StatsKey {
                session_id: manager.id().to_string(),
                leaf_id: manager.leaf_id().map(String::from),
                entry_count: manager.entry_count(),
                limits_model,
            }
        };
        let session_ptr = Arc::as_ptr(session) as usize;
        let previous = self.stats.take().filter(|stats| stats.session == session_ptr);
        let mut stats = match previous {
            Some(stats) if stats.key == key => stats,
            previous => {
                let (context_usage, context_computed) =
                    previous.map(|stats| (stats.context_usage, stats.context_computed)).unwrap_or_default();
                let (totals, latest_cache_hit_rate) = Self::usage_totals(session);
                SessionStats {
                    key,
                    session: session_ptr,
                    totals,
                    latest_cache_hit_rate,
                    context_usage,
                    context_computed,
                }
            }
        };
        let now = Instant::now();
        if context_usage_due(stats.context_computed.as_ref(), &stats.key, session.is_streaming(), now) {
            stats.context_usage = session.context_usage();
            stats.context_computed = Some((stats.key.clone(), now));
        }
        self.stats.insert(stats)
    }

    /// Token and cost totals of every entry, and the cache hit rate of the latest response.
    fn usage_totals(session: &AgentSession) -> (UsageTotals, Option<f64>) {
        let mut totals = UsageTotals::default();
        let mut latest_cache_hit_rate = None;
        {
            let manager = session.session_manager();
            for entry in manager.entries() {
                let Some(data) = entry.metadata_view() else { continue };
                match data {
                    EntryData::Usage(usage) => totals.add(&usage.usage),
                    EntryData::Message(Message::Assistant(assistant)) => {
                        let usage = &assistant.usage;
                        totals.add(usage);
                        let prompt = usage.input + usage.cache_read + usage.cache_write;
                        latest_cache_hit_rate = (prompt > 0).then_some(usage.cache_read as f64 / prompt as f64 * 100.0);
                    }
                    EntryData::Message(Message::ToolResult(result)) => {
                        if let Some(usage) = &result.usage {
                            totals.add(usage);
                        }
                    }
                    EntryData::Compaction(compaction) => {
                        if let Some(usage) = &compaction.usage {
                            totals.add(usage);
                        }
                    }
                    EntryData::BranchSummary(summary) => {
                        if let Some(usage) = &summary.usage {
                            totals.add(usage);
                        }
                    }
                    _ => {}
                }
            }
        }
        (totals, latest_cache_hit_rate)
    }

    /// Everything the footer shows, from the cached stats and the session.
    pub(crate) fn snapshot(&mut self) -> FooterSnapshot {
        let auto_compact = self.auto_compact_enabled;
        let (totals, cache_hit_rate, context) = {
            let stats = self.session_stats();
            (stats.totals, stats.latest_cache_hit_rate, stats.context_usage)
        };
        let session = self.session.clone();
        let model = session.model();
        let fast_available = model.as_ref().is_some_and(pi_ai::simple_options::supports_fast);
        let limits = session.limits_model().or_else(|| model.clone());
        let context_window =
            context.as_ref().map(|usage| usage.context_window).or(limits.as_ref().map(|m| m.context_window));
        let auth_provider = limits.as_ref().and_then(|limits| session.request_login(&limits.provider));
        let mut data = self.data.borrow_mut();
        let subscription = model
            .as_ref()
            .is_some_and(|model| model.provider == "kimi-coding" || data.is_using_subscription(&model.provider));
        FooterSnapshot {
            cwd: session.cwd().to_path_buf(),
            home: Some(home_dir()),
            branch: data.git_branch(),
            session_name: session.session_name(),
            totals,
            cache_hit_rate,
            context,
            context_window,
            auto_compact,
            model: model.map(|model| FooterModel {
                provider: model.provider,
                id: model.id,
                reasoning: model.reasoning,
            }),
            thinking: session.thinking_level(),
            fast: session.fast_mode() && fast_available,
            fast_available,
            routed: routed_model(&session),
            auth_provider,
            subscription,
        }
    }

    /// The built-in path and stats lines (upstream `footer.ts`).
    fn default_lines(snapshot: &FooterSnapshot, provider_count: usize, width: usize) -> Vec<String> {
        let theme = theme();
        let totals = snapshot.totals;
        let percent = snapshot.context_percent();
        let percent_value = percent.unwrap_or(0.0);

        let mut pwd = format_cwd_for_footer(&snapshot.cwd, snapshot.home.as_deref());
        if let Some(branch) = &snapshot.branch {
            pwd = format!("{pwd} ({branch})");
        }
        if let Some(name) = &snapshot.session_name {
            pwd = format!("{pwd} • {name}");
        }

        let mut parts = Vec::new();
        if totals.input > 0 {
            parts.push(format!("↑{}", format_tokens(totals.input)));
        }
        if totals.output > 0 {
            parts.push(format!("↓{}", format_tokens(totals.output)));
        }
        if totals.cache_read > 0 {
            parts.push(format!("R{}", format_tokens(totals.cache_read)));
        }
        if totals.cache_write > 0 {
            parts.push(format!("W{}", format_tokens(totals.cache_write)));
        }
        if (totals.cache_read > 0 || totals.cache_write > 0)
            && let Some(rate) = snapshot.cache_hit_rate
        {
            parts.push(format!("CH{rate:.1}%"));
        }
        if totals.cost != 0.0 || snapshot.subscription {
            parts.push(format!("${:.3}{}", totals.cost, if snapshot.subscription { " (sub)" } else { "" }));
        }
        let auto = if snapshot.auto_compact { " (auto)" } else { "" };
        let window = match snapshot.context_window.unwrap_or(0) {
            0 => "?".to_string(),
            window => format_tokens(window),
        };
        let display = match percent {
            Some(percent) => format!("{percent:.1}%/{window}{auto}"),
            None => format!("?/{window}{auto}"),
        };
        parts.push(if percent_value > 90.0 {
            theme.fg(ThemeColor::Error, &display)
        } else if percent_value > 70.0 {
            theme.fg(ThemeColor::Warning, &display)
        } else {
            display
        });
        if crate::config::experimental_features_enabled() {
            parts.push(format!(
                "{} {}",
                theme.fg(ThemeColor::Dim, "•"),
                theme.bold(&theme.fg(ThemeColor::Warning, "xp"))
            ));
        }

        let pwd_line =
            truncate_to_width_with(&theme.fg(ThemeColor::Dim, &pwd), width, &theme.fg(ThemeColor::Dim, "..."), false);
        // Reserve the active speed before truncating usage or the model name.
        let fast = if snapshot.fast {
            let label = if width >= visible_width("⚡ FAST") { "⚡ FAST" } else { "⚡" };
            let label = truncate_to_width_with(label, width, "", false);
            let gap = width.saturating_sub(visible_width(&label)).min(2);
            format!("{}{}", " ".repeat(gap), theme.bold(&theme.fg(ThemeColor::Warning, &label)))
        } else {
            String::new()
        };
        let width = width.saturating_sub(visible_width(&fast));
        let mut stats_left = parts.join(" ");
        let mut stats_left_width = visible_width(&stats_left);
        if stats_left_width > width {
            stats_left = truncate_to_width_with(&stats_left, width, "...", false);
            stats_left_width = visible_width(&stats_left);
        }
        let model = snapshot.model.as_ref();
        let model_name = model.map_or("no-model".to_string(), |model| model.id.clone());
        let mut right = model_name.clone();
        if model.is_some_and(|model| model.reasoning) {
            right = match snapshot.thinking {
                ThinkingLevel::Off => format!("{model_name} • thinking off"),
                level => format!("{model_name} • {}", level.as_str()),
            };
        }
        if let Some((routed, level)) = &snapshot.routed {
            let level = level.map(|level| format!(" • {}", level.as_str())).unwrap_or_default();
            right.push_str(&format!(" → {routed}{level}"));
        }
        let min_padding = 2;
        if provider_count > 1
            && let Some(model) = model
        {
            let with_provider = format!("({}) {right}", model.provider);
            if stats_left_width + min_padding + visible_width(&with_provider) <= width {
                right = with_provider;
            }
        }
        let right_width = visible_width(&right);
        let stats_line = if stats_left_width + min_padding + right_width <= width {
            format!("{stats_left}{}{right}", " ".repeat(width - stats_left_width - right_width))
        } else if width > stats_left_width + min_padding {
            let remaining = width - stats_left_width - min_padding;
            let right = if snapshot.fast && snapshot.routed.is_none() {
                truncate_to_width_with(&model_name, remaining, "…", false)
            } else {
                truncate_to_width_with(&right, remaining, "", false)
            };
            let padding = width.saturating_sub(stats_left_width + visible_width(&right));
            format!("{stats_left}{}{right}", " ".repeat(padding))
        } else {
            stats_left.clone()
        };
        let remainder = &stats_line[stats_left.len()..];
        vec![
            pwd_line,
            format!("{}{}{fast}", theme.fg(ThemeColor::Dim, &stats_left), theme.fg(ThemeColor::Dim, remainder)),
        ]
    }
}

impl Component for FooterComponent {
    fn render(&mut self, width: usize) -> Vec<String> {
        let snapshot = self.snapshot();
        let data = self.data.borrow();
        let mut lines = Self::default_lines(&snapshot, data.available_provider_count(), width);
        if !data.extension_statuses().is_empty() {
            let theme = theme();
            let line =
                data.extension_statuses().values().map(|text| sanitize_status_text(text)).collect::<Vec<_>>().join(" ");
            lines.push(truncate_to_width_with(&line, width, &theme.fg(ThemeColor::Dim, "..."), false));
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_cwd_relative_to_home() {
        let home = Path::new("/home/user");
        assert_eq!(format_cwd_for_footer(Path::new("/home/user"), Some(home)), "~");
        let inside = format_cwd_for_footer(Path::new("/home/user/project"), Some(home));
        assert_eq!(inside, format!("~{}project", std::path::MAIN_SEPARATOR));
        assert_eq!(format_cwd_for_footer(Path::new("/home/username"), Some(home)), "/home/username");
        assert_eq!(format_cwd_for_footer(Path::new("/srv"), None), "/srv");
    }

    #[test]
    fn fast_status_survives_a_crowded_footer() {
        let mut snapshot = FooterSnapshot {
            fast: true,
            model: Some(FooterModel { provider: "openai".into(), id: "gpt-6.3-astra".into(), reasoning: true }),
            thinking: ThinkingLevel::High,
            ..Default::default()
        };
        for width in [1, 7, 24, 40, 80, 120] {
            let lines = FooterComponent::default_lines(&snapshot, 2, width);
            assert!(visible_width(&lines[1]) <= width);
            if width >= visible_width("⚡ FAST") {
                assert!(lines[1].contains("⚡ FAST"), "{lines:?}");
            }
        }
        let narrow = FooterComponent::default_lines(&snapshot, 2, 30);
        assert!(narrow[1].contains("gpt-6.3-astra") && !narrow[1].contains(" • "), "{narrow:?}");
        snapshot.fast = false;
        assert!(!FooterComponent::default_lines(&snapshot, 2, 120)[1].contains("FAST"));
    }

    #[test]
    fn sanitizes_status_text() {
        assert_eq!(sanitize_status_text(" a\n\tb  c\r"), "a b c");
    }

    #[test]
    fn context_use_is_computed_at_most_every_interval_during_a_run_and_at_once_after_it() {
        let key = |entry_count| StatsKey {
            session_id: "s".into(),
            leaf_id: Some(format!("e{entry_count}")),
            entry_count,
            limits_model: None,
        };
        let start = Instant::now();
        assert!(context_usage_due(None, &key(1), true, start), "the first render computes it");
        let computed = (key(1), start);
        assert!(!context_usage_due(Some(&computed), &key(1), false, start + CONTEXT_USAGE_INTERVAL));
        let soon = start + CONTEXT_USAGE_INTERVAL / 2;
        assert!(!context_usage_due(Some(&computed), &key(2), true, soon), "a new entry during a run waits");
        assert!(context_usage_due(Some(&computed), &key(2), true, start + CONTEXT_USAGE_INTERVAL));
        assert!(context_usage_due(Some(&computed), &key(2), false, soon), "the render after the run is current");
    }
}
