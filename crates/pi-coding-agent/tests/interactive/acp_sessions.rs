//! ACP session lifecycle through the interactive client and an offline stdio agent.
use pi_ai::providers::acp;
use pi_ai::{Message, ThinkingLevel};
use pi_coding_agent::acp_client::host;
use pi_coding_agent::agent_session::NavigateTreeOptions;
use serde_json::Value;

use super::support::{PROVIDER, remote_value, serialize, shut_down, start_variant, start_with_read};
use crate::harness::{Ui, local};

const EXTENSION: &str = r#"export default function (pi) {
    pi.on('before_agent_start', event => ({
        systemPrompt: event.systemPrompt + '\nRule for ' + event.prompt,
        message: { customType: 'note', content: 'extension note', display: false }
    }));
}"#;

fn requests(ui: &Ui, method: &str) -> Vec<Value> {
    std::fs::read_to_string(ui.cwd().join("acp.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|request| request["method"] == method)
        .map(|request| request["params"].clone())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn model_switch_before_a_prompt_preserves_default_levels_and_sends_wire_ids() {
    local(async {
        let _serial = serialize().await;
        let ui = start_variant("per-model", "append", None).await;
        ui.submit("/model controls-acp/smart").await;
        ui.wait_until("smart's thinking levels", |ui| {
            ui.session().available_thinking_levels() == [ThinkingLevel::Off, ThinkingLevel::Xhigh]
        })
        .await;
        let model = |id: &str| ui.session().model_runtime().get_model(PROVIDER, id).unwrap();
        assert_eq!(model("default").thinking_level_map, model("fast").thinking_level_map);
        assert_eq!(
            pi_ai::simple_options::supported_thinking_levels(&model("fast")),
            [ThinkingLevel::Low, ThinkingLevel::High]
        );
        for (level, wire) in [("xhigh", "extra_high"), ("off", "none")] {
            ui.submit(&format!("/thinking {level}")).await;
            ui.send("\r").await;
            ui.wait_for(&format!("Thinking level: {level}")).await;
            assert_eq!(remote_value(&ui, "effort").as_deref(), Some(wire));
        }
        // The default alias leaves the agent's current selection alone.
        ui.submit("/model controls-acp/default").await;
        ui.send("\r").await;
        ui.wait_until("the agent default on smart", |ui| {
            ui.session().model().is_some_and(|m| m.id == acp::DEFAULT_MODEL)
                && ui.session().available_thinking_levels() == [ThinkingLevel::Off, ThinkingLevel::Xhigh]
        })
        .await;
        assert_eq!(remote_value(&ui, "model").as_deref(), Some("smart"));
        assert!(ui.session().messages().is_empty());
        shut_down(&ui).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acp_turn_rules_do_not_restart_the_agent_or_expose_pi_instructions() {
    local(async {
        let _serial = serialize().await;
        for mode in ["append", "override", "off"] {
            let ui = start_variant("lifecycle", mode, Some(EXTENSION)).await;
            for input in ["one", "two", "two"] {
                ui.session().prompt(input, vec![]).await.unwrap();
            }
            assert_eq!(requests(&ui, "initialize").len(), 1);
            let setup = requests(&ui, "session/new");
            assert_eq!(setup.len(), 1);
            if mode == "off" {
                assert!(setup[0].get("systemPrompt").is_none());
            } else {
                assert_eq!(setup[0]["systemPrompt"]["mode"], mode);
                assert_eq!(setup[0]["systemPrompt"]["content"][0]["text"], "Stable instructions");
            }
            let prompts = requests(&ui, "session/prompt");
            assert_eq!(prompts.len(), 3);
            for (prompt, input) in prompts.iter().zip(["one", "two", "two"]) {
                let body = prompt["prompt"].to_string();
                assert_eq!(body.contains(&format!("Rule for {input}")), mode != "off", "{body}");
                assert!(!body.contains("<tools>") && !body.contains("<cwd>"), "{body}");
                let blocks = prompt["prompt"].as_array().unwrap();
                assert_eq!(blocks[blocks.len() - 2]["text"], input, "{body}");
                assert_eq!(blocks.last().unwrap()["text"], "extension note", "{body}");
            }
            shut_down(&ui).await;
        }
    })
    .await;
}

const TOOL_POLICY: &str = r#"export default function (pi) {
    pi.registerTool({ name: 'policy', label: 'Policy', description: 'Policy', parameters: { type: 'object' },
        execute: async () => ({ content: [] }) });
    pi.on('before_agent_start', event => {
        const options = event.systemPromptOptions;
        options.sections.seen = 'Tools: ' + options.selectedTools.join(',') + '.';
        if (options.selectedTools.includes('policy')) options.sections.policy = 'Policy guidance';
        if (event.prompt === 'drop') options.selectedTools = [];
        return { systemPrompt: event.systemPrompt + '\nForced rule' };
    });
}"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acp_before_agent_start_selects_only_the_exposed_pi_tools() {
    local(async {
        let _serial = serialize().await;
        let ui = start_with_read("lifecycle", Some(TOOL_POLICY)).await;
        let before = ui.session().active_tool_names();
        assert!(before.iter().any(|name| name == "policy") && before.iter().any(|name| name == "bash"), "{before:?}");
        for input in ["keep", "drop"] {
            ui.session().prompt(input, vec![]).await.unwrap();
            let body = requests(&ui, "session/prompt").pop().unwrap()["prompt"].to_string();
            assert!(body.contains("Tools: read.") && body.contains("Forced rule"), "{body}");
            assert!(!body.contains("Policy guidance") && !body.contains("<tools>"), "{body}");
            let kept: Vec<_> = before.iter().filter(|name| input == "keep" || *name != "read").cloned().collect();
            assert_eq!(ui.session().active_tool_names(), kept, "{input}");
        }
        shut_down(&ui).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acp_status_opens_one_session_without_a_prompt() {
    local(async {
        let _serial = serialize().await;
        let ui = start_variant("lifecycle", "append", None).await;
        ui.submit("/acp auto-approve status").await;
        ui.wait_for("Auto-approve off").await;
        assert!(!ui.cwd().join("acp.jsonl").exists(), "a local setting should not start an agent");
        ui.submit("/acp status").await;
        ui.wait_until("agent status", |ui| {
            ui.history().contains("Control test") && remote_value(ui, "model").is_some()
        })
        .await;
        ui.submit("/acp context").await;
        ui.wait_for("The active agent does not offer this action.").await;
        ui.submit("/context").await;
        ui.wait_for("Context Usage").await;
        assert_eq!(requests(&ui, "initialize").len(), 1);
        assert_eq!(requests(&ui, "session/new").len(), 1);
        assert!(requests(&ui, "session/prompt").is_empty());
        shut_down(&ui).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acp_clone_keeps_the_local_branch_on_remote_failure() {
    local(async {
        let _serial = serialize().await;
        for fail in [false, true] {
            let ui = start_variant("lifecycle", "append", Some(EXTENSION)).await;
            ui.session().prompt("before clone", vec![]).await.unwrap();
            let parent = ui.session().session_id();
            if fail {
                std::fs::write(ui.cwd().join("reject-fork"), "").unwrap();
            }
            ui.submit("/clone").await;
            ui.wait_for("Cloned to new session").await;
            assert_ne!(ui.session().session_id(), parent);
            ui.session().prompt("after clone", vec![]).await.unwrap();
            assert_eq!(requests(&ui, "session/fork").len(), 1);
            let prompts = requests(&ui, "session/prompt");
            let blocks = prompts.last().unwrap();
            let body = blocks["prompt"].to_string();
            let inputs = blocks["prompt"].as_array().unwrap();
            assert_eq!(inputs[inputs.len() - 2]["text"], "after clone", "{body}");
            assert_eq!(inputs.last().unwrap()["text"], "extension note", "{body}");
            assert_eq!(body.contains("before clone"), fail, "{body}");
            assert_eq!(blocks["sessionId"] == "child", !fail);
            assert_eq!(std::fs::read_dir(ui.agent_dir.join("sessions")).unwrap().count(), 2);
            shut_down(&ui).await;
        }
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acp_tree_resumes_the_selected_remote_message() {
    local(async {
        let _serial = serialize().await;
        let ui = start_variant("lifecycle", "append", None).await;
        let session = ui.session();
        session.prompt("first", vec![]).await.unwrap();
        let point = session.session_manager().leaf_id().unwrap().to_string();
        session.prompt("abandoned", vec![]).await.unwrap();
        session.navigate_tree(&point, NavigateTreeOptions::default()).await.unwrap();
        let fork = requests(&ui, "session/fork");
        assert_eq!(fork[0]["_meta"]["jetbrains"]["air"]["fork"]["messageId"], "reply-1");
        session.prompt("next", vec![]).await.unwrap();
        let prompts = requests(&ui, "session/prompt");
        assert_eq!(prompts[2]["sessionId"], "child");
        assert!(!prompts[2].to_string().contains("abandoned"));
        shut_down(&ui).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acp_import_rejects_a_second_link_before_loading_history() {
    local(async {
        let _serial = serialize().await;
        let ui = start_variant("lifecycle", "append", None).await;
        for expected in ["Agent session loaded", "linked to a pi session"] {
            ui.submit("/acp sessions").await;
            // After the first import the footer also contains the session title.
            ui.wait_until("session picker", |ui| ui.screen().contains("→ 1. Older session")).await;
            ui.send("\r").await;
            ui.wait_for(expected).await;
        }
        assert!(requests(&ui, "session/new").is_empty(), "history browsing should not create a session");
        let state = host::read_state(&ui.agent_dir);
        assert_eq!(state.sessions.values().filter(|id| *id == "older").count(), 1);
        assert_eq!(requests(&ui, "session/load").len(), 1);
        shut_down(&ui).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acp_cleared_steering_returns_to_the_editor_without_delivery() {
    local(async {
        let _serial = serialize().await;
        let ui = start_variant("steering-clear", "append", None).await;
        ui.submit("start").await;
        ui.wait_for("Ready for steering").await;
        let pi = ui.session().session_id();
        assert!(acp::command_available(PROVIDER, &pi, "compact").unwrap_err().contains("Wait"));
        ui.submit("use blue").await;
        ui.wait_for("cleared the queued message").await;
        ui.wait_until("restored input", |ui| !ui.session().is_streaming() && ui.screen().contains("use blue")).await;
        assert!(
            !ui.session().messages().iter().any(|m| matches!(m, Message::User(u) if u.content.text() == "use blue"))
        );
        assert!(ui.session().steering_messages().is_empty());
        assert!(!acp::command_available(PROVIDER, &pi, "compact").unwrap());
        shut_down(&ui).await;
        assert!(acp::command_available(PROVIDER, &pi, "status").unwrap_err().contains("No ACP session"));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acp_cleared_steering_keeps_the_custom_editor_draft() {
    const EDITOR: &str = r#"import { CustomEditor } from "@earendil-works/pi-coding-agent";
        export default function (pi) {
            pi.on("session_start", (_, ctx) => ctx.ui.setEditorComponent((...args) => new class extends CustomEditor {
                render(width) { return ["Draft: " + JSON.stringify(this.getExpandedText()), ...super.render(width)]; }
            }(...args)));
        }"#;
    local(async {
        let _serial = serialize().await;
        let ui = start_variant("steering-clear", "append", Some(EDITOR)).await;
        ui.wait_for("Draft: \"\"").await;
        ui.submit("start").await;
        ui.wait_for("Ready for steering").await;
        ui.send("use blue").await;
        ui.terminal.borrow().send_input("\r");
        let draft = format!("{}next draft", "x\n".repeat(11));
        ui.terminal.borrow().send_input(&format!("\x1b[200~{draft}\x1b[201~"));
        ui.wait_for("cleared the queued message").await;
        let expected = format!("Draft: {}", serde_json::json!(format!("use blue\n\n{draft}")));
        ui.wait_until("restored draft", |ui| ui.screen().contains(&expected)).await;
        shut_down(&ui).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acp_injected_steering_runs_both_extension_hooks_once() {
    const HOOKS: &str = r#"export default function (pi) {
        let starts = 0, ends = 0;
        pi.on('message_start', ({message}) => { if (message.role === 'user') starts++; });
        pi.on('message_end', ({message}) => {
            if (message.role === 'user' && ++ends > 1) {
                return {message: {...message, content: 'hook counts ' + starts + ':' + ends}};
            }
        });
    }"#;
    local(async {
        let _serial = serialize().await;
        let ui = start_variant("steering", "append", Some(HOOKS)).await;
        ui.submit("start").await;
        ui.wait_for("Ready for steering").await;
        ui.submit("use blue").await;
        ui.wait_until("delivery", |ui| !ui.session().is_streaming()).await;
        let contents = std::fs::read_to_string(ui.session().session_file().unwrap()).unwrap();
        assert_eq!(contents.matches("hook counts 2:2").count(), 1, "{contents}");
        shut_down(&ui).await;
    })
    .await;
}
