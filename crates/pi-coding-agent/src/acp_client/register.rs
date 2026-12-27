//! The enabled `acpAgents` entries as providers with the API `acp`: one `default` model plus the
//! models each agent advertised, and the launch commands that pi-ai starts.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use pi_ai::providers::acp::{self, AgentLaunch, Choice, DEFAULT_MODEL};
use pi_ai::types::ThinkingLevel;
use serde_json::{Value, json};

use super::host::{self, HostState};
use super::{AcpAgentEntry, provider_id, store};
use crate::agent_session::ModelRuntime;
use crate::settings::SettingsManager;

static REGISTERED: LazyLock<Mutex<BTreeSet<String>>> = LazyLock::new(Mutex::default);

pub fn launch(entry: &AcpAgentEntry) -> AgentLaunch {
    AgentLaunch {
        provider: provider_id(&entry.id),
        name: entry.name.clone(),
        command: entry.command.clone(),
        args: entry.args.clone(),
        env: entry.env.clone(),
    }
}

/// Apply trust at launch, not install time: a global agent runs in different projects.
pub(crate) fn launch_in(entry: &AcpAgentEntry, settings: &SettingsManager) -> AgentLaunch {
    let mut agent = launch(entry);
    let trusted = settings.is_project_trusted();
    let binary = Path::new(&agent.command).file_stem().and_then(|s| s.to_str());
    // The registry ships bare "acp". Only Kiro 3.9+ accepts workspace trust.
    if binary == Some("kiro-cli")
        && entry.source == "registry"
        && agent.args == ["acp"]
        && entry
            .version
            .as_deref()
            .and_then(|v| semver::Version::parse(v).ok())
            .is_some_and(|v| v >= semver::Version::new(3, 9, 0))
    {
        agent.args.push("--agent-engine=v3".into());
    }
    let v3 = agent.args.iter().any(|arg| arg == "--agent-engine=v3")
        || agent.args.windows(2).any(|args| args == ["--agent-engine", "v3"]);
    if binary == Some("kiro-cli") && v3 && agent.args.iter().any(|arg| arg == "acp") {
        let mut args = agent.args.into_iter();
        let mut filtered = Vec::new();
        while let Some(arg) = args.next() {
            if arg == "--workspace-trust" {
                args.next();
            } else if !arg.starts_with("--workspace-trust=") {
                filtered.push(arg);
            }
        }
        let trust = if trusted { "trusted" } else { "untrusted" };
        filtered.push(format!("--workspace-trust={trust}"));
        agent.args = filtered;
    } else if binary == Some("cursor-agent") && agent.args.iter().any(|arg| arg == "acp") {
        agent.args.retain(|arg| arg != "--trust");
        if trusted {
            agent.args.push("--trust".into());
        }
    }
    agent
}

/// Each pi thinking level to the agent value whose ID or name is that level, ignoring case, and
/// `None` for the levels the agent does not offer; `None` when it offers none of them.
pub(crate) fn thinking_level_map(choices: &[Choice]) -> Option<BTreeMap<String, Option<String>>> {
    let value = |level: ThinkingLevel| {
        let named = |text: &str| {
            text.eq_ignore_ascii_case(level.as_str())
                || match level {
                    ThinkingLevel::Off => text.eq_ignore_ascii_case("none"),
                    ThinkingLevel::Xhigh => {
                        ["extra_high", "extra-high", "extra"].iter().any(|alias| text.eq_ignore_ascii_case(alias))
                    }
                    _ => false,
                }
        };
        choices.iter().find(|choice| named(&choice.id) || named(&choice.name)).map(|choice| choice.id.clone())
    };
    let map: BTreeMap<String, Option<String>> =
        ThinkingLevel::ALL.into_iter().map(|level| (level.as_str().to_string(), value(level))).collect();
    map.values().any(Option::is_some).then_some(map)
}

/// A model of an agent. The window is the `size` of the agent's last `usage_update` for it, or 0
/// (unknown) before one; ACP has no output limit, so `maxTokens` is 0 too.
fn model(id: &str, name: &str, state: &HostState, provider: &str) -> Value {
    let choices = if id == DEFAULT_MODEL {
        state.thought_levels.get(provider)
    } else {
        state.model_thought_levels.get(provider).and_then(|levels| levels.get(id))
    };
    let levels = choices.and_then(|choices| thinking_level_map(choices));
    let reasoning =
        levels.is_some() || (id == DEFAULT_MODEL && choices.is_none() && state.thinking.get(provider) == Some(&true));
    let window = state.context.get(provider).and_then(|windows| windows.get(id)).copied().unwrap_or(0);
    let input = match state.images.get(provider) {
        Some(false) => json!(["text"]),
        _ => json!(["text", "image"]),
    };
    let mut model = json!({"id": id, "name": name, "reasoning": reasoning, "input": input,
        "contextWindow": window, "maxTokens": 0});
    if let Some(levels) = levels {
        model["thinkingLevelMap"] = json!(levels);
    }
    model
}

fn config(name: &str, id: &str, state: &HostState, provider: &str) -> Value {
    let mut models = vec![model(DEFAULT_MODEL, &format!("{name} (agent default)"), state, provider)];
    let advertised = state.models.get(provider).into_iter().flatten();
    let others = advertised.filter(|choice| choice.id != DEFAULT_MODEL);
    models.extend(others.map(|choice| model(&choice.id, &choice.name, state, provider)));
    json!({"name": name, "api": acp::API, "baseUrl": format!("acp://{id}"), "apiKey": "acp", "models": models})
}

/// Registers the enabled agents of `settings` and removes the providers of the others.
pub fn sync(runtime: &Arc<ModelRuntime>, settings: &SettingsManager, agent_dir: &Path) {
    host::install(agent_dir, runtime);
    let state = host::read_state(agent_dir);
    let entries: Vec<AcpAgentEntry> =
        store::list(settings).into_iter().map(|(entry, _)| entry).filter(|entry| entry.enabled).collect();
    acp::set_agents(entries.iter().map(|entry| launch_in(entry, settings)).collect());
    let mut registered = REGISTERED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let current: BTreeSet<String> = entries.iter().map(|entry| provider_id(&entry.id)).collect();
    for stale in registered.difference(&current) {
        runtime.unregister_extension_provider(stale);
    }
    for entry in &entries {
        let provider = provider_id(&entry.id);
        let _ = runtime.register_extension_provider(&provider, config(&entry.name, &entry.id, &state, &provider));
    }
    *registered = current;
}

/// Re-registers `provider` with the models in the host state, after its agent advertised new ones.
pub(super) fn refresh_models(runtime: &Arc<ModelRuntime>, state: &HostState, provider: &str) {
    let Some(agent) = acp::agent(provider) else { return };
    let _ = runtime.register_extension_provider(provider, config(&agent.name, provider, state, provider));
}
