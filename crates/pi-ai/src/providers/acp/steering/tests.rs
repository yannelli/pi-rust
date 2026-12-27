use super::*;
use crate::providers::acp::connection::Incoming;
use crate::types::UserMessage;

const CLAUDE: &str = "@agentclientprotocol/claude-agent-acp";
const CODEX: &str = "@agentclientprotocol/codex-acp";

async fn steer(provider: &str, pi: &str, msg: &Message) -> Result<bool, String> {
    super::steer(provider, pi, msg, || Ok(())).await
}

#[tokio::test]
async fn an_accepted_message_is_recorded_before_the_turn_finishes() {
    let (client, agent) = pair();
    let guard = activate(&initialize(CODEX, "2.4.0"), "codex", "delivery", "s", client).unwrap();
    let saved = std::cell::Cell::new(false);
    let message = Message::user("use test data");
    let (result, ()) = tokio::join!(
        super::steer("codex", "delivery", &message, || {
            saved.set(true);
            Ok(())
        }),
        async {
            let request = receive(&agent).await;
            let mut finish = std::pin::pin!(guard.finish());
            assert!(futures::poll!(&mut finish).is_pending());
            agent.respond(request.id.unwrap(), json!({"outcome":"injected"}));
            finish.await;
            assert!(saved.get());
        }
    );
    assert!(result.unwrap());
}

fn initialize(name: &str, version: &str) -> Value {
    json!({
        "agentInfo": {"name": name, "version": version},
        "_meta": {"steering": {"supported": true}}
    })
}

fn pair() -> (Arc<Connection>, Arc<Connection>) {
    let (client, agent) = tokio::io::duplex(4096);
    let (reader, writer) = tokio::io::split(client);
    let client = Connection::new("Test client", reader, writer);
    let (reader, writer) = tokio::io::split(agent);
    (client, Connection::new("Test agent", reader, writer))
}

async fn receive(agent: &Connection) -> Incoming {
    let mut incoming = agent.incoming.lock().await;
    tokio::time::timeout(Duration::from_secs(5), incoming.recv()).await.unwrap().unwrap()
}

#[test]
fn requires_advertisement_and_host_owned_idle_fallback() {
    for (name, supported, too_old) in
        [(CLAUDE, "0.65.0", "0.64.2"), (CODEX, "2.4.0", "2.3.9"), ("Copilot", "1.0.125", "1.0.124")]
    {
        let mut init = initialize(name, supported);
        assert!(matches!(protocol(&init), Some(Protocol::Steering { .. })));
        init["_meta"]["steering"]["supported"] = json!(false);
        init["agentCapabilities"]["_meta"]["steering"]["supported"] = json!(true);
        assert!(protocol(&init).is_none());
        assert!(protocol(&initialize(name, too_old)).is_none());
    }
    for init in [
        initialize(CODEX, "2.4.0-rc.1"),
        initialize("Junie", "26.9.22"),
        json!({"_meta": {"steering": {"supported": true}}}),
        json!({"agentCapabilities": {"_meta": {"amp-acp/steering": {"method": "_amp/session/steer", "mode": "next-turn"}}}}),
        json!({"agentCapabilities": {"_meta": {"factory": {"promptWhileRunning": true}}}}),
        json!({"agentCapabilities": {"_meta": {"kiro": {"extensionMethods": ["_session/steer/clear"]}}}}),
    ] {
        assert!(protocol(&init).is_none(), "{init}");
    }
}

#[tokio::test]
async fn only_the_current_turn_can_receive_input() {
    let (client, agent) = pair();
    let init = initialize(CLAUDE, "0.100.0");
    let old = activate(&init, "claude", "race", "old", client.clone());
    let current = activate(&init, "claude", "race", "new", client);
    drop(old);
    let message = Message::user("adjust the plan");
    assert!(!steer("other", "race", &message).await.unwrap());
    assert!(!steer("claude", "other", &message).await.unwrap());
    let (result, ()) = tokio::join!(steer("claude", "race", &message), async {
        let request = receive(&agent).await;
        assert_eq!(request.method, "_session/steering");
        assert_eq!(
            request.params,
            json!({
                "sessionId": "new", "prompt": [{"type": "text", "text": "adjust the plan"}],
                "_meta": {"steering": {"idleBehavior": "promptRequired"}}
            })
        );
        drop(current);
        agent.respond(request.id.unwrap(), json!({"outcome": "injected"}));
    });
    assert!(result.unwrap());
    assert!(!steer("claude", "race", &message).await.unwrap());
}

#[tokio::test]
async fn an_idle_reply_returns_the_message_to_the_local_queue() {
    let (client, agent) = pair();
    let guard = activate(&initialize(CODEX, "2.4.0"), "codex", "idle", "remote", client);
    let message = Message::user("use a mock");
    let (result, ()) = tokio::join!(steer("codex", "idle", &message), async {
        let request = receive(&agent).await;
        drop(guard);
        agent.respond(request.id.unwrap(), json!({"outcome": "promptRequired", "reason": "noRunningTurn"}));
    });
    assert!(!result.unwrap());
}

