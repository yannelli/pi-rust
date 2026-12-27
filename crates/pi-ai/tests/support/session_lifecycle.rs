//! Trace the session boundary from a real pi client, including native branch IDs.
use serde_json::{Value, json};
use std::io::Write;

use super::{Agent, send};

impl Agent {
    pub(super) fn lifecycle(&mut self, method: &str, id: &Value, params: &Value) -> bool {
        let mut log = std::fs::OpenOptions::new().create(true).append(true).open("acp.jsonl").unwrap();
        writeln!(log, "{}", json!({"method":method,"params":params,"pid":std::process::id()})).unwrap();
        let result = match method {
            "initialize" => json!({"protocolVersion":1,
            "agentInfo":{"name":"@agentclientprotocol/claude-agent-acp","version":"0.65.0"},
            "agentCapabilities":{"loadSession":true,"sessionCapabilities":{
                "systemPrompt":{"mode":{"override":{}}},"resume":{},"fork":{},"list":{}
            }}}),
            "session/new" => {
                let mut reply = self.session();
                reply["sessionId"] = json!(format!("new-{}", std::process::id()));
                reply
            }
            "session/list" => json!({"sessions":[{"sessionId":"older","cwd":params["cwd"],"title":"Older session"}]}),
            "session/fork" if std::path::Path::new("reject-fork").exists() => {
                send(&json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":"Remote fork failed"}}));
                return true;
            }
            "session/fork" => json!({"sessionId":"child"}),
            "session/load" | "session/resume" => {
                if method == "session/load" {
                    send_chunk(&params["sessionId"], "agent_message_chunk", "Historic answer", 0);
                }
                self.session()
            }
            "session/prompt" => {
                self.turns += 1;
                send_chunk(&params["sessionId"], "agent_message_chunk", "Local answer", self.turns);
                json!({"stopReason":"end_turn"})
            }
            _ => return false,
        };
        send(&json!({"jsonrpc":"2.0","id":id,"result":result}));
        true
    }
}

fn send_chunk(id: &Value, kind: &str, text: &str, index: u32) {
    send(&json!({"jsonrpc":"2.0","method":"session/update","params":{
        "sessionId":id,"update":{"sessionUpdate":kind,"messageId":format!("reply-{index}"),
        "content":{"type":"text","text":text}}
    }}));
}
