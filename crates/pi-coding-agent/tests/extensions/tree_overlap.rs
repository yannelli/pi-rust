//! Concurrent prompts and session tree navigation.

use std::sync::Arc;

use pi_ai::providers::faux::FauxResponse;
use pi_coding_agent::agent_session::{
    AgentSession, NavigateTreeOptions, PromptDisposition, PromptOptions, StreamingBehavior,
};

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

/// Return the session and the entry ID of its first answer.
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
async fn navigation_blocks_prompts_until_the_new_context_is_ready() {
    let (h, target) = two_turns(HOOKS, 3).await;
    let session: Arc<AgentSession> = h.session.clone();
    let navigation = tokio::spawn(async move { session.navigate_tree(&target, NavigateTreeOptions::default()).await });
    eventually(|| h.ui.calls().iter().any(|call| call.contains("tree waits"))).await;
    let error = h.session.prompt("during navigation", Vec::new()).await.unwrap_err().to_string();
    assert!(error.contains("compaction is in progress"), "{error}");
    assert!(!navigation.await.unwrap().unwrap().cancelled);
    eventually(|| h.session.messages().len() >= 5 && h.session.is_idle()).await;
    assert_eq!(user_texts(&h.session), ["first", "continue here"]);
    assert_eq!(h.errors(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn pending_input_handlers_block_tree_navigation() {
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

const HELD_INPUTS: &str = r#"export default function (pi) {
	let release;
	let held = 0;
	const released = new Promise((resolve) => { release = resolve; });
	let resume;
	const resumed = new Promise((resolve) => { resume = resolve; });
	pi.on("input", (event) => {
		if (event.text === "resume") {
			resume();
			return { action: "handled" };
		}
		if (++held === 2) release();
		return released.then(() => undefined);
	});
	pi.on("before_agent_start", () => resumed.then(() => undefined));
}
"#;

#[tokio::test(flavor = "multi_thread")]
async fn prompts_released_together_share_one_run() {
    for behavior in [Some(StreamingBehavior::FollowUp), None] {
        let h = harness(Setup {
            files: vec![("held.ts", HELD_INPUTS.into())],
            load: vec!["held.ts"],
            responses: vec![FauxResponse::text("one"), FauxResponse::text("two")],
            ..Setup::default()
        })
        .await;
        let prompts = ["a", "b"].map(|text| {
            let session = h.session.clone();
            let options = PromptOptions { streaming_behavior: behavior, ..PromptOptions::default() };
            tokio::spawn(async move { session.prompt_with(text, options).await })
        });
        let [mut first, mut second] = prompts;
        // The run waits in `before_agent_start` until the other prompt has its answer, so it
        // cannot end before that prompt reaches it.
        let (answered, starter) = tokio::select! {
            result = &mut first => (result.unwrap(), second),
            result = &mut second => (result.unwrap(), first),
        };
        let resume = h.session.prompt("resume", Vec::new()).await.unwrap();
        assert!(matches!(resume, PromptDisposition::Handled), "{resume:?}");
        let results = [answered, starter.await.unwrap()];
        let started = results.iter().filter(|result| matches!(result, Ok(PromptDisposition::Started))).count();
        assert_eq!(started, 1, "{results:?}");
        assert_eq!(h.events_of("agent_start").len(), 1);
        match behavior {
            Some(_) => {
                assert!(results.iter().any(|result| matches!(result, Ok(PromptDisposition::Queued))), "{results:?}");
                assert_eq!(user_texts(&h.session).len(), 2);
            }
            None => {
                let error = results.iter().find_map(|result| result.as_ref().err()).unwrap().to_string();
                assert!(error.starts_with("Agent is already processing."), "{error}");
                assert_eq!(user_texts(&h.session).len(), 1);
            }
        }
        assert!(h.session.is_idle());
    }
}
