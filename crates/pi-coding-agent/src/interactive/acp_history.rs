//! ACP history belongs to the selected agent. No remote discovery on the local /resume path.
use super::mode::InteractiveMode;
use crate::acp_client::host;
use crate::extension_ui::{DialogOptions, ExtensionUi};
use pi_ai::providers::acp;

impl InteractiveMode {
    pub(super) fn agent_control(&self, action: &str, arg: &str, unsupported: impl FnOnce(&Self) + 'static) {
        let session = self.session();
        let Some(model) = session.model().filter(super::acp_session::is_registered_acp) else {
            return unsupported(self);
        };
        if !session.is_idle() {
            return self.show_warning("Wait until the agent turn ends.");
        }
        let pi = session.session_id();
        let (action, arg) = (action.to_string(), arg.to_string());
        self.spawn(move |mode| async move {
            let current = || {
                mode.session().session_id() == pi
                    && mode.session().model().is_some_and(|m| m.provider == model.provider && m.id == model.id)
            };
            if !current() {
                return;
            }
            // A fresh session has no capabilities until the agent opens.
            if acp::command_available(&model.provider, &pi, &action).is_err()
                && (mode.prepare_acp_session().await.is_none() || !current())
            {
                return;
            }
            match acp::command_available(&model.provider, &pi, &action) {
                Ok(false) => return unsupported(&mode),
                Err(message) => return mode.show_warning(message),
                Ok(true) => {}
            }
            match acp::command(&model.provider, &pi, &action, &arg).await {
                Ok(text) if action == "rename" => {
                    if text != arg
                        && session.session_name().as_deref() == Some(&arg)
                        && let Err(e) = session.set_session_name(&text)
                    {
                        mode.show_error(&e.to_string());
                    }
                }
                Ok(text) => mode.show_status(&text),
                Err(e) => mode.show_error(&e),
            }
        });
    }

    pub(super) fn acp_history(&self, delete: bool) {
        let session = self.session();
        let Some(model) = session.model().filter(|m| m.api == acp::API) else {
            return self.show_warning("Select an ACP model first.");
        };
        if !session.is_idle() {
            return self.show_warning("Wait until the agent turn ends.");
        }
        self.spawn(move |mode| async move {
            let provider = &model.provider;
            let mut cursor = None;
            let selected = loop {
                let (page, next) = match acp::list_sessions(provider, session.cwd(), cursor.as_deref()).await {
                    Ok(page) => page,
                    Err(error) => return mode.show_error(&error),
                };
                let mut labels: Vec<_> =
                    page.iter().enumerate().map(|(i, s)| format!("{}. {}  {}", i + 1, s.title, s.updated)).collect();
                if next.is_some() {
                    labels.push("Next page".into());
                }
                if labels.is_empty() {
                    return mode.show_status("No agent sessions for this folder.");
                }
                let title = if delete { "Delete agent session" } else { "Resume agent session" };
                let Some(choice) = mode.extension_ui().select(title, &labels, DialogOptions::default()).await else {
                    return;
                };
                let Some(i) = labels.iter().position(|row| row == &choice) else { return };
                if i < page.len() {
                    break page.into_iter().nth(i).expect("valid session index");
                }
                cursor = next;
            };
            if mode.session().session_id() != session.session_id() || !session.is_idle() {
                return mode.show_warning("The current session changed.");
            }
            let id = selected.id;
            if let Err(error) = host::ensure_unlinked(&mode.agent_dir, provider, &id) {
                return mode.show_warning(&error.to_string());
            }
            if delete {
                if !mode
                    .ask_confirm(
                        "Delete agent session?",
                        &format!("Delete {} from {provider}? This cannot be undone.", selected.title),
                    )
                    .await
                {
                    return;
                }
                if let Err(error) = host::ensure_unlinked(&mode.agent_dir, provider, &id) {
                    return mode.show_warning(&error.to_string());
                }
                return match acp::delete_session(provider, session.cwd(), &id).await {
                    Ok(()) => mode.show_status("Agent session deleted."),
                    Err(e) => mode.show_error(&e),
                };
            }
            let messages = match acp::import_session(provider, session.cwd(), &id).await {
                Ok(messages) => messages,
                Err(e) => return mode.show_error(&e),
            };
            if mode.session().session_id() != session.session_id() || !session.is_idle() {
                return mode.show_warning("The current session changed.");
            }
            if let Err(error) = host::ensure_unlinked(&mode.agent_dir, provider, &id) {
                return mode.show_warning(&error.to_string());
            }
            let runtime = mode.runtime.clone();
            let setup: crate::agent_session::AsyncSetupFn = Box::new(move |session| {
                Box::pin(async move {
                    session.set_model(model.clone(), false).await?;
                    let mut manager = session.session_manager();
                    manager.append_model_change(&model.provider, &model.id)?;
                    for message in &messages {
                        manager.append_message(message)?;
                    }
                    manager.append_session_info(&selected.title)?;
                    host::bind_session(&session.services().agent_dir, &model.provider, manager.session_id(), Some(id))?;
                    Ok(())
                })
            });
            match tokio::spawn(async move { runtime.new_session_with(None, Some(setup)).await }).await {
                Ok(Ok(result)) if !result.cancelled => mode.show_status("Agent session loaded."),
                Ok(Ok(_)) => {}
                Ok(Err(e)) => mode.show_error(&e.to_string()),
                Err(e) => mode.show_error(&e.to_string()),
            }
        });
    }
}
