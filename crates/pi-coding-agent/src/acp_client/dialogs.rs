//! ACP agent questions and consent. Dismissal never selects a permission or submits a form.

mod form;
#[cfg(test)]
mod tests;

use pi_ai::providers::acp::PermissionRequest;
use serde_json::{Value, json};
use url::{Host, Url};

use crate::extension_ui::{DialogOptions, ExtensionUi};

fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| !s.trim().is_empty())
}

async fn choose(ui: &dyn ExtensionUi, title: &str, labels: &[String]) -> Option<usize> {
    let answer = ui.select(title, labels, DialogOptions::default()).await?;
    labels.iter().position(|label| *label == answer)
}

pub(super) async fn elicit(ui: &dyn ExtensionUi, agent: &str, params: &Value) -> Result<Value, String> {
    let scoped = match (params.get("sessionId"), params.get("requestId")) {
        (Some(id), None) => text(id).is_some() && (params["toolCallId"].is_null() || params["toolCallId"].is_string()),
        (None, Some(id)) => params["toolCallId"].is_null() && (id.is_null() || id.is_string() || id.is_i64()),
        _ => false,
    };
    if !scoped {
        return Err("Invalid elicitation scope".into());
    }
    let message = text(&params["message"]).ok_or("Missing elicitation message")?;
    match params["mode"].as_str() {
        Some("form") => form::ask(ui, agent, message, &params["requestedSchema"]).await,
        Some("url") => {
            text(&params["elicitationId"]).ok_or("Missing elicitation ID")?;
            let url = text(&params["url"]).ok_or("Missing elicitation URL")?;
            let title = format!("{} asks: {}", agent.escape_debug(), message.escape_debug());
            let action = ask_url(ui, &title, url, pi_ai::auth::oauth::open_browser).await?;
            Ok(json!({"action": action}))
        }
        _ => Err("Missing or unsupported elicitation mode".into()),
    }
}

/// Kiro owns the policy. Only a persistent choice can carry a workspace rule.
pub(super) async fn consent(ui: &dyn ExtensionUi, request: &PermissionRequest, consent: &Value) -> Option<Value> {
    let root = text(&consent["workspaceRoot"]);
    let resource = text(&consent["resource"]);
    let persist = consent["persistableConsent"] == true && root.is_some() && resource.is_some();
    let mut labels = Vec::new();
    let mut options = Vec::new();
    for (id, name, kind) in &request.options {
        let persistent = match kind.as_str() {
            "allow_once" | "reject_once" => false,
            "allow_always" | "reject_always" if persist => true,
            _ => continue,
        };
        if id.trim().is_empty() || request.options.iter().filter(|(other, _, _)| id == other).count() != 1 {
            continue;
        }
        let action = kind.replace('_', " ");
        labels.push(format!("{}. {action}: {}", labels.len() + 1, name.escape_debug()));
        options.push((id, persistent));
    }
    if options.is_empty() {
        return None;
    }
    let mut title = format!("{} asks to run: {}", request.agent_name.escape_debug(), request.title.escape_debug());
    for (key, label) in [("capability", "Capability"), ("resource", "Resource"), ("triggeringResource", "Trigger")] {
        if let Some(value) = text(&consent[key]) {
            title.push_str(&format!("\n{label}: {}", value.escape_debug()));
        }
    }
    let index = choose(ui, &title, &labels).await?;
    let (id, persistent) = options[index];
    let mut response = json!({"outcome":{"outcome":"selected", "optionId":id}});
    if persistent {
        let root = root?;
        let title = format!("{title}\n{}\nWorkspace: {}", labels[index], root.escape_debug());
        choose(ui, &format!("{title}\nSave rule for:"), &["Workspace".into()]).await?;
        let opts = DialogOptions { prefill: Some(resource?.to_string()), ..DialogOptions::default() };
        let pattern = ui.input(&format!("{title}\nResource pattern"), None, opts).await?;
        if pattern.trim().is_empty() {
            return None;
        }
        response["_meta"] = json!({"kiro":{"consent":{"scope":"workspace", "resource":pattern, "workspaceRoot":root}}});
    }
    Some(response)
}

pub(super) async fn open_url(ui: &dyn ExtensionUi, agent: &str, url: &str) -> Result<bool, String> {
    let title = format!("{} asks you to sign in", agent.escape_debug());
    Ok(ask_url(ui, &title, url, pi_ai::auth::oauth::open_browser).await? == "accept")
}

async fn ask_url(
    ui: &dyn ExtensionUi,
    title: &str,
    raw: &str,
    open: impl FnOnce(&str),
) -> Result<&'static str, String> {
    let url = Url::parse(raw).map_err(|_| "Invalid URL")?;
    let host = url.host().ok_or("Missing URL host")?;
    let (scheme, target) = raw.split_once("://").ok_or("Expected an absolute web URL")?;
    let authority = target.split(['/', '?', '#']).next().unwrap_or_default();
    let local = match host {
        Host::Domain(name) => name == "localhost",
        Host::Ipv4(ip) => ip.is_loopback(),
        Host::Ipv6(ip) => ip.is_loopback(),
    };
    // The system launcher also accepts files and custom protocols. Show and open the same normalized web URL.
    if !(url.scheme() == "https" || (url.scheme() == "http" && local))
        || !scheme.eq_ignore_ascii_case(url.scheme())
        || authority.is_empty()
        || authority.contains('@')
        || raw.contains('\\')
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("Expected HTTPS or loopback HTTP without credentials".into());
    }
    let mut prompt = format!("{title}\n\nDomain: {host}\n{url}");
    if host.to_string().split('.').any(|part| part.starts_with("xn--")) {
        prompt.push_str("\nWarning: this Punycode domain can resemble another domain.");
    }
    let labels = ["Decline", "Open in browser", "Cancel"].map(String::from);
    Ok(match choose(ui, &prompt, &labels).await {
        Some(0) => "decline",
        Some(1) => {
            open(url.as_str());
            "accept"
        }
        _ => "cancel",
    })
}
