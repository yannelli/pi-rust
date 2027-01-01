//! `settings.schema.json` against the Rust settings types. The struct literals list every field
//! without `..Default::default()`, so a new settings field does not compile until it is added here,
//! and then fails until the schema names it.

use std::collections::BTreeMap;

use pi_agent::QueueMode;
use pi_ai::{ThinkingLevel, Transport};
use pi_coding_agent::acp_client::AcpAgentEntry;
use pi_coding_agent::resources::ContextExposure;
use pi_coding_agent::settings::Settings;
use pi_coding_agent::settings::schema::*;
use serde_json::{Map, Value, json};

use super::coverage::unnamed_keys;
use super::read_schema;

fn terminal() -> TerminalSettings {
    TerminalSettings {
        show_images: Some(true),
        image_width_cells: Some(60.0),
        clear_on_shrink: Some(false),
        show_terminal_progress: Some(true),
        hyperlinks: Some(json!("auto")),
        images: Some(json!("kitty")),
        true_color: Some(json!(true)),
        notify_on_finish: Some(NotifyOnFinish::Osc),
        notify_min_seconds: Some(10.0),
        iterm2: Some(json!({ "tabColor": true, "badge": false, "userVars": true, "attention": true, "cwd": true })),
    }
}

fn status_line() -> StatusLineSettings {
    StatusLineSettings {
        kind: Some("builtin".into()),
        command: Some("status".into()),
        padding: Some(1.0),
        refresh_interval: Some(1000.0),
        preset: Some("default".into()),
        chip: Some("round".into()),
        style: Some("round".into()),
        theme: Some("dark".into()),
        icons: Some("nerd".into()),
        layout: Some("left".into()),
        segments: Some(json!([["model", "cwd"], ["git"]])),
        separator: Some(" ".into()),
        colors: Some(BTreeMap::from([("model".into(), "accent".into())])),
    }
}

fn acp_agent() -> AcpAgentEntry {
    AcpAgentEntry {
        id: "kiro".into(),
        name: "Kiro CLI".into(),
        version: Some("1.0.0".into()),
        description: Some("Kiro".into()),
        command: "kiro-cli".into(),
        args: vec!["acp".into()],
        env: BTreeMap::from([("KIRO".into(), "1".into())]),
        enabled: true,
        source: "builtin".into(),
        install_dir: Some("/tmp/kiro".into()),
        login_command: Some(vec!["kiro-cli".into(), "login".into()]),
    }
}