#[tokio::test]
async fn concurrent_steers_keep_their_own_acknowledgements() {
    let (client, agent) = pair();
    let _guard = activate(&initialize(CODEX, "2.4.0"), "codex", "concurrent", "remote", client);
    let (first, second) = (Message::user("one"), Message::user("two"));
    let (accepted, queued, ()) =
        tokio::join!(steer("codex", "concurrent", &first), steer("codex", "concurrent", &second), async {
            let requests = [receive(&agent).await, receive(&agent).await];
            for request in requests.into_iter().rev() {
                let reply = match request.params["prompt"][0]["text"].as_str() {
                    Some("one") => json!({"outcome": "injected"}),
                    Some("two") => json!({"outcome": "promptRequired", "reason": "noRunningTurn"}),
                    other => panic!("unexpected prompt: {other:?}"),
                };
                agent.respond(request.id.unwrap(), reply);
            }
        });
    assert!(accepted.unwrap());
    assert!(!queued.unwrap());
}

#[tokio::test]
async fn explicit_refusal_is_retryable_but_ambiguous_delivery_is_not() {
    let (client, agent) = pair();
    let _guard = activate(&initialize(CODEX, "2.10.0"), "codex", "errors", "remote", client);
    let message = Message::user("more");
    for (code, expected) in [(-32601, Some(false)), (-32603, None)] {
        let (result, ()) = tokio::join!(steer("codex", "errors", &message), async {
            let request = receive(&agent).await;
            agent.respond_error(request.id.unwrap(), code, "test error");
        });
        assert_eq!(result.ok(), expected);
    }
    for (outcome, expected) in [("failed", Some(false)), ("startedNewTurn", Some(true)), ("unknown", None)] {
        let (result, ()) = tokio::join!(steer("codex", "errors", &message), async {
            let request = receive(&agent).await;
            agent.respond(request.id.unwrap(), json!({"outcome": outcome}));
        });
        assert_eq!(result.ok(), expected);
    }
}

fn with_image() -> Message {
    let blocks =
        vec![ContentBlock::text("look"), ContentBlock::Image { data: "YQ==".into(), mime_type: "image/png".into() }];
    Message::User(UserMessage { content: UserContent::Blocks(blocks), timestamp: 0 })
}

#[test]
fn image_input_is_never_partially_sent() {
    let message = with_image();
    let mut init = initialize("Copilot", "1.0.125");
    assert!(protocol(&init).unwrap().request("r", &message).is_none());
    init["agentCapabilities"]["promptCapabilities"]["image"] = json!(true);
    let (_, params) = protocol(&init).unwrap().request("r", &message).unwrap();
    assert_eq!(
        params["prompt"],
        json!([
            {"type": "text", "text": "look"}, {"type": "image", "data": "YQ==", "mimeType": "image/png"}
        ])
    );
}

fn kiro_event(id: &str, kind: &str) -> Value {
    json!({"sessionId":"remote","update":{"sessionUpdate":"session_info_update","_meta":{"kiro":{"kind":kind,"messageId":id}}}})
}

#[tokio::test]
async fn kiro_only_records_injection_of_the_matching_message() {
    for clear in [true, false] {
        let (client, agent) = pair();
        let init = json!({"agentCapabilities": {"_meta": {"kiro": {"extensionMethods": ["_session/steer"]}}}});
        let guard = activate(&init, "kiro", "clear", "remote", client).unwrap();
        let message = Message::user("try red");
        let (result, ()) = tokio::join!(super::steer("kiro", "clear", &message, || panic!("not delivered")), async {
            let request = receive(&agent).await;
            agent.respond(request.id.unwrap(), json!({"queued":true,"messageId":"a"}));
            guard.observe(&kiro_event("b", "steering_injected"));
            if clear {
                guard.observe(&kiro_event("a", "steering_cleared"));
            }
            guard.finish().await;
        });
        assert!(result.unwrap_err().contains(if clear { "cleared" } else { "confirm" }));
    }
}

#[tokio::test]
async fn kiro_queues_text_only_on_the_advertised_method() {
    let (client, agent) = pair();
    let init = json!({"agentCapabilities": {"_meta": {"kiro": {"extensionMethods": ["_session/steer"]}}}});
    let guard = activate(&init, "kiro", "active", "remote", client).unwrap();
    for message in [with_image(), Message::user("/acp:compact"), Message::user("read @notes.md")] {
        assert!(!steer("kiro", "active", &message).await.unwrap());
    }
    let message = Message::user("try the other one");
    let (result, ()) = tokio::join!(steer("kiro", "active", &message), async {
        let request = receive(&agent).await;
        assert_eq!(request.method, "_session/steer");
        assert_eq!(request.params, json!({"sessionId": "remote", "message": "try the other one"}));
        guard.observe(&kiro_event("steer-2", "steering_injected"));
        agent.respond(request.id.unwrap(), json!({"queued": true, "messageId": "steer-2"}));
    });
    assert!(result.unwrap());
}
