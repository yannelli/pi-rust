//! Mid-turn input uses the live connection without taking the session slot held by `drive`.

use std::collections::HashMap;
use std::future::poll_fn;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::task::Poll;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::broadcast;

use super::connection::Connection;
use crate::types::{ContentBlock, Message, UserContent};

const STEER_TIMEOUT: Duration = Duration::from_secs(30);
const KIRO_METHOD: &str = "_session/steer";

#[derive(Clone, Copy)]
enum Protocol {
    Steering { images: bool },
    Kiro,
}

fn protocol(initialize: &Value) -> Option<Protocol> {
    let capabilities = &initialize["agentCapabilities"];
    if capabilities["_meta"]["kiro"]["extensionMethods"]
        .as_array()
        .is_some_and(|methods| methods.iter().any(|method| method == KIRO_METHOD))
    {
        return Some(Protocol::Kiro);
    }
    if initialize["_meta"]["steering"]["supported"] != true {
        return None;
    }
    // Older adapters advertise the same flag but ignore promptRequired and start a detached turn.
    // Claude 0.65 also keeps the original prompt open across the steering interrupt.
    let agent = &initialize["agentInfo"];
    let minimum = match agent["name"].as_str()? {
        "@agentclientprotocol/claude-agent-acp" => [0, 65, 0],
        "@agentclientprotocol/codex-acp" => [2, 4, 0],
        "Copilot" => [1, 0, 125],
        _ => return None,
    };
    let mut parts = agent["version"].as_str()?.split('.');
    let release: [u32; 3] = [parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?];
    if parts.next().is_some() || release < minimum {
        return None;
    }
    Some(Protocol::Steering { images: capabilities["promptCapabilities"]["image"] == true })
}

#[derive(Clone)]
enum Delivery {
    Injected(String),
    Cleared(String),
    End,
}

struct Turn {
    connection: Arc<Connection>,
    session_id: String,
    protocol: Protocol,
    deliveries: tokio::sync::RwLock<()>,
    outcomes: broadcast::Sender<Delivery>,
}

type Key = (String, String);
type Turns = HashMap<Key, Arc<Turn>>;
static ACTIVE: LazyLock<Mutex<Turns>> = LazyLock::new(Mutex::default);

fn active() -> MutexGuard<'static, Turns> {
    ACTIVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[must_use]
pub(super) struct Guard {
    key: Key,
    turn: Arc<Turn>,
}

impl Guard {
    pub(super) fn observe(&self, params: &Value) {
        let update = &params["update"];
        let kiro = &update["_meta"]["kiro"];
        if params["sessionId"] != self.turn.session_id
            || update["sessionUpdate"] != "session_info_update"
            || kiro["replay"] == true
        {
            return;
        }
        let Some(id) = kiro["messageId"].as_str() else { return };
        let outcome = match kiro["kind"].as_str() {
            Some("steering_injected") => Delivery::Injected(id.into()),
            Some("steering_cleared") => Delivery::Cleared(id.into()),
            _ => return,
        };
        let _ = self.turn.outcomes.send(outcome);
    }

    /// Stop accepting input before waiting for the acknowledgements already in flight.
    pub(super) async fn finish(self) {
        let turn = self.turn.clone();
        drop(self);
        drop(turn.deliveries.write().await);
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let mut turns = active();
        let _ = self.turn.outcomes.send(Delivery::End);
        if turns.get(&self.key).is_some_and(|turn| Arc::ptr_eq(turn, &self.turn)) {
            turns.remove(&self.key);
        }
    }
}

pub(super) fn activate(
    initialize: &Value,
    provider: &str,
    pi_session: &str,
    session_id: &str,
    connection: Arc<Connection>,
) -> Option<Guard> {
    let protocol = protocol(initialize)?;
    let key = (provider.to_string(), pi_session.to_string());
    let turn = Arc::new(Turn {
        connection,
        session_id: session_id.to_string(),
        protocol,
        deliveries: Default::default(),
        outcomes: broadcast::channel(64).0,
    });
    active().insert(key.clone(), turn.clone());
    Some(Guard { key, turn })
}

