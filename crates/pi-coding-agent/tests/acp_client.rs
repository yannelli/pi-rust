//! pi as an ACP client end to end: a session whose model is the fake ACP agent of pi-ai, which
//! this test binary runs when started with [`AGENT_ENV`].

#[path = "../../pi-ai/tests/support/fake_acp_agent.rs"]
mod fake_agent;
#[path = "agent_session/mcp_fake.rs"]
#[allow(dead_code)]
mod mcp_fake;
#[path = "offline_guard/mod.rs"]
mod offline_guard;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pi_ai::auth::InMemoryCredentialStore;
use pi_ai::{ContentBlock, Message};
use pi_coding_agent::acp_client::host;
use pi_coding_agent::agent_session::{
    AgentSession, CreateAgentSessionOptions, CreateServicesOptions, ResourceOptions, UndoSkip, create_agent_session,
    create_agent_session_services,
};
use pi_coding_agent::session::SessionManager;
use pi_coding_agent::settings::SettingsManager;
use serde_json::json;

const AGENT_ENV: &str = "PI_TEST_FAKE_ACP_AGENT";
const TEST_NAME: &str = "fake_acp_agent_process";
/// The ACP host is global to the process, so sessions in this binary run one at a time.
static GLOBAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The fake agent, when this binary runs as one; a no-op test otherwise.
#[test]
fn fake_acp_agent_process() {
    if std::env::var_os(AGENT_ENV).is_some() {
        fake_agent::main();
    }
}

fn last_reply(session: &AgentSession) -> String {
    let messages = session.messages();
    let Some(Message::Assistant(reply)) = messages.iter().rev().find(|m| matches!(m, Message::Assistant(_))) else {
        panic!("no reply in {messages:?}");
    };
    assert!(reply.error_message.is_none(), "{:?}", reply.error_message);
    reply.content.iter().filter_map(ContentBlock::as_text).collect()
}

/// A session in `<root>/work` whose model is the fake ACP agent, with its agent dir in
/// `<root>/agent`. `configure` adjusts the options before the session starts.
async fn fake_agent_session(
    root: &Path,
    configure: impl FnOnce(&mut CreateAgentSessionOptions),
) -> (PathBuf, PathBuf, Arc<AgentSession>) {
    let (cwd, agent_dir) = (root.join("work"), root.join("agent"));
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::create_dir_all(&agent_dir).unwrap();
    let exe = std::env::current_exe().unwrap();
    let settings = Arc::new(SettingsManager::in_memory(json!({
        "defaultProvider": "fake-acp", "defaultModel": "default",
        "compaction": {"keepRecentTokens": 1},
        "acpAgents": [{"id": "fake", "name": "Fake agent", "command": exe,
            "args": ["--exact", TEST_NAME, "--nocapture", "--quiet", "--test-threads=1"], "env": {AGENT_ENV: "1"}}]})));
    let services = create_agent_session_services(CreateServicesOptions {
        settings: Some(settings),
        credentials: Some(Arc::new(InMemoryCredentialStore::default())),
        credential_env: Some(offline_guard::credential_free_env()),
        resources: ResourceOptions { home: Some(root.to_path_buf()), ..ResourceOptions::default() },
        ..CreateServicesOptions::new(&cwd, &agent_dir)
    })
    .await;
    let manager = SessionManager::in_memory(&cwd);
    let mut options = CreateAgentSessionOptions::new(services, manager);
    configure(&mut options);
    let session = create_agent_session(options).await.unwrap().session;
    (cwd, agent_dir, session)
}

