//! Permission choices belong to the live pi session, never the saved ACP session.

use std::collections::HashSet;
use std::sync::Mutex;

use pi_ai::providers::acp::PermissionRequest;

use crate::agent_session::lock;
use crate::extension_ui::{DialogOptions, ExtensionUi, NotifyType};

const AUTO_APPROVE: &str = "Auto-approve for this session";

#[derive(Default)]
pub(crate) struct SessionPermissions {
    providers: Mutex<HashSet<String>>,
    dialog: tokio::sync::Mutex<()>,
}

impl SessionPermissions {
    fn auto_approve(&self, provider: &str) -> bool {
        lock(&self.providers).contains(provider)
    }

    pub(crate) fn notify_status(&self, ui: &dyn ExtensionUi, provider: &str) {
        if self.auto_approve(provider) {
            let message = format!("Auto-approve on for {provider} this session. Use /acp auto-approve off to stop.");
            ui.notify(&message, Some(NotifyType::Warning));
        } else {
            ui.notify(&format!("Auto-approve off for {provider}."), Some(NotifyType::Info));
        }
    }

    pub(crate) fn set_auto_approve(&self, provider: &str, enabled: bool) {
        let mut providers = lock(&self.providers);
        if enabled {
            providers.insert(provider.to_string());
        } else {
            providers.remove(provider);
        }
    }
}

// Some agents encode a question as several allow_once choices. Never answer those or
// select allow_always, which can grant access beyond the lifetime of this session.
fn allow_once(request: &PermissionRequest) -> Option<&str> {
    let mut choices = request.options.iter().filter(|(_, _, kind)| kind == "allow_once");
    let (id, _, _) = choices.next()?;
    if id.is_empty()
        || choices.next().is_some()
        || request.options.iter().filter(|(other, _, _)| other == id).count() != 1
    {
        return None;
    }
    Some(id)
}

/// Unique labels for the permission options, in their order.
fn labels(request: &PermissionRequest) -> Vec<String> {
    let mut labels: Vec<String> = Vec::new();
    for (_, name, kind) in &request.options {
        let base = if name.is_empty() { kind.replace('_', " ") } else { name.clone() };
        let label = if labels.contains(&base) { format!("{base} ({kind})") } else { base };
        labels.push(label);
    }
    labels
}

pub(super) async fn select(
    ui: &dyn ExtensionUi,
    request: &PermissionRequest,
    permissions: Option<&SessionPermissions>,
) -> Option<String> {
    // Concurrent requests must see the choice made in the first dialog.
    let _dialog = match permissions {
        Some(permissions) => Some(permissions.dialog.lock().await),
        None => None,
    };
    let approval = permissions.zip(allow_once(request));
    if let Some((permissions, id)) = approval
        && permissions.auto_approve(&request.provider)
    {
        return Some(id.to_string());
    }
    let mut labels = labels(request);
    if approval.is_some() && !labels.iter().any(|label| label == AUTO_APPROVE) {
        labels.push(AUTO_APPROVE.to_string());
    }
    let title = format!("{} asks to run: {}", request.agent_name, request.title);
    let chosen = ui.select(&title, &labels, DialogOptions::default()).await?;
    let index = labels.iter().position(|label| *label == chosen)?;
    if let Some((id, _, _)) = request.options.get(index) {
        return Some(id.clone());
    }
    let (permissions, id) = approval?;
    permissions.set_auto_approve(&request.provider, true);
    permissions.notify_status(ui, &request.provider);
    Some(id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension_ui::NoOpExtensionUi;

    fn request(options: &[(&str, &str)]) -> PermissionRequest {
        PermissionRequest {
            provider: "kiro-acp".into(),
            agent_name: "Kiro".into(),
            pi_session: "p1".into(),
            title: "Edit".into(),
            kind: None,
            options: options.iter().map(|(id, kind)| (id.to_string(), "Allow".into(), kind.to_string())).collect(),
            tool_call: serde_json::Value::Null,
        }
    }

    #[tokio::test]
    async fn auto_approval_uses_the_offered_id_only_for_the_enabled_provider_and_session() {
        let permissions = SessionPermissions::default();
        let mut edit = request(&[("deny", "reject_once"), ("always-accept", "allow_always"), ("accept", "allow_once")]);
        permissions.set_auto_approve("kiro-acp", true);
        assert_eq!(select(&NoOpExtensionUi, &edit, Some(&permissions)).await.as_deref(), Some("accept"));
        assert_eq!(select(&NoOpExtensionUi, &edit, Some(&SessionPermissions::default())).await, None);
        assert_eq!(select(&NoOpExtensionUi, &edit, None).await, None);
        edit.provider = "other-acp".into();
        assert_eq!(select(&NoOpExtensionUi, &edit, Some(&permissions)).await, None);
    }

    #[test]
    fn auto_approval_skips_persistent_unknown_and_ambiguous_choices() {
        assert_eq!(allow_once(&request(&[("accept", "allow_always"), ("deny", "reject_once")])), None);
        assert_eq!(allow_once(&request(&[("allow_once", "custom")])), None);
        assert_eq!(allow_once(&request(&[("yes", "allow_once"), ("no", "allow_once")])), None);
        assert_eq!(allow_once(&request(&[("same", "allow_once"), ("same", "reject_once")])), None);
        assert_eq!(allow_once(&request(&[("", "allow_once")])), None);
    }
}