impl Protocol {
    fn request(self, session_id: &str, message: &Message) -> Option<(&'static str, Value)> {
        let Message::User(user) = message else { return None };
        let text = user.content.text();
        // Commands and file mentions need the normal prompt path, not a literal text injection.
        if text.trim_start().starts_with('/') || text.split_whitespace().any(|word| word.starts_with('@')) {
            return None;
        }
        let mut prompt = Vec::new();
        if !text.trim().is_empty() {
            prompt.push(json!({"type": "text", "text": text}));
        }
        if let UserContent::Blocks(blocks) = &user.content {
            for block in blocks {
                match block {
                    ContentBlock::Text { .. } => {}
                    ContentBlock::Image { .. } if matches!(self, Self::Steering { images: true }) => {
                        prompt.push(json!(block));
                    }
                    _ => return None,
                }
            }
        }
        if prompt.is_empty() {
            return None;
        }
        Some(match self {
            Self::Kiro => (KIRO_METHOD, json!({"sessionId": session_id, "message": text})),
            Self::Steering { .. } => (
                "_session/steering",
                json!({
                    "sessionId": session_id, "prompt": prompt, "_meta": {"steering": {"idleBehavior": "promptRequired"}}
                }),
            ),
        })
    }

    fn accepted(self, reply: &Value) -> Option<bool> {
        match self {
            Self::Kiro => match reply["queued"].as_bool()? {
                false => Some(false),
                true => reply["messageId"].as_str().filter(|id| !id.is_empty()).map(|_| true),
            },
            Self::Steering { .. } => match reply["outcome"].as_str() {
                Some("injected" | "startedNewTurn") => Some(true),
                Some("promptRequired" | "failed") => Some(false),
                _ => None,
            },
        }
    }
}

/// `true` means the agent owns the message. Only `false` is safe to enqueue locally.
/// An error means delivery could not be confirmed; retrying might submit the message twice.
pub async fn steer(
    provider: &str,
    pi_session: &str,
    message: &Message,
    record: impl FnOnce() -> Result<(), String>,
) -> Result<bool, String> {
    steer_with(provider, pi_session, message, || std::future::ready(record())).await
}

/// Like `steer`, but wait for asynchronous message hooks before releasing the turn.
pub async fn steer_with<F: Future<Output = Result<(), String>>>(
    provider: &str,
    pi_session: &str,
    message: &Message,
    record: impl FnOnce() -> F,
) -> Result<bool, String> {
    let key = (provider.to_string(), pi_session.to_string());
    let Some(turn) = active().get(&key).cloned() else { return Ok(false) };
    let Ok(_delivery) = turn.deliveries.try_read() else { return Ok(false) };
    let protocol = turn.protocol;
    let Some((method, params)) = protocol.request(&turn.session_id, message) else { return Ok(false) };
    // Events may arrive before the RPC reply identifies our queued message.
    let mut outcomes = turn.outcomes.subscribe();
    let mut request = std::pin::pin!(turn.connection.request(method, params, STEER_TIMEOUT));
    // Connection enqueues on first poll. Keep that poll atomic with unpublishing the turn,
    // then honor the reply even if session/prompt finishes before it arrives.
    let mut sent = false;
    let reply = poll_fn(|cx| {
        if sent {
            return request.as_mut().poll(cx).map(Some);
        }
        let turns = active();
        if !turns.get(&key).is_some_and(|current| Arc::ptr_eq(&turn, current))
            || turn.connection.closed_reason().is_some()
        {
            return Poll::Ready(None);
        }
        sent = true;
        request.as_mut().poll(cx).map(Some)
    })
    .await;
    let value = match reply {
        None => return Ok(false),
        Some(Ok(value)) => value,
        Some(Err(error)) if matches!(error.code, -32602..=-32600) => return Ok(false),
        Some(Err(error)) => return Err(format!("{provider}: could not confirm steering delivery: {error}")),
    };
    if !protocol.accepted(&value).ok_or_else(|| format!("{provider}: unrecognized {method} reply"))? {
        return Ok(false);
    }
    if matches!(protocol, Protocol::Kiro) {
        confirm_injection(&mut outcomes, &value["messageId"]).await?;
    }
    record().await.map_err(|e| format!("Agent accepted the message but pi could not save it: {e}"))?;
    Ok(true)
}

async fn confirm_injection(outcomes: &mut broadcast::Receiver<Delivery>, message_id: &Value) -> Result<(), String> {
    loop {
        match outcomes.recv().await {
            Ok(Delivery::Injected(id)) if message_id == &id => return Ok(()),
            Ok(Delivery::Cleared(id)) if message_id == &id => {
                return Err("Kiro cleared the queued message before delivery.".into());
            }
            Ok(Delivery::End) | Err(_) => return Err("Could not confirm Kiro steering delivery.".into()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