#[tokio::test(flavor = "multi_thread")]
async fn acp_turns_undo_agent_edits_and_survive_compaction() {
    let _global = GLOBAL.lock().await;
    let root = tempfile::tempdir().unwrap();
    let work = root.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    for (name, text) in [("b.txt", "old b\n"), ("same.txt", "ABC\n"), ("gone.txt", "bye\n"), ("keep.txt", "mine\n")] {
        std::fs::write(work.join(name), text).unwrap();
    }
    let docs = mcp_fake::Fake::new(mcp_fake::FakeOptions::default());
    let (cwd, agent_dir, session) = fake_agent_session(root.path(), |options| {
        options.mcp = docs.session_options("docs", json!({"url": "https://docs.invalid/mcp"}), json!({}));
    })
    .await;
    assert_eq!(session.model().map(|model| model.provider).as_deref(), Some("fake-acp"));

    session.prompt("own-edit", Vec::new()).await.unwrap();
    assert!(last_reply(&session).contains("turn=1"), "{}", last_reply(&session));
    let window = session.model_runtime().get_model("fake-acp", "default").map(|model| model.context_window);
    assert_eq!(window, Some(200_000), "the size of the agent's usage_update");
    let commands: Vec<String> = host::commands(&agent_dir, "fake-acp").into_iter().map(|c| c.name).collect();
    assert_eq!(commands, ["web", "compact"]);

    let work = cwd.canonicalize().unwrap();
    let mut candidates: Vec<(String, bool)> = session
        .undo_candidates()
        .into_iter()
        .map(|c| (c.path.strip_prefix(&work).unwrap().display().to_string(), c.detected))
        .collect();
    candidates.sort();
    let expected = [("b.txt", false), ("c.txt", true), ("gone.txt", true), ("same.txt", true)];
    assert_eq!(candidates, expected.map(|(name, detected)| (name.to_string(), detected)));
    std::fs::write(cwd.join("c.txt"), "user change\n").unwrap();
    let report = session.undo_file_changes_with(true).unwrap();
    assert_eq!(report.skipped, vec![(work.join("c.txt"), UndoSkip::ChangedSince)]);
    for (name, text) in [("b.txt", "old b\n"), ("same.txt", "ABC\n"), ("gone.txt", "bye\n"), ("c.txt", "user change\n")]
    {
        assert_eq!(std::fs::read_to_string(cwd.join(name)).unwrap(), text, "{name}");
    }

    session.prompt("/acp:compact now", Vec::new()).await.unwrap();
    assert!(last_reply(&session).contains("command=/compact now"), "{}", last_reply(&session));
    session.prompt("hello", Vec::new()).await.unwrap();
    let compaction = session.compact(None).await.unwrap();
    assert!(compaction.summary.contains("turn=1"), "the summary ran in a new session: {}", compaction.summary);
    session.prompt("again", Vec::new()).await.unwrap();
    let reply = last_reply(&session);
    assert!(reply.starts_with("Hello [text] mode=ask model=fast turn=4 "), "the agent session continued: {reply}");
    session.prompt("proxy-call", Vec::new()).await.unwrap();
    let reply = last_reply(&session);
    let tools = "proxy-tools=pi_mcp__docs__search,pi_mcp__docs__fail,pi_mcp__docs__shot";
    assert!(reply.contains(&format!("{tools} proxy-result=rust guide")), "the OAuth server's tools: {reply}");
    assert_eq!(docs.calls(), [r#"search:{"query":"rust"}"#], "pi called the tool with its own connection");

    let state = host::read_state(&agent_dir);
    assert_eq!(state.sessions.len(), 1, "the summary session is not recorded: {:?}", state.sessions);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_aborted_acp_turn_keeps_unreported_edits_for_undo() {
    let _global = GLOBAL.lock().await;
    let root = tempfile::tempdir().unwrap();
    let (cwd, _agent_dir, session) = fake_agent_session(root.path(), |_| {}).await;
    std::fs::write(cwd.join("c.txt"), "before\n").unwrap();

    let running = session.clone();
    let prompt = tokio::spawn(async move { running.prompt("edit-then-wait", Vec::new()).await });
    let edited = cwd.join("c.txt");
    tokio::time::timeout(Duration::from_secs(30), async {
        while std::fs::read_to_string(&edited).unwrap_or_default() != "shell edit\n" {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the agent edits c.txt");
    session.abort().await;
    let _ = tokio::time::timeout(Duration::from_secs(30), prompt).await.expect("the aborted prompt ends");

    let work = cwd.canonicalize().unwrap();
    let candidates: Vec<(PathBuf, bool)> =
        session.undo_candidates().into_iter().map(|c| (c.path, c.detected)).collect();
    assert_eq!(candidates, [(work.join("c.txt"), true)], "the edit the agent did not report");
    session.undo_file_changes_with(true).unwrap();
    assert_eq!(std::fs::read_to_string(&edited).unwrap(), "before\n");
}
