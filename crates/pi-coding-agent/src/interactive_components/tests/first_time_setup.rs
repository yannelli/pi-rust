//! First-time setup dialog; ports `first-time-setup.test.ts` and `first-time-setup-fork.test.ts`.

use std::collections::HashMap;
use std::path::Path;

use pi_tui::Component;
use serde_json::json;

use crate::interactive::components::pi_logo::{pi_logo_lines, pi_wordmark, supports_pi_logo};
use crate::interactive_components::first_time_setup::{
    DISTRIBUTION, DistributionMetadata, FirstTimeSetupComponent, FirstTimeSetupResult, apply_first_time_setup_result,
    should_run_first_time_setup_with,
};
use crate::interactive_components::test_support::{Calls, Harness, keys};
use crate::settings::SettingsManager;
use crate::theme::tests::global_state;

const OFFICIAL: DistributionMetadata<'static> =
    DistributionMetadata { package_name: "@earendil-works/pi-coding-agent", app_name: "pi", config_dir_name: ".pi" };

fn env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    move |name| map.get(name).cloned()
}

fn should_run(distribution: &DistributionMetadata<'_>, vars: &[(&str, &str)], path: &Path) -> bool {
    should_run_first_time_setup_with(distribution, env(vars), path)
}

#[test]
fn runs_when_experimental_default_agent_dir_and_no_settings() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    assert!(should_run(&OFFICIAL, &[("PI_EXPERIMENTAL", "1")], &settings_path));
}

#[test]
fn skipped_when_experimental_features_are_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    assert!(!should_run(&OFFICIAL, &[], &settings_path));
    assert!(!should_run(&OFFICIAL, &[("PI_EXPERIMENTAL", "true")], &settings_path));
}

#[test]
fn skipped_when_a_custom_agent_dir_is_set() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let agent_dir = dir.path().to_string_lossy().to_string();
    let vars = [("PI_EXPERIMENTAL", "1"), ("PI_CODING_AGENT_DIR", agent_dir.as_str())];
    assert!(!should_run(&OFFICIAL, &vars, &settings_path));
}

#[test]
fn skipped_when_settings_json_already_exists() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    std::fs::write(&settings_path, "{}").unwrap();
    assert!(!should_run(&OFFICIAL, &[("PI_EXPERIMENTAL", "1")], &settings_path));
}

#[test]
fn skipped_for_a_forked_package() {
    let dir = tempfile::tempdir().unwrap();
    let settings_path = dir.path().join("settings.json");
    let fork = DistributionMetadata { package_name: "@example/pi-coding-agent", ..OFFICIAL };
    assert!(!should_run(&fork, &[("PI_EXPERIMENTAL", "1")], &settings_path));
    let rebrand = DistributionMetadata { app_name: "acme", ..OFFICIAL };
    assert!(!should_run(&rebrand, &[("PI_EXPERIMENTAL", "1")], &settings_path));
    let config_dir = DistributionMetadata { config_dir_name: ".acme", ..OFFICIAL };
    assert!(!should_run(&config_dir, &[("PI_EXPERIMENTAL", "1")], &settings_path));
}

#[test]
fn default_build_is_the_official_distribution() {
    if option_env!("PI_PACKAGE_NAME").is_none()
        && option_env!("PI_CONFIG_NAME").is_none()
        && option_env!("PI_CONFIG_DIR").is_none()
    {
        assert_eq!(DISTRIBUTION, OFFICIAL);
    }
}

#[test]
fn analytics_default_to_disabled_without_tracking_id() {
    let manager = SettingsManager::in_memory(json!({}));
    assert!(!manager.enable_analytics());
    assert_eq!(manager.tracking_id(), None);
}

#[test]
fn opting_in_generates_a_tracking_id() {
    let manager = SettingsManager::in_memory(json!({}));
    manager.set_enable_analytics(true);
    assert!(manager.enable_analytics());
    let id = manager.tracking_id().expect("tracking id");
    assert_eq!(id.len(), 36);
    assert!(id.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase() || c == '-'), "{id}");
}

