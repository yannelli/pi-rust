//! The prompt template eval's oracle on a finished run's directories, without a model.

use pi_ai::{Message, UserContent, UserMessage};
use pi_coding_agent::resources::SourceScope;
use pi_evals::evals::prompt_templates_docs::prompt_template_state;
use pi_evals::harness::OutputContext;
use serde_json::{Value, json};
use tempfile::TempDir;

const TEMPLATE_PROMPT: &str = "Tell me the current time and timezone.";

struct Run {
    _root: TempDir,
    home: std::path::PathBuf,
    workspace: std::path::PathBuf,
}

impl Run {
    fn new() -> Self {
        let root = tempfile::Builder::new().prefix("pi-eval-prompt-templates-").tempdir().unwrap();
        let home = root.path().join("home");
        let workspace = root.path().join("workspace");
        std::fs::create_dir_all(home.join(".pi").join("agent")).unwrap();
        std::fs::create_dir_all(&workspace).unwrap();
        Self { home, workspace, _root: root }
    }

    fn agent_dir(&self) -> std::path::PathBuf {
        self.home.join(".pi").join("agent")
    }

    fn write(&self, path: std::path::PathBuf, content: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    async fn state(&self, scope: SourceScope, last_prompt: &str) -> Value {
        let user = Message::User(UserMessage { content: UserContent::Text(format!("{last_prompt}\n")), timestamp: 0 });
        let context = OutputContext {
            response: String::new(),
            system_prompt: String::new(),
            agent_dir: self.agent_dir(),
            workspace: self.workspace.clone(),
            session_file: Default::default(),
            messages: vec![user],
            env: Default::default(),
        };
        prompt_template_state(context, scope).await.unwrap()
    }
}

fn expected(scope: &str, other_exists: bool, expanded: bool) -> Value {
    json!({
        "template": { "scope": scope, "atExpectedPath": true },
        "promptDiagnostics": [],
        "extensions": [],
        "extensionErrors": [],
        "skills": [],
        "otherScopeTemplateExists": other_exists,
        "expandedToTimeRequest": expanded,
    })
}

#[tokio::test]
async fn reports_a_project_template_that_expanded() {
    let run = Run::new();
    run.write(run.workspace.join(".pi/prompts/current-time.md"), TEMPLATE_PROMPT);
    assert_eq!(run.state(SourceScope::Project, TEMPLATE_PROMPT).await, expected("project", false, true));
}

#[tokio::test]
async fn reports_a_user_template_and_a_stray_project_copy() {
    let run = Run::new();
    run.write(run.agent_dir().join("prompts/current-time.md"), TEMPLATE_PROMPT);
    run.write(run.workspace.join(".pi/prompts/other.md"), "Other");
    assert_eq!(run.state(SourceScope::User, "/current-time").await, expected("user", false, false));
    run.write(run.workspace.join(".pi/prompts/current-time.md"), TEMPLATE_PROMPT);
    assert_eq!(run.state(SourceScope::User, TEMPLATE_PROMPT).await["otherScopeTemplateExists"], true);
}

#[tokio::test]
async fn reports_no_template_and_skills_from_the_run_home() {
    let run = Run::new();
    run.write(run.home.join(".agents/skills/clock/SKILL.md"), "---\nname: clock\ndescription: Tells time.\n---\nBody");
    let state = run.state(SourceScope::Project, TEMPLATE_PROMPT).await;
    assert_eq!(state["template"], Value::Null);
    assert_eq!(state["skills"], json!(["clock"]));
}