fn every_setting() -> Settings {
    let mut extra = Map::new();
    let mut agent = serde_json::to_value(acp_agent()).expect("entry");
    agent["systemPrompt"] = json!("append");
    agent["piTools"] = json!(["read"]);
    agent["_meta"] = json!({ "kiro": { "modeId": "spec" } });
    agent["configOptions"] = json!([{ "configId": "verbose", "type": "boolean", "value": true }]);
    agent["additionalDirectories"] = json!(["/tmp"]);
    extra.insert("acpAgents".into(), json!([agent]));
    extra.insert("acpRegistryUrl".into(), json!("https://registry.example/agents.json"));
    extra.insert("warnings".into(), json!({ "anthropicExtraUsage": false }));
    Settings {
        schema: Some("https://pi-rust.com/schemas/settings.schema.json".into()),
        last_changelog_version: Some("1.4.0".into()),
        extension_changelog_versions: Some(BTreeMap::from([("npm:pi-ext".into(), "1.0.0".into())])),
        default_provider: Some("anthropic".into()),
        default_model: Some("claude".into()),
        default_thinking_level: Some(ThinkingLevel::Ultracode),
        fast_mode: Some(true),
        remember_last_model: Some(false),
        model_thinking_levels: Some(BTreeMap::from([("openai/gpt".into(), ThinkingLevel::Persistent)])),
        transport: Some(Transport::WebsocketCached),
        session_share_destination: Some(SessionShareDestination::PiRust),
        session_share_viewer: Some(SessionShareViewer::PiRust),
        session_share_expiry: Some(SessionShareExpiry::Week),
        session_share_visibility: Some(SessionShareVisibility::Private),
        steering_mode: Some(QueueMode::All),
        follow_up_mode: Some(QueueMode::OneAtATime),
        theme: Some("dark".into()),
        compaction: Some(CompactionSettings {
            enabled: Some(true),
            reserve_tokens: Some(16_384),
            keep_recent_tokens: Some(20_000),
            model_overrides: Some(BTreeMap::from([(
                "anthropic/claude".into(),
                CompactionModelOverride { reserve_tokens: Some(1), keep_recent_tokens: Some(2) },
            )])),
        }),
        branch_summary: Some(BranchSummarySettings { reserve_tokens: Some(16_384.0), skip_prompt: Some(true) }),
        retry: Some(RetrySettings {
            enabled: Some(true),
            max_retries: Some(3.0),
            base_delay_ms: Some(2000.0),
            max_agent_delay_ms: Some(60_000.0),
            provider: Some(ProviderRetrySettings {
                timeout_ms: Some(1000.0),
                max_retries: Some(2.0),
                max_retry_delay_ms: Some(60_000.0),
            }),
        }),
        hide_thinking_block: Some(true),
        external_editor: Some("vim".into()),
        shell_path: Some("/bin/bash".into()),
        quiet_startup: Some(json!("header")),
        default_project_trust: Some("ask".into()),
        shell_command_prefix: Some("set -e".into()),
        npm_command: Some(vec!["pnpm".into()]),
        self_update_command: Some(vec!["cargo".into(), "install".into()]),
        release_channel: Some(ReleaseChannel::Nightly),
        collapse_changelog: Some(true),
        enable_install_telemetry: Some(false),
        provider_identity: Some(ProviderIdentity::PiRust),
        enable_analytics: Some(false),
        tracking_id: Some("id".into()),
        packages: Some(vec![
            PackageSource::Source("npm:pi-ext".into()),
            PackageSource::Filtered(PackageFilter {
                source: "npm:pi-pack".into(),
                autoload: Some(false),
                extensions: Some(vec!["a".into()]),
                skills: Some(vec!["b".into()]),
                prompts: Some(vec!["c".into()]),
                themes: Some(vec!["d".into()]),
            }),
        ]),
        extensions: Some(vec!["./ext.ts".into()]),
        device_id: Some("device".into()),
        skills: Some(vec!["./skills".into()]),
        prompts: Some(vec!["./prompts".into()]),
        themes: Some(vec!["./themes".into()]),
        enable_skill_commands: Some(true),
        terminal: Some(terminal()),
        images: Some(ImageSettings { auto_resize: Some(true), block_images: Some(false) }),
        enabled_models: Some(vec!["anthropic/*".into()]),
        disabled_providers: Some(vec!["openrouter".into()]),
        default_tools: Some(vec!["read".into()]),
        double_escape_action: Some(DoubleEscapeAction::Fork),
        tree_filter_mode: Some(TreeFilterMode::LabeledOnly),
        thinking_budgets: Some(ThinkingBudgetsSettings {
            minimal: Some(1),
            low: Some(2),
            medium: Some(3),
            high: Some(4),
        }),
        editor_padding_x: Some(1.0),
        output_pad: Some(json!(0)),
        autocomplete_max_visible: Some(5.0),
        list_overflow: Some(ListOverflow::Wrap),
        prompt_history: Some(PromptHistorySettings { enabled: Some(true), max_entries: Some(1000.0) }),
        status_line: Some(status_line()),
        show_hardware_cursor: Some(false),
        markdown: Some(MarkdownSettings {
            code_block_indent: Some("  ".into()),
            mermaid: Some(MermaidRenderingMode::Final),
            show_link_urls: Some(true),
        }),
        notices: Some(NoticeSettings::DEFAULTS),
        codemode: Some(CodemodeSettings { mode: Some(CodemodeMode::Only), inline_budget: Some(4000.0) }),
        context_exposure: Some(BTreeMap::from([("skill".into(), ContextExposure::Deferred)])),
        session_dir: Some("./sessions".into()),
        http_proxy: Some("http://proxy".into()),
        http_idle_timeout_ms: Some(json!("disabled")),
        cache_warming: Some(CacheWarmingMode::Streaming),
        websocket_connect_timeout_ms: Some(json!(5000)),
        tui_mode: Some(TuiMode::Regular),
        fullscreen_exit_output: Some(FullscreenExitOutput::ResumeHint),
        fullscreen_scrollbar: Some(FullscreenScrollbar::Hidden),
        fullscreen_copy_on_select: Some(false),
        fullscreen_wheel_scroll_lines: Some(json!("auto")),
        extension_runtime: Some(ExtensionRuntime::Auto),
        extra,
    }
}

#[test]
fn settings_schema_names_every_settings_key() {
    let schema = read_schema("settings.schema.json");
    let properties = schema["properties"].as_object().expect("properties");
    let unnamed: Vec<&str> = PI_SETTINGS_KEYS.iter().copied().filter(|key| !properties.contains_key(*key)).collect();
    assert!(unnamed.is_empty(), "PI_SETTINGS_KEYS not in settings.schema.json: {unnamed:?}");

    let value = serde_json::to_value(every_setting()).expect("settings serialize");
    assert!(value["terminal"]["notifyOnFinish"].is_string(), "the instance sets nested fields");
    let missing = unnamed_keys(&schema, &value);
    assert!(missing.is_empty(), "settings.schema.json does not name {missing:?}");
    let errors = pi_schema::schema_errors(&schema, &value);
    assert!(errors.is_empty(), "valid settings fail settings.schema.json: {errors:?}");
}

#[test]
fn settings_schema_rejects_values_pi_rejects() {
    let schema = read_schema("settings.schema.json");
    for invalid in [
        json!({ "defaultThinkingLevel": "extreme" }),
        json!({ "sessionShareDestination": "dropbox" }),
        json!({ "terminal": { "notifyOnFinish": "loud" } }),
        json!({ "listOverflow": 3 }),
    ] {
        assert!(!pi_schema::check(&schema, &invalid), "settings.schema.json accepts {invalid}");
        let map = invalid.as_object().expect("object");
        let (_, problems) = parse_settings(map);
        assert!(!problems.is_empty(), "pi accepts {invalid}");
    }
}

#[test]
fn settings_schema_lists_every_thinking_level() {
    let schema = read_schema("settings.schema.json");
    let levels: Vec<Value> =
        ThinkingLevel::ALL.iter().map(|level| serde_json::to_value(level).expect("level")).collect();
    assert_eq!(schema["$defs"]["ModelThinkingLevel"]["enum"], Value::Array(levels));
}