#[test]
fn opting_out_does_not_generate_a_tracking_id() {
    let manager = SettingsManager::in_memory(json!({}));
    manager.set_enable_analytics(false);
    assert!(!manager.enable_analytics());
    assert_eq!(manager.tracking_id(), None);
}

#[test]
fn toggling_analytics_keeps_the_tracking_id() {
    let manager = SettingsManager::in_memory(json!({}));
    manager.set_enable_analytics(true);
    let tracking_id = manager.tracking_id();
    manager.set_enable_analytics(false);
    manager.set_enable_analytics(true);
    assert_eq!(manager.tracking_id(), tracking_id);
}

#[test]
fn saves_the_analytics_choice_without_setting_a_theme() {
    let manager = SettingsManager::in_memory(json!({}));
    apply_first_time_setup_result(&manager, &FirstTimeSetupResult { share_analytics: true });
    assert_eq!(manager.theme_setting(), None);
    assert!(manager.enable_analytics());
    assert!(manager.tracking_id().is_some());
}

fn mount() -> (Harness<FirstTimeSetupComponent>, Calls<FirstTimeSetupResult>, Calls<()>) {
    let (submits, cancels) = (Calls::new(), Calls::new());
    let (submit, cancel) = (submits.recorder(), cancels.counter());
    let harness = Harness::new(90, 30, move |_| FirstTimeSetupComponent::new(submit, cancel));
    (harness, submits, cancels)
}

#[test]
fn shows_the_logo_and_analytics_options() {
    let _theme = global_state();
    let (harness, _, _) = mount();
    let logo = if supports_pi_logo() { pi_logo_lines().to_vec() } else { vec![pi_wordmark()] };
    for width in [40, 90] {
        let lines = harness.component.borrow_mut().render(width);
        for logo_line in &logo {
            assert!(lines.iter().any(|line| line.contains(logo_line.as_str())), "{lines:?}");
        }
    }
    let lines: Vec<String> = harness.render(90).into_iter().map(|line| line.trim_end().to_string()).collect();
    for expected in [
        " Welcome to pi, the minimal coding agent.",
        " Opt-in to anonymous usage data sharing?",
        " → Share anonymous usage data",
        "   Don't share",
        " ↑↓ navigate  enter finish  escape/ctrl+c skip setup",
    ] {
        assert!(lines.iter().any(|line| line == expected), "missing {expected:?}: {lines:?}");
    }
    assert!(!lines.iter().any(|line| line.contains("Pick a theme.")), "{lines:?}");
}

#[test]
fn shows_the_configured_logo() {
    let _theme = global_state();
    let appearance =
        crate::appearance::parse_appearance(r##"{"logo":{"pixels":["a."],"colors":{"a":"#ff0000"}}}"##).unwrap();
    crate::appearance::set_current(appearance);
    let (harness, _, _) = mount();
    let logo = if supports_pi_logo() { pi_logo_lines().to_vec() } else { vec![pi_wordmark()] };
    assert_eq!(logo[0].contains("▀"), supports_pi_logo());
    let lines = harness.component.borrow_mut().render(90);
    for logo_line in &logo {
        assert!(lines.iter().any(|line| line.contains(logo_line.as_str())), "{lines:?}");
    }
}

#[test]
fn enter_submits_and_escape_cancels() {
    let _theme = global_state();
    for (keys, share_analytics) in [(&["\r"][..], true), (&["j", "\r"][..], false), (&["j", "k", "\n"][..], true)] {
        let (harness, submits, _) = mount();
        harness.send_all(keys);
        assert_eq!(submits.get(), [FirstTimeSetupResult { share_analytics }]);
    }
    let (harness, submits, cancels) = mount();
    harness.send(keys::ESCAPE);
    assert_eq!((submits.len(), cancels.len()), (0, 1));
}
