//! Prompts and tree navigation that would overlap, and two prompts at once (upstream
//! `9154-prompt-during-tree-navigation.test.ts`).

use std::sync::Arc;

use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::agent_session::{AgentSession, NavigateTreeOptions};

use crate::extensions::harness::{Harness, Setup, eventually, harness};

const HOOKS: &str = r#"const wait = () => new Promise((resolve) => setTimeout(resolve, 200));
export default function (pi) {
	pi.on("input", async (event, ctx) => {
		if (event.text !== "slow prompt") return;
		ctx.ui.notify("input waits");
		await wait();
	});
	pi.on("session_before_tree", async (_event, ctx) => {
		ctx.ui.notify("tree waits");
		await wait();
	});
	pi.on("session_tree", () => pi.sendUserMessage("continue here"));
}
"#;

fn user_texts(session: &AgentSession) -> Vec<String> {
    let messages = session.messages();
    messages
        .iter()
        .filter_map(|message| match message {
            pi_ai::Message::User(user) => Some(user.content.text()),
            _ => None,
        })
        .collect()
}

/// A session with two answered prompts, and the entry of the first answer.
async fn two_turns(extension: &str, answers: usize) -> (Harness, String) {
    let responses = (0..answers).map(|index| FauxResponse::text(format!("answer {index}"))).collect();
    let files = vec![("hooks.ts", extension.to_string())];
    let h = harness(Setup { files, load: vec!["hooks.ts"], responses, ..Setup::default() }).await;
    for text in ["first", "second"] {
        h.session.prompt(text, Vec::new()).await.unwrap();
    }
    let target = {
        let entries = h.entries();
        let answer = entries.iter().find(|entry| entry["message"]["role"] == "assistant").unwrap();
        answer["id"].as_str().unwrap().to_string()
    };
    (h, target)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_prompt_during_tree_navigation_is_rejected_until_the_context_is_installed() {
    let (h, target) = two_turns(HOOKS, 3).await;
    let session: Arc<AgentSession> = h.session.clone();
    let navigation = tokio::spawn(async move { session.navigate_tree(&target, NavigateTreeOptions::default()).await });
    eventually(|| h.ui.calls().iter().any(|call| call.contains("tree waits"))).await;
    let error = h.session.prompt("during navigation", Vec::new()).await.unwrap_err().to_string();
    assert!(error.contains("compaction is in progress"), "{error}");
    assert!(!navigation.await.unwrap().unwrap().cancelled);
    // The `session_tree` handler can prompt on the selected branch.
    eventually(|| h.session.messages().len() >= 5 && h.session.is_idle()).await;
    assert_eq!(user_texts(&h.session), ["first", "continue here"]);
    assert_eq!(h.errors(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn tree_navigation_is_rejected_while_a_prompt_waits_for_its_input_handlers() {
    let (h, target) = two_turns(HOOKS, 4).await;
    let session = h.session.clone();
    let prompt = tokio::spawn(async move { session.prompt("slow prompt", Vec::new()).await });
    eventually(|| h.ui.calls().iter().any(|call| call.contains("input waits"))).await;
    let error = h.session.navigate_tree(&target, NavigateTreeOptions::default()).await.unwrap_err().to_string();
    assert_eq!(error, "Wait for the current response to finish before navigating the session tree.");
    prompt.await.unwrap().unwrap();
    assert_eq!(user_texts(&h.session), ["first", "second", "slow prompt"]);
    assert!(!h.session.navigate_tree(&target, NavigateTreeOptions::default()).await.unwrap().cancelled);
}
