//! Send preselected options at setup only to agents that advertise session/options.
use super::{
    PENDING,
    session::{Runtime, SESSION_TIMEOUT, boolean_ids, rpc, selectors},
};
use serde_json::{Value, json};

impl Runtime {
    pub(super) async fn apply_pending_options(&mut self, setup: &mut Value) -> Result<(), String> {
        let key = (self.agent.provider.clone(), self.client.pi_session.clone());
        let pending = PENDING.lock().unwrap_or_else(|p| p.into_inner()).get(&key).cloned();
        let Some(pending) = pending else { return Ok(()) };
        let mut params = json!({"cwd":setup["cwd"]});
        if let Some(roots) = setup.get("additionalDirectories") {
            params["additionalDirectories"] = roots.clone();
        }
        let saved = setup["sessionId"].as_str();
        if let Some(id) = saved {
            params["sessionId"] = json!(id);
        }
        let reply = match self.exchange("session/options", params, SESSION_TIMEOUT).await {
            Ok(reply) => reply,
            // A stale saved id is handled by the normal resume/load fallback.
            Err(error)
                if error.code == -32601
                    || saved.is_some_and(|id| error.code == -32603 || error.is_missing_session(id)) =>
            {
                return Ok(());
            }
            Err(error) => return Err(rpc(&self.agent.name, error)),
        };
        let boolean = boolean_ids(reply["configOptions"].as_array().map_or(&[], Vec::as_slice));
        let mut options = setup["configOptions"].as_array().cloned().unwrap_or_default();
        for selector in selectors(&reply, None) {
            if selector.legacy_mode {
                continue;
            }
            let Some((_, value)) = pending.iter().find(|(key, _)| *key == selector.id || *key == selector.category)
            else {
                continue;
            };
            if !selector.choices.iter().any(|choice| choice.id == *value) {
                continue;
            }
            options.retain(|o| o["configId"] != selector.id);
            options.push(if boolean.contains(&selector.id) {
                json!({"configId":selector.id,"value":value=="true","type":"boolean"})
            } else {
                json!({"configId":selector.id,"value":value})
            });
        }
        if !options.is_empty() {
            setup["configOptions"] = Value::Array(options);
        }
        Ok(())
    }
}
