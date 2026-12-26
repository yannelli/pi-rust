//! Opt-in discovery, transcript replay and native forks. Ordinary reconnects never import replay.
use serde_json::{Value, json};
use std::path::Path;

use super::client::agent_path;
use super::session::{SESSION_TIMEOUT, connect, rpc, slot};
use super::{API, DEFAULT_MODEL, agent};
use crate::{AssistantMessage, ContentBlock, Message};

#[derive(Debug)]
pub struct RemoteSession {
    pub id: String,
    pub title: String,
    pub updated: String,
}

pub async fn list_sessions(
    provider: &str,
    cwd: &Path,
    cursor: Option<&str>,
) -> Result<(Vec<RemoteSession>, Option<String>), String> {
    let agent = agent(provider).ok_or("Unknown ACP agent")?;
    let connected = connect(&agent, cwd, false).await?;
    let caps = &connected.initialize["agentCapabilities"];
    if !caps["sessionCapabilities"]["list"].is_object() {
        return Err(format!("{} does not offer session history", agent.name));
    }
    let mut params = json!({"cwd":agent_path(cwd)});
    if let Some(cursor) = cursor {
        params["cursor"] = json!(cursor);
    }
    let page =
        connected.connection.request("session/list", params, SESSION_TIMEOUT).await.map_err(|e| rpc(&agent.name, e))?;
    let canonical = cwd.canonicalize().map_err(|e| e.to_string())?;
    let sessions = page["sessions"]
        .as_array()
        .ok_or("Missing ACP sessions")?
        .iter()
        .filter_map(|row| {
            let root = Path::new(row["cwd"].as_str()?);
            if root != cwd && (!root.is_absolute() || root.canonicalize().ok()? != canonical) {
                return None;
            }
            let title = row["title"].as_str().unwrap_or("Untitled");
            Some(RemoteSession {
                id: row["sessionId"].as_str()?.into(),
                title: clean(title),
                updated: clean(row["updatedAt"].as_str().unwrap_or("")),
            })
        })
        .collect();
    Ok((sessions, page["nextCursor"].as_str().filter(|c| !c.is_empty() && Some(*c) != cursor).map(str::to_owned)))
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(150).collect()
}

pub async fn delete_session(provider: &str, cwd: &Path, id: &str) -> Result<(), String> {
    let agent = agent(provider).ok_or("Unknown ACP agent")?;
    let connected = connect(&agent, cwd, false).await?;
    if !connected.initialize["agentCapabilities"]["sessionCapabilities"]["delete"].is_object() {
        return Err(format!("{} does not support deleting sessions", agent.name));
    }
    connected
        .connection
        .request("session/delete", json!({"sessionId":id}), SESSION_TIMEOUT)
        .await
        .map_err(|e| rpc(&agent.name, e))?;
    Ok(())
}

#[derive(Default)]
struct Replay {
    chunks: Vec<(bool, Option<String>, String)>,
    bytes: usize,
}

impl Replay {
    fn receive(
        &mut self,
        conn: &super::connection::Connection,
        id: &str,
        event: super::connection::Incoming,
    ) -> Result<(), String> {
        if let Some(req) = event.id {
            conn.respond_error(req, -32601, "Not available during history import");
        } else if event.method == "session/update" && event.params["sessionId"] == id {
            self.push(&event.params["update"])?;
        }
        Ok(())
    }

    fn push(&mut self, update: &Value) -> Result<(), String> {
        let user = match update["sessionUpdate"].as_str() {
            Some("user_message_chunk") => true,
            Some("agent_message_chunk") => false,
            _ => return Ok(()),
        };
        let Some(text) = super::render::content_text(&update["content"]) else { return Ok(()) };
        let id = update["messageId"].as_str();
        self.bytes += text.len() + id.map_or(0, str::len);
        if self.bytes > 32 * 1024 * 1024 || self.chunks.len() >= 100_000 {
            return Err("ACP history exceeds the import limit".into());
        }
        if let Some((prior, key, body)) = self.chunks.last_mut()
            && *prior == user
            && key.as_deref() == id
        {
            body.push_str(&text);
        } else {
            self.chunks.push((user, id.map(str::to_string), text));
        }
        Ok(())
    }

