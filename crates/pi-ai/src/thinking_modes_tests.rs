use std::collections::BTreeMap;

use crate::models::builtin_models;
use crate::simple_options::{
    clamp_thinking_level, effort_thinking_level, request_thinking_level, supported_thinking_levels,
};
use crate::types::{Model, ThinkingLevel};

use ThinkingLevel::{High, Low, Max, Medium, Minimal, Persistent, Ultra, Ultracode, Xhigh};

fn catalog(provider: &str, id: &str) -> Model {
    builtin_models().iter().find(|model| model.provider == provider && model.id == id).cloned().unwrap()
}

fn modes(model: &Model) -> Vec<ThinkingLevel> {
    supported_thinking_levels(model).into_iter().filter(|level| level.is_mode()).collect()
}

#[test]
fn levels_parse_and_print_by_name() {
    for level in ThinkingLevel::ALL {
        assert_eq!(level.as_str().parse::<ThinkingLevel>(), Ok(level));
        assert_eq!(serde_json::to_value(level).unwrap(), level.as_str());
    }
    assert_eq!(ThinkingLevel::ALL.iter().filter(|level| level.is_mode()).count(), 3);
    assert!(ThinkingLevel::EFFORTS.iter().all(|level| !level.is_mode()));
}

#[test]
fn catalog_models_offer_the_modes_their_harness_offers() {
    let levels = supported_thinking_levels(&catalog("openai", "gpt-6.3-astra"));
    assert_eq!(levels, [Low, Medium, High, Xhigh, Max, Ultra, Persistent]);
    let codex = supported_thinking_levels(&catalog("openai-codex", "gpt-6.3-astra"));
    assert_eq!(codex, [Minimal, Low, Medium, High, Xhigh, Max, Ultra, Persistent]);
    assert_eq!(modes(&catalog("azure", "gpt-6.3-astra")), [Ultra, Persistent]);
    assert_eq!(modes(&catalog("openai-codex", "gpt-6.2-sol")), [Ultra]);
    assert_eq!(modes(&catalog("openai", "gpt-5.6-terra")), [Ultra]);
    assert_eq!(modes(&catalog("openai", "gpt-5.5")), []);
    // Other hosts reason at the same effort, but only the Responses APIs carry persistent reasoning.
    assert_eq!(modes(&catalog("openrouter", "openai/gpt-6.3-astra")), [Ultra]);
    assert_eq!(modes(&catalog("amazon-bedrock", "us.openai.gpt-6.3-astra")), [Ultra]);
    assert_eq!(modes(&catalog("anthropic", "claude-opus-5-5")), [Ultracode]);
    assert_eq!(modes(&catalog("amazon-bedrock", "anthropic.claude-opus-5-5")), [Ultracode]);
    assert_eq!(modes(&catalog("github-copilot", "claude-opus-5.5")), [Ultracode]);
    // Persistent needs OpenAI's own APIs: the hosted clock and background mode.
    for host in ["github-copilot", "opencode", "cloudflare-ai-gateway"] {
        assert_eq!(modes(&catalog(host, "gpt-6.3-astra")), [Ultra], "{host}");
    }
    let mut cursor = catalog("anthropic", "claude-opus-5-5");
    cursor.api = "cursor-agent".into();
    assert_eq!(modes(&cursor), [], "agent services offer their own levels");
}

#[test]
fn map_entries_turn_modes_on_and_off() {
    let mut model = catalog("openai", "gpt-6.3-astra");
    let map = model.thinking_level_map.get_or_insert_with(BTreeMap::new);
    map.insert("persistent".into(), None);
    map.insert("ultra".into(), Some("max".into()));
    assert_eq!(modes(&model), [Ultra]);
    assert_eq!(request_thinking_level(&model, Ultra), Max);

    let mut custom = Model { id: "my-proxy".into(), reasoning: true, ..Model::default() };
    custom.thinking_level_map = Some(BTreeMap::from([("ultracode".into(), Some("high".into()))]));
    assert_eq!(modes(&custom), [Ultracode]);
    assert_eq!(request_thinking_level(&custom, Ultracode), High);
    let map = custom.thinking_level_map.as_mut().unwrap();
    map.insert("persistent".into(), Some("persistent".into()));
    assert_eq!(modes(&custom), [Ultracode], "persistent needs a Responses API");
    custom.api = "openai-responses".into();
    assert_eq!(modes(&custom), [Ultracode, Persistent]);
}

#[test]
fn clamping_keeps_efforts_and_modes_apart() {
    let astra = catalog("openai", "gpt-6.3-astra");
    let sol = catalog("openai", "gpt-6.2-sol");
    let opus = catalog("anthropic", "claude-opus-5-5");
    assert_eq!(clamp_thinking_level(&opus, Ultra), Ultracode);
    assert_eq!(clamp_thinking_level(&astra, Ultracode), Ultra);
    assert_eq!(clamp_thinking_level(&sol, Persistent), Max);
    assert_eq!(clamp_thinking_level(&opus, Persistent), Max);
    let gpt55 = catalog("openai", "gpt-5.5");
    assert_eq!(clamp_thinking_level(&gpt55, Ultra), Xhigh, "max is missing, so the effort clamps down");
    // An effort the model lacks never lands on a mode above it.
    let mut no_max = astra.clone();
    no_max.thinking_level_map.as_mut().unwrap().insert("max".into(), None);
    assert_eq!(clamp_thinking_level(&no_max, Max), Xhigh);
    let plain = Model { reasoning: false, ..astra };
    assert_eq!(clamp_thinking_level(&plain, Persistent), ThinkingLevel::Off);
}

#[test]
fn providers_receive_the_effort_of_ultra_and_ultracode() {
    assert_eq!(request_thinking_level(&catalog("openai-codex", "gpt-6.3-astra"), Ultra), Xhigh);
    assert_eq!(request_thinking_level(&catalog("openai", "gpt-5.6-terra"), Ultra), Max);
    assert_eq!(request_thinking_level(&catalog("anthropic", "claude-opus-5-5"), Ultracode), Xhigh);
    assert_eq!(request_thinking_level(&catalog("openai", "gpt-6.3-astra"), Persistent), Persistent);
    assert_eq!(request_thinking_level(&catalog("openai", "gpt-6.2-sol"), Persistent), Max);
    assert_eq!(request_thinking_level(&catalog("openai", "gpt-6.2-sol"), High), High);
}

#[test]
fn native_mode_values_reach_the_provider() {
    let map = ThinkingLevel::ALL
        .into_iter()
        .map(|level| (level.as_str().to_string(), matches!(level, High | Ultra).then(|| level.as_str().to_string())))
        .collect();
    let agent = Model { id: "agent".into(), reasoning: true, thinking_level_map: Some(map), ..Model::default() };
    assert_eq!(supported_thinking_levels(&agent), [High, Ultra]);
    assert_eq!(request_thinking_level(&agent, Ultra), Ultra);
}

#[test]
fn one_shot_requests_reason_at_the_effort_of_a_mode() {
    assert_eq!(effort_thinking_level(&catalog("openai", "gpt-6.3-astra"), Persistent), Max);
    assert_eq!(effort_thinking_level(&catalog("openai-codex", "gpt-6.3-astra"), Ultra), Xhigh);
    assert_eq!(effort_thinking_level(&catalog("anthropic", "claude-opus-5-5"), Ultracode), Xhigh);
    assert_eq!(effort_thinking_level(&catalog("anthropic", "claude-opus-5-5"), Medium), Medium);
}
