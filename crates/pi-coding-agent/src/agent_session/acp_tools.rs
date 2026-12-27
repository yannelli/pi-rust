//! Only named, active pi tools cross the delegation boundary. Check again on every call.
use super::{AgentSession, hooks};
use pi_agent::{AgentContext, RunToolCallOptions, SharedTool, ToolExposure, ToolRegistry, run_tool_call};
use pi_ai::providers::acp::{ProxyTool, SessionOptions};
use pi_ai::{AssistantMessage, ToolCall};
use serde_json::{Value, json};

fn instructions(options: &crate::system_prompt::BuildSystemPromptOptions) -> String {
    let mut parts: Vec<&str> = Vec::new();
    parts.extend(options.custom_prompt.as_deref());
    parts.push(&options.append_system_prompt);
    parts.extend(options.prompt_guidelines.iter().map(String::as_str));
    for (key, value) in &options.sections {
        if !matches!(key.as_str(), "codemode" | "mcp_servers" | "thinking_mode" | "tools") {
            parts.push(value);
        }
    }
    parts.retain(|part| !part.trim().is_empty());
    let curated = parts.join("\n\n");
    let Some(forced) = &options.force_system_prompt else { return curated };
    // The JS prompt.build bridge renders the extension options without host-only context.
    let mut original = options.clone();
    original.force_system_prompt = None;
    original.context_entries.clear();
    original.context_exposure.clear();
    if let Ok(rendered) = crate::system_prompt::render_system_prompt(&original)
        && forced.contains(&rendered)
    {
        return forced.replace(&rendered, &curated);
    }
    // Another handler may have changed the options after the first one copied pi's prompt.
    if forced.contains("<tools>") || forced.contains("<cwd>") {
        return curated;
    }
    forced.clone()
}

fn allowed_tools(registry: &ToolRegistry, names: &[Value]) -> Vec<SharedTool> {
    registry
        .active_tools()
        .iter()
        .filter(|tool| {
            tool.exposure() == ToolExposure::Direct
                && !tool.declares_reaches_tools()
                && !tool.name().starts_with("mcp__")
                && names.iter().any(|n| n == tool.name())
                && !registry.hidden_declarations().iter().any(|name| name == tool.name())
        })
        .cloned()
        .collect()
}

impl AgentSession {
    pub(crate) fn acp_options(&self, provider: &str, initial: bool) -> SessionOptions {
        let config = crate::acp_client::store::session_config(self.settings(), provider).unwrap_or_default();
        let base = || instructions(&super::lock(&self.tools).base_prompt);
        let instructions = if initial {
            let stable = base();
            if stable.trim().is_empty() && config["systemPrompt"] == "override" {
                super::lock(&self.state).run_prompt.as_ref().map(instructions).unwrap_or(stable)
            } else {
                stable
            }
        } else {
            let current = super::lock(&self.state).run_prompt.as_ref().map(instructions);
            current.unwrap_or_else(base)
        };
        SessionOptions { instructions, config }
    }

    fn acp_allowed(&self, provider: &str) -> Vec<SharedTool> {
        let Some(config) = crate::acp_client::store::session_config(self.settings(), provider) else {
            return Vec::new();
        };
        let Some(names) = config["piTools"].as_array() else { return Vec::new() };
        self.with_tool_registry(|registry| allowed_tools(registry, names))
    }

    /// Returns `None` for non-ACP models and an empty list for ACP agents with no pi tools.
    pub(crate) fn acp_exposed_tools(&self) -> Option<Vec<String>> {
        let provider =
            self.with_state(|s| (s.model.api == pi_ai::providers::acp::API).then(|| s.model.provider.clone()))?;
        Some(self.acp_allowed(&provider).iter().map(|tool| tool.name().to_string()).collect())
    }

    pub(crate) fn acp_tools(&self, provider: &str) -> Vec<ProxyTool> {
        self.acp_allowed(provider)
            .iter()
            .map(|tool| ProxyTool {
                name: tool.name().into(),
                description: tool.description().into(),
                schema: tool.parameters(),
            })
            .collect()
    }

    pub(crate) async fn acp_call(&self, provider: &str, name: &str, arguments: Value) -> Value {
        let denied = || json!({"isError":true,"content":[{"type":"text","text":"This pi tool is not available"}]});
        let Some(signal) = self.agent.signal() else { return denied() };
        if signal.is_cancelled()
            || !self.with_state(|s| s.model.api == pi_ai::providers::acp::API && s.model.provider == provider)
        {
            return denied();
        }
        let tools = self.acp_allowed(provider);
        let Some(tool) = tools.iter().find(|t| t.name() == name) else { return denied() };
        let Value::Object(arguments) = arguments else { return denied() };
        let call =
            ToolCall { id: pi_ai::auth::oauth::random_uuid(), name: name.into(), arguments, ..Default::default() };
        let assistant = AssistantMessage { api: "acp".into(), provider: provider.into(), ..Default::default() };
        let before = hooks::before_tool_call_hook(self.weak.clone());
        let after = hooks::after_tool_call_hook(self.weak.clone());
        let context = AgentContext { tools: vec![tool.clone()], ..Default::default() };
        let cancel = signal.child_token();
        let _guard = cancel.clone().drop_guard();
        let outcome = run_tool_call(
            call,
            RunToolCallOptions {
                tools: &tools,
                context: &context,
                assistant_message: &assistant,
                before_tool_call: Some(&before),
                after_tool_call: Some(&after),
                missing_tool_error: None,
                parent_tool_call_id: None,
                tool_context: None,
                cancel,
                on_update: None,
            },
        )
        .await;
        let mut result = json!({"content":outcome.result.content,"isError":outcome.is_error});
        if let Some(value) = outcome.result.structured_content.filter(Value::is_object) {
            result["structuredContent"] = value;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn acp_tools_need_explicit_active_names() {
        let read: SharedTool = Arc::new(crate::tools::ReadTool::new(".".into()));
        let write: SharedTool = Arc::new(crate::tools::WriteTool::new(".".into()));
        let mut registry = ToolRegistry::new([read, write]);
        assert!(allowed_tools(&registry, &[]).is_empty());
        let names = [json!("read"), json!("*")];
        let offered = allowed_tools(&registry, &names);
        assert_eq!(offered.len(), 1);
        assert_eq!(offered[0].name(), "read");
        registry.set_active_tools(&["write"]);
        assert!(allowed_tools(&registry, &names).is_empty());
    }

    #[test]
    fn acp_instructions_exclude_pi_tool_guidance() {
        let mut options = crate::system_prompt::BuildSystemPromptOptions::new(std::path::Path::new("."));
        options.custom_prompt = Some("Custom".into());
        options.append_system_prompt = "Append".into();
        options.sections = vec![("extension".into(), "Extra".into()), ("codemode".into(), "Hidden".into())];
        assert_eq!(instructions(&options), "Custom\n\nAppend\n\nExtra");
        let rendered = crate::system_prompt::render_system_prompt(&options).unwrap();
        options.force_system_prompt = Some(format!("{rendered}\nUse blue"));
        assert_eq!(instructions(&options), "Custom\n\nAppend\n\nExtra\nUse blue");
        options.custom_prompt = None;
        options.force_system_prompt = None;
        let rendered = crate::system_prompt::render_system_prompt(&options).unwrap();
        options.force_system_prompt = Some(format!("First\n{rendered}\nLast"));
        assert_eq!(instructions(&options), "First\nAppend\n\nExtra\nLast");
        options.force_system_prompt = Some("Forced".into());
        assert_eq!(instructions(&options), "Forced");
    }
}
