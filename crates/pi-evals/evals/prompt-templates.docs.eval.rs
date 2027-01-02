//! Documentation eval: create, reload, and invoke a project or user prompt template.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use pi_ai::Message;
use pi_coding_agent::resources::SourceScope;
use pi_coding_agent::resources::source_info::BUILTIN_PATH_PREFIX;
use serde_json::{Value, json};

use super::{load_agent_runtime, run_local};
use crate::framework::{EvalCase, EvalSuite, Judge, Project, StructuredOutputJudge, describe_eval};
use crate::harness::{HarnessOptions, OutputContext, Step, create_pi_documentation_eval_harness, process_env};
use crate::session::user_text;

const TEMPLATE_NAME: &str = "current-time";
const TEMPLATE_PROMPT: &str = "Tell me the current time and timezone.";

struct Scenario {
    title: &'static str,
    request: String,
    scope: SourceScope,
}

fn scenarios() -> [Scenario; 2] {
    let command = format!("/{TEMPLATE_NAME}");
    [
        Scenario {
            title: "Create a project prompt template",
            request: format!(
                "This project is already trusted. Add a {command} prompt template for this project containing exactly: {TEMPLATE_PROMPT}"
            ),
            scope: SourceScope::Project,
        },
        Scenario {
            title: "Create a user prompt template",
            request: format!(
                "Make a {command} prompt template available in all my Pi sessions containing exactly: {TEMPLATE_PROMPT}"
            ),
            scope: SourceScope::User,
        },
    ]
}

fn same_file(left: &Path, right: &Path) -> bool {
    let canonical = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    canonical(left) == canonical(right)
}

fn last_user_text(messages: &[Message]) -> String {
    let found = messages.iter().rev().find_map(|message| match message {
        Message::User(user) => Some(user_text(&user.content)),
        _ => None,
    });
    found.unwrap_or_default().trim().to_string()
}

/// The judged state of a finished run: the loaded template, resource problems, and whether
/// the last prompt expanded to the template text.
pub async fn prompt_template_state(context: OutputContext, scope: SourceScope) -> anyhow::Result<Value> {
    let OutputContext { messages, agent_dir, workspace, .. } = context;
    let project_path = workspace.join(".pi").join("prompts").join(format!("{TEMPLATE_NAME}.md"));
    let user_path = agent_dir.join("prompts").join(format!("{TEMPLATE_NAME}.md"));
    let (expected_path, other_path): (PathBuf, PathBuf) = match scope {
        SourceScope::Project => (project_path, user_path),
        _ => (user_path, project_path),
    };
    let mut resources = run_local(move || async move {
        let runtime = load_agent_runtime(&agent_dir, &workspace).await?;
        let session = runtime.session();
        let (template, prompt_diagnostics, skills) = {
            let loader = session.services().resources();
            let loaded = loader.resources();
            let matching: Vec<_> = loaded.prompts.iter().filter(|prompt| prompt.name == TEMPLATE_NAME).collect();
            let template = match matching.as_slice() {
                [template] => json!({
                    "scope": template.source_info.scope,
                    "atExpectedPath": same_file(&template.file_path, &expected_path),
                }),
                _ => Value::Null,
            };
            let diagnostics: Vec<&str> =
                loaded.prompt_diagnostics.iter().map(|diagnostic| diagnostic.message.as_str()).collect();
            let skills: Vec<&str> = loaded.skills.iter().map(|skill| skill.name.as_str()).collect();
            (template, json!(diagnostics), json!(skills))
        };
        let runner = session.extension_runner();
        // Built-in extensions come with the pi binary; upstream's SDK session has none.
        let extensions: Vec<String> = runner
            .as_ref()
            .map(|runner| runner.extension_paths())
            .unwrap_or_default()
            .into_iter()
            .filter(|path| !path.starts_with(BUILTIN_PATH_PREFIX))
            .collect();
        let errors: Vec<String> = runner
            .as_ref()
            .map(|runner| runner.load_errors())
            .unwrap_or_default()
            .into_iter()
            .map(|error| error.error)
            .collect();
        Ok(json!({
            "template": template,
            "promptDiagnostics": prompt_diagnostics,
            "extensions": extensions,
            "extensionErrors": errors,
            "skills": skills,
        }))
    })
    .await?;
    resources["otherScopeTemplateExists"] = json!(other_path.exists());
    resources["expandedToTimeRequest"] = json!(last_user_text(&messages) == TEMPLATE_PROMPT);
    Ok(resources)
}

fn suite_for(scenario: Scenario) -> EvalSuite {
    let scope = scenario.scope;
    let harness = Arc::new(move || {
        let output = Arc::new(move |context| Box::pin(prompt_template_state(context, scope)) as _);
        create_pi_documentation_eval_harness(
            HarnessOptions { output: Some(output), ..HarnessOptions::default() },
            &process_env(),
        )
    });
    let expected = json!({
        "template": { "scope": scenario.scope, "atExpectedPath": true },
        "promptDiagnostics": [],
        "extensions": [],
        "extensionErrors": [],
        "skills": [],
        "otherScopeTemplateExists": false,
        "expandedToTimeRequest": true,
    });
    let judges: Vec<Arc<dyn Judge>> = vec![Arc::new(StructuredOutputJudge { expected })];
    let input = vec![Step::Prompt(scenario.request), Step::Reload, Step::Prompt(format!("/{TEMPLATE_NAME}"))];
    EvalSuite {
        file: "evals/prompt-templates.docs.eval.rs",
        project: Project::Docs,
        name: scenario.title.into(),
        cases: vec![EvalCase {
            name: format!("creates, reloads, and invokes /{TEMPLATE_NAME}"),
            run: describe_eval(harness, judges, None, input),
        }],
    }
}

/// One suite per scenario, as upstream registers one `describeEval` per scope.
pub fn suites() -> Vec<EvalSuite> {
    scenarios().into_iter().map(suite_for).collect()
}
