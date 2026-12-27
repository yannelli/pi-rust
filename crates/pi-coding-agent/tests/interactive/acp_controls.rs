//! ACP agent controls on the virtual terminal before the first prompt: on-demand discovery, `/model`,
//! `/acp mode`, and `/thinking`, against the local fake agent with numeric effort values.

#[path = "../../../pi-ai/tests/support/fake_acp_agent.rs"]
mod fake_agent;
#[path = "acp_sessions.rs"]
mod sessions;
#[path = "acp_controls_support.rs"]
mod support;

use pi_ai::ThinkingLevel;
use support::{AGENT_ENV, choose, has_reply, remote_value, serialize, shut_down, start_acp, wait_discovered};

use crate::harness::{Ui, local};

/// The agent process: this binary started with `AGENT_ENV` set runs only this test.
#[test]
fn fake_acp_agent_process() {
    if std::env::var_os(AGENT_ENV).is_some() {
        fake_agent::main();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acp_can_only_call_opted_in_pi_tools() {
    local(async {
        let _serial = serialize().await;
        let ui = start_acp(None).await;
        ui.submit("proxy-call").await;
        ui.wait_for("no proxy").await;
        shut_down(&ui).await;

        let ui = support::start_with_read("numeric", None).await;
        std::fs::write(ui.cwd().join("sample.txt"), "delegated read").unwrap();
        ui.submit("proxy-call").await;
        ui.wait_until("the delegated reply", has_reply).await;
        let messages = ui.session().messages();
        let Some(pi_ai::Message::Assistant(reply)) = messages.last() else { panic!("missing reply") };
        let text: String = reply.content.iter().filter_map(pi_ai::ContentBlock::as_text).collect();
        assert!(text.contains("proxy-tools=pi_read proxy-result=delegated read"), "{text}");
        shut_down(&ui).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acp_steering_is_saved_once_before_the_reply() {
    local(async {
        let _serial = serialize().await;
        let ui = support::start_with_steering().await;
        ui.submit("start").await;
        ui.wait_for("Ready for steering").await;
        ui.submit("use blue").await;
        ui.wait_until("the steering acknowledgement", |ui| has_reply(ui) && !ui.session().is_streaming()).await;

        let messages = ui.session().messages();
        let users: Vec<_> = messages
            .iter()
            .filter_map(|msg| match msg {
                pi_ai::Message::User(user) => Some(user.content.text()),
                _ => None,
            })
            .collect();
        assert_eq!(users, ["start", "use blue"]);
        assert!(matches!(messages.last(), Some(pi_ai::Message::Assistant(_))));
        assert!(ui.session().steering_messages().is_empty());
        ui.submit("continue").await;
        ui.wait_for("turn=2").await;
        assert!(ui.history().contains("Hello [text]"), "steering was resent as context");
        shut_down(&ui).await;
    })
    .await;
}

async fn wait_thinking_levels(ui: &Ui) {
    let levels = [ThinkingLevel::Low, ThinkingLevel::Medium, ThinkingLevel::High];
    ui.wait_until("the agent thinking levels", |ui| ui.session().available_thinking_levels() == levels).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn model_discovers_the_agent_models_on_demand_before_a_prompt() {
    local(async {
        let _serial = serialize().await;
        let ui = start_acp(None).await;
        assert!(!has_reply(&ui), "discovery sends no prompt");
        assert!(remote_value(&ui, "permission").is_none());
        ui.submit("/model").await;
        wait_discovered(&ui).await;
        ui.wait_until("the agent models in /model", |ui| {
            let screen = ui.screen();
            screen.contains("fast") && screen.contains("smart")
        })
        .await;
        eprintln!("ACP model picker:\n{}", ui.screen());
        ui.send("\x1b").await;
        assert!(!has_reply(&ui), "listing models sends no prompt");
        shut_down(&ui).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acp_mode_sets_the_exact_permission_before_a_prompt_that_reuses_the_session() {
    local(async {
        let _serial = serialize().await;
        let ui = start_acp(None).await;
        ui.submit("/acp mode").await;
        ui.wait_for("Permissions").await;
        choose(&ui, "Permissions").await;
        ui.wait_for("Auto").await;
        choose(&ui, "Auto").await;
        ui.wait_for("Permissions: Auto").await;
        assert_eq!(remote_value(&ui, "permission").as_deref(), Some("auto"));
        assert!(!has_reply(&ui), "/acp mode sends no prompt");

        ui.submit("hello").await;
        ui.wait_for("news=1").await;
        let history = ui.history();
        assert!(history.contains("mode=auto") && history.contains("turn=1"), "{history}");
        ui.wait_until("the turn to end", |ui| !ui.session().is_streaming()).await;
        shut_down(&ui).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_permission_dialog_can_approve_this_and_later_requests_until_turned_off() {
    local(async {
        let _serial = serialize().await;
        let ui = start_acp(None).await;
        let file = ui.cwd().join("a.txt");
        std::fs::write(&file, "old").unwrap();
        ui.submit("tools").await;
        let choice = "Auto-approve for this session";
        ui.wait_for(choice).await;
        eprintln!("ACP permission dialog:\n{}", ui.screen());
        ui.terminal.borrow_mut().resize(40, 26);
        ui.wait_until("the narrow permission dialog", |ui| ui.screen().contains(choice)).await;
        eprintln!("Narrow ACP permission dialog:\n{}", ui.screen());
        choose(&ui, choice).await;
        ui.terminal.borrow_mut().resize(100, 30);
        ui.wait_for("Auto-approve on for controls-acp").await;
        ui.wait_until("the first edit", |ui| !ui.session().is_streaming()).await;
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new\n");

        std::fs::write(&file, "second").unwrap();
        ui.submit("tools").await;
        ui.wait_for("turn=2").await;
        ui.wait_until("the automatic edit", |ui| !ui.session().is_streaming()).await;
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new\n");

        ui.submit("/acp auto-approve off").await;
        ui.wait_for("Auto-approve off for controls-acp").await;
        std::fs::write(&file, "third").unwrap();
        ui.submit("tools").await;
        ui.wait_until("the next permission dialog", |ui| ui.screen().contains(choice)).await;
        choose(&ui, "Reject").await;
        ui.wait_until("the rejected edit", |ui| !ui.session().is_streaming()).await;
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "third");
        shut_down(&ui).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acp_auto_approve_works_before_the_first_turn_without_changing_agent_mode() {
    local(async {
        let _serial = serialize().await;
        let ui = start_acp(None).await;
        assert!(remote_value(&ui, "permission").is_none());
        ui.submit("/acp auto-approve status").await;
        ui.wait_for("Auto-approve off for controls-acp").await;
        ui.submit("/acp auto-approve on").await;
        ui.wait_for("Auto-approve on for controls-acp").await;
        assert!(!has_reply(&ui));
        assert!(remote_value(&ui, "permission").is_none());
        ui.submit("tools").await;
        ui.wait_for("outside-rejected=true").await;
        ui.wait_until("the automatic edit", |ui| !ui.session().is_streaming()).await;
        assert_eq!(std::fs::read_to_string(ui.cwd().join("a.txt")).unwrap(), "new\n");
        shut_down(&ui).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn thinking_high_sets_effort_three_before_a_prompt_and_the_selector_keeps_it() {
    local(async {
        let _serial = serialize().await;
        let ui = start_acp(None).await;
        ui.submit("/thinking").await;
        ui.wait_for("✓ medium").await;
        wait_thinking_levels(&ui).await;
        assert_eq!(ui.session().thinking_level(), ThinkingLevel::Medium, "the agent starts at effort 2");
        ui.send("\x1b").await;
        ui.submit("/thinking high").await;
        // The first Enter accepts the argument completion; the second submits the command.
        ui.send("\r").await;
        ui.wait_for("Thinking level: high").await;
        assert_eq!(ui.session().thinking_level(), ThinkingLevel::High);
        assert_eq!(remote_value(&ui, "effortLevel").as_deref(), Some("3"));
        assert!(!has_reply(&ui), "/thinking sends no prompt");

        ui.submit("/thinking").await;
        ui.wait_for("✓ high").await;
        eprintln!("ACP thinking picker:\n{}", ui.screen());
        ui.send("\x1b").await;
        assert_eq!(ui.session().thinking_level(), ThinkingLevel::High, "reopening the selector keeps the level");
        assert_eq!(remote_value(&ui, "effortLevel").as_deref(), Some("3"));

        ui.submit("hello").await;
        ui.wait_for("news=1").await;
        assert!(ui.history().contains("effort=3"), "{}", ui.history());
        ui.wait_until("the turn to end", |ui| !ui.session().is_streaming()).await;
        shut_down(&ui).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn thinking_shortcut_sets_the_agent_level_before_saving_it() {
    local(async {
        let _serial = serialize().await;
        let ui = start_acp(None).await;
        ui.send("\x1b[Z").await;
        ui.wait_until("the next thinking level", |ui| ui.session().thinking_level() == ThinkingLevel::High).await;
        assert_eq!(remote_value(&ui, "effortLevel").as_deref(), Some("3"), "the shortcut must set the agent first");
        assert_eq!(ui.session().settings().default_thinking_level(), Some(ThinkingLevel::High));
        assert!(!has_reply(&ui), "the shortcut sends no prompt");
        ui.submit("/thinking").await;
        ui.wait_for("✓ high").await;
        ui.send("\x1b").await;
        shut_down(&ui).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unsupported_thinking_level_changes_nothing() {
    local(async {
        let _serial = serialize().await;
        let ui = start_acp(None).await;
        ui.submit("/thinking").await;
        ui.wait_for("✓ medium").await;
        ui.send("\x1b").await;
        let (level, default) = (ui.session().thinking_level(), ui.session().settings().default_thinking_level());
        ui.submit("/thinking xhigh").await;
        ui.wait_for("Unknown thinking level \"xhigh\"").await;
        assert_eq!(ui.session().thinking_level(), level);
        assert_eq!(ui.session().settings().default_thinking_level(), default);
        assert_eq!(remote_value(&ui, "effortLevel").as_deref(), Some("2"));
        assert!(!has_reply(&ui));
        shut_down(&ui).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_that_cannot_start_shows_one_error_per_command_and_changes_nothing() {
    local(async {
        let _serial = serialize().await;
        let ui = start_acp(Some("/nonexistent/pi-fake-acp-agent")).await;
        let error = "Error: Cannot start Control test";

        let count = |ui: &Ui| ui.history().matches(error).count();
        assert_eq!(count(&ui), 0);
        let level = ui.session().thinking_level();
        ui.submit("/thinking high").await;
        ui.wait_until("the error of /thinking", |ui| count(ui) == 1).await;
        ui.submit("/acp mode").await;
        ui.wait_until("the error of /acp mode", |ui| count(ui) == 2).await;
        assert_eq!(ui.session().thinking_level(), level);
        assert!(!ui.history().contains("Thinking level: high"), "{}", ui.history());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resume_skips_the_unused_agent_session() {
    local(async {
        let _serial = serialize().await;
        let ui = start_acp(None).await;
        let original = ui.session().session_id();
        ui.submit("first question").await;
        ui.wait_for("news=1").await;
        wait_thinking_levels(&ui).await;
        ui.wait_until("the first turn", |ui| !ui.session().is_streaming()).await;
        ui.submit("/new").await;
        ui.wait_for("New session started").await;
        assert_ne!(ui.session().session_id(), original);
        ui.submit("/resume").await;
        ui.wait_until("the saved conversation", |ui| ui.screen().contains("first question")).await;
        ui.send("\r").await;
        ui.wait_until("the resumed agent", |ui| {
            ui.session().session_id() == original && remote_value(ui, "effortLevel").is_some()
        })
        .await;
        let state = pi_coding_agent::acp_client::host::read_state(&ui.agent_dir);
        assert_eq!(state.sessions.len(), 1, "the empty pi session created no conversation");
        ui.submit("second question").await;
        ui.wait_for("news=0").await;
        shut_down(&ui).await;
    })
    .await;
}
