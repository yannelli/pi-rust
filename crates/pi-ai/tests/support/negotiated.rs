//! Newer ACP controls. Never starts a provider or accesses a real account.
use super::{Agent, chunk, send, update};
use serde_json::{Value, json};
impl Agent {
    pub(super) fn steering_turn(&mut self, prompt: Value) {
        self.turns += 1;
        chunk("agent_message_chunk", "Ready for steering");
        let steer: Value = serde_json::from_str(&self.lines.next().unwrap().unwrap()).unwrap();
        assert_eq!(steer["method"], "_session/steer");
        assert_eq!(steer["params"], json!({"sessionId":"s1", "message":"use blue"}));
        let kind = if self.variant == "steering-clear" { "steering_cleared" } else { "steering_injected" };
        update(json!({"sessionUpdate":"session_info_update","_meta":{"kiro":{"kind":kind,"messageId":"steer-1"}}}));
        send(&json!({"jsonrpc":"2.0","id":prompt,"result":{"stopReason":"end_turn"}}));
        send(&json!({"jsonrpc":"2.0","id":steer["id"],"result":{"queued":true,"messageId":"steer-1"}}));
    }

    pub(super) fn negotiated(&mut self, method: &str, params: &Value) -> Option<Value> {
        Some(match method {
            "initialize" => {
                let caps = &params["clientCapabilities"];
                assert!(caps["session"]["configOptions"]["boolean"].is_object());
                assert!(caps["session"]["compaction"].is_object() && caps["plan"].is_object());
                assert!(caps["session"]["notices"].is_object() && caps["subagents"].is_object());
                json!({"protocolVersion":1,"agentCapabilities":{
                    "loadSession":true,"auth":{"status":{},"logout":{}},
                    "_meta":{"kiro":{"extensionMethods":["_kiro/session/context","_kiro/session/compact"]}},
                    "sessionCapabilities":{"systemPrompt":{},"additionalDirectories":{},"list":{},"fork":{},"title":{},"delete":{},"options":{},"close":{},"resume":{}}}})
            }
            "authenticate" => {
                let shell = self.call("_kiro/terminal/shell_type", json!({}));
                assert!(shell["shellType"].is_string());
                let denied = self.call("fs/write_text_file", json!({"path":"unauthorized"}));
                assert!(denied["error"].is_object());
                self.mode = "authenticated".into();
                json!({})
            }
            "session/new" if self.mode == "authenticated" => {
                assert!(params.get("systemPrompt").is_none());
                assert_eq!(params["mcpServers"], json!([]));
                self.session()
            }
            "auth/status" => json!({"state":"authenticated","accounts":[{"label":"Test","active":true}]}),
            "logout" | "session/delete" => json!({}),
            "session/close" => {
                std::fs::write("closed", params["sessionId"].as_str().unwrap()).unwrap();
                json!({})
            }
            "session/list" => {
                json!({"sessions":[{"sessionId":"s1","cwd":params["cwd"],"title":"One"},{"sessionId":"other","cwd":"another/folder"}]})
            }
            "session/options" => {
                assert!(params.get("mcpServers").is_none());
                self.session()
            }
            "session/load" => {
                if params["sessionId"] == "load-only" {
                    assert_eq!(params["configOptions"], json!([{"configId":"model","value":"smart"}]));
                }
                std::fs::write("method", method).unwrap();
                update(json!({"sessionUpdate":"notice","severity":"info","title":"old notice"}));
                chunk("user_message_chunk", "earlier");
                chunk("agent_message_chunk", "replayed");
                self.session()
            }
            "session/fork" => json!({"sessionId":"branch"}),
            "session/new" | "session/resume" => {
                if method == "session/resume" {
                    assert!(params.get("configOptions").is_none());
                }
                assert_eq!(params["systemPrompt"]["mode"], "append");
                assert_eq!(params["systemPrompt"]["content"][0]["text"], "Only instructions");
                assert_eq!(params["_meta"]["kiro"]["modeId"], "spec");
                assert_eq!(params["additionalDirectories"].as_array().unwrap().len(), 1);
                let shell = self.call("_kiro/terminal/shell_type", json!({"sessionId":"s1"}));
                assert!(shell["shellType"].is_string());
                update(
                    json!({"sessionUpdate":"session_info_update","_meta":{"kiro":{"contextUsage":{"usagePercentage":30.25}}}}),
                );
                if method == "session/new" && !std::path::Path::new("stale").exists() {
                    assert_eq!(params["configOptions"][0], json!({"configId":"model","value":"smart"}));
                    self.model = "smart".into();
                }
                std::fs::write("method", method).unwrap();
                self.session()
            }
            "session/set_title" => json!({"title":params["title"]}),
            "_kiro/session/context" => json!({"used":42}),
            "_kiro/session/compact" => json!({}),
            _ => return None,
        })
    }
}