    fn messages(self, provider: &str) -> Vec<Message> {
        self.chunks
            .into_iter()
            .map(|(user, id, text)| {
                if user {
                    return Message::user(text);
                }
                Message::Assistant(AssistantMessage {
                    provider: provider.into(),
                    api: API.into(),
                    model: DEFAULT_MODEL.into(),
                    response_id: id,
                    timestamp: crate::now_ms(),
                    content: vec![ContentBlock::text(text)],
                    ..Default::default()
                })
            })
            .collect()
    }
}

/// Read a preview without granting file, terminal or MCP access to an unrelated session.
pub async fn import_session(provider: &str, cwd: &Path, id: &str) -> Result<Vec<Message>, String> {
    let agent = agent(provider).ok_or("Unknown ACP agent")?;
    let mut connected = connect(&agent, cwd, false).await?;
    if connected.initialize["agentCapabilities"]["loadSession"] != true {
        return Err("Agent does not support session replay".into());
    }
    let conn = &connected.connection;
    let mut events = conn.incoming.lock().await;
    let params = json!({"sessionId":id,"cwd":agent_path(cwd),"mcpServers":[]});
    let request = conn.request("session/load", params, SESSION_TIMEOUT);
    tokio::pin!(request);
    let mut replay = Replay::default();
    loop {
        tokio::select! {
            Some(event) = events.recv() => replay.receive(conn, id, event)?,
            reply = &mut request => {
                reply.map_err(|e| rpc(&agent.name, e))?;
                while let Ok(event) = events.try_recv() {
                    replay.receive(conn, id, event)?;
                }
                break;
            }
        }
    }
    if connected.initialize["agentCapabilities"]["sessionCapabilities"]["close"].is_object() {
        conn.request("session/close", json!({"sessionId":id}), SESSION_TIMEOUT)
            .await
            .map_err(|e| rpc(&agent.name, e))?;
    }
    connected.process.shutdown().await;
    Ok(replay.messages(provider))
}

/// Only request a historical fork when the agent can identify that exact message.
pub async fn fork_session(provider: &str, pi: &str, tip: bool, point: Option<&str>) -> Result<Option<String>, String> {
    let shared = slot(provider, pi);
    let mut guard = shared.try_lock().map_err(|_| "Wait until the agent turn ends")?;
    let Some(rt) = guard.as_mut() else { return Ok(None) };
    if !rt.supports("fork") || (rt.initialize["agentCapabilities"]["loadSession"] != true && !rt.supports("resume")) {
        return Ok(None);
    }
    let mut params = json!({"cwd":rt.setup["cwd"],"mcpServers":rt.setup["mcpServers"]});
    if let Some(dirs) = rt.setup.get("additionalDirectories") {
        params["additionalDirectories"] = dirs.clone();
    }
    params["sessionId"] = json!(rt.session_id);
    if !tip {
        let Some(point) = point else { return Ok(None) };
        if rt.initialize.pointer("/agentCapabilities/sessionCapabilities/fork/_meta/kiro/messageId")
            == Some(&Value::Bool(true))
        {
            params["_meta"]["kiro"]["messageId"] = json!(point);
        } else if matches!(
            rt.initialize["agentInfo"]["name"].as_str(),
            Some("@agentclientprotocol/claude-agent-acp" | "@agentclientprotocol/codex-acp")
        ) {
            params["_meta"]["jetbrains"]["air"]["fork"] = json!({"version":1,"messageId":point});
        } else {
            return Ok(None);
        }
    }
    let reply = rt.exchange("session/fork", params, SESSION_TIMEOUT).await.map_err(|e| rpc(&rt.agent.name, e))?;
    let child = reply["sessionId"]
        .as_str()
        .filter(|s| !s.is_empty() && *s != rt.session_id)
        .ok_or("Invalid fork session id")?;
    Ok(Some(child.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_groups_visible_chunks_by_id() {
        let mut replay = Replay::default();
        for (kind, id) in [
            ("user_message_chunk", "1"),
            ("agent_thought_chunk", "2"),
            ("agent_message_chunk", "2"),
            ("agent_message_chunk", "2"),
            ("agent_message_chunk", "3"),
        ] {
            replay.push(&json!({"sessionUpdate":kind,"messageId":id,"content":{"type":"text","text":"x"}})).unwrap();
        }
        let messages = replay.messages("fake");
        assert_eq!(messages.len(), 3);
        let Message::Assistant(reply) = &messages[1] else { panic!("missing reply") };
        assert_eq!(reply.response_id.as_deref(), Some("2"));
        assert_eq!(reply.content, vec![ContentBlock::text("xx")]);
    }
}
