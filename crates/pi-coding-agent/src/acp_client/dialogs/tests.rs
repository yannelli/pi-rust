use std::collections::VecDeque;
use std::sync::Mutex;

use super::*;
use crate::agent_session::lock;
use crate::extension_ui::{NotifyType, WidgetPlacement};

struct Prompt {
    title: String,
    options: Vec<String>,
    prefill: Option<String>,
}

struct Script {
    answers: Mutex<VecDeque<&'static str>>,
    prompts: Mutex<Vec<Prompt>>,
}

impl Script {
    fn new(answers: &[&'static str]) -> Self {
        Self { answers: Mutex::new(answers.iter().copied().collect()), prompts: Mutex::default() }
    }

    fn answer(&self, title: &str, options: &[String], opts: DialogOptions) -> Option<String> {
        lock(&self.prompts).push(Prompt { title: title.into(), options: options.to_vec(), prefill: opts.prefill });
        lock(&self.answers).pop_front().map(String::from)
    }
}

#[async_trait::async_trait]
impl ExtensionUi for Script {
    async fn select(&self, title: &str, options: &[String], opts: DialogOptions) -> Option<String> {
        self.answer(title, options, opts)
    }
    async fn input(&self, title: &str, _: Option<&str>, opts: DialogOptions) -> Option<String> {
        self.answer(title, &[], opts)
    }
    async fn confirm(&self, _: &str, _: &str, _: DialogOptions) -> bool {
        panic!("confirm cannot distinguish decline from dismissal")
    }
    async fn editor(&self, _: &str, _: Option<&str>, _: DialogOptions) -> Option<String> {
        panic!("unexpected editor")
    }
    fn notify(&self, _: &str, _: Option<NotifyType>) {}
    fn set_status(&self, _: &str, _: Option<&str>) {}
    fn set_widget(&self, _: &str, _: Option<&[String]>, _: Option<WidgetPlacement>) {}
    fn set_title(&self, _: &str) {}
    fn set_editor_text(&self, _: &str) {}
}

fn form(schema: Value) -> Value {
    json!({"sessionId":"s", "toolCallId":"t", "mode":"form", "message":"Configure tests", "requestedSchema":schema})
}

#[tokio::test]
async fn form_checks_types_bounds_and_defaults_and_allows_edits_before_submission() {
    let params = form(json!({"type":"object", "properties":{
        "count":{"type":"integer", "minimum":1, "maximum":5, "default":2},
        "enabled":{"type":"boolean", "default":false},
        "name":{"type":"string", "minLength":2, "pattern":"^[a-z]+$"},
        "note":{"type":"string"},
        "weight":{"type":"number", "minimum":0.5}
    },"required":["count","enabled","name","weight"]}));
    let ui = Script::new(&[
        "Respond",
        "1.5",
        "6",
        "3",
        "No",
        "a",
        "ABC",
        "first",
        "",
        "NaN",
        "0.4",
        "0.75",
        "Edit name",
        "second",
        "Accept",
    ]);
    let response = elicit(&ui, "Agent", &params).await.unwrap();
    assert_eq!(
        response,
        json!({"action":"accept", "content":{"count":3, "enabled":false, "name":"second", "weight":0.75}})
    );
    let prompts = lock(&ui.prompts);
    assert!(prompts.iter().all(|p| p.title.contains("Agent") && p.title.contains("Configure tests")));
    assert_eq!(prompts[1].prefill.as_deref(), Some("2"));
    assert_eq!(prompts[4].options[0], "No");
    assert!(prompts[12].title.contains("first"));
    assert_eq!(prompts[13].prefill.as_deref(), Some("first"));
    assert!(prompts[14].title.contains("second"));
}

#[tokio::test]
async fn enum_and_multi_select_use_supplied_values_not_display_labels() {
    let params = form(json!({"properties":{
        "color":{"type":"string", "oneOf":[{"const":"b", "title":"Blue"}]},
        "items":{"type":"array", "minItems":1, "maxItems":1, "items":{"anyOf":[
            {"const":"a,b", "title":"A"}, {"const":"c", "title":"C"}
        ]}},
        "other":{"type":"array", "default":["z"], "items":{"type":"string", "enum":["z"]}},
        "strategy":{"type":"string", "enum":["Skip", "fast"]}
    },"required":["color","items"]}));
    let ui = Script::new(&[
        "Respond",
        "Blue (\"b\")",
        "Done",
        "[ ] A (\"a,b\")",
        "[ ] C (\"c\")",
        "Done",
        "[x] C (\"c\")",
        "Done",
        "Done",
        "\"Skip\"",
        "Accept",
    ]);
    let answer = elicit(&ui, "Agent", &params).await.unwrap();
    assert_eq!(
        answer,
        json!({"action":"accept", "content":{"color":"b", "items":["a,b"], "other":["z"], "strategy":"Skip"}})
    );
}

#[tokio::test]
async fn form_decline_and_dismissal_discard_partial_answers() {
    let params = form(json!({"properties":{"name":{"type":"string"}}}));
    for (steps, action) in [
        (&["Decline"][..], "decline"),
        (&["Respond"][..], "cancel"),
        (&["Respond", "example", "Decline"][..], "decline"),
        (&["Respond", "example", "Cancel"][..], "cancel"),
        (&["Respond", "example", "unoffered"][..], "cancel"),
    ] {
        assert_eq!(elicit(&Script::new(steps), "Agent", &params).await.unwrap(), json!({"action":action}));
    }
}

#[tokio::test]
async fn invalid_requests_never_prompt() {
    let ui = Script::new(&[]);
    for params in [
        json!({"sessionId":"s", "message":"Question", "requestedSchema":{}}),
        json!({"mode":"form", "message":"Question", "requestedSchema":{}}),
        json!({"mode":"url", "message":"Question", "requestId":42, "url":"https://example.org"}),
        form(json!({"required":["missing"]})),
        form(json!({"properties":{"nested":{"type":"object"}}})),
        form(json!({"properties":{"token":{"type":"string"}}})),
        form(json!({"properties":{"x":{"type":"array","items":{"type":"integer"}}}})),
        form(json!({"properties":{"x":{"type":"string","enum":[1]}}})),
        form(json!({"properties":{"x":{"type":"string","pattern":"["}}})),
        form(json!({"properties":{"x":{"type":"string","minLength":-1}}})),
        form(json!({"properties":{"x":{"type":"number","minimum":4,"maximum":2}}})),
        form(json!({"properties":{"x":{"type":"integer","maximum":"10"}}})),
        form(json!({"properties":{"x":{"type":"string","format":"password"}}})),
        form(json!({"properties":{"x":{"type":"string","description":"Enter your API key"}}})),
    ] {
        assert!(elicit(&ui, "Agent", &params).await.is_err(), "{params}");
    }
    assert!(lock(&ui.prompts).is_empty());
}

#[tokio::test]
async fn url_requires_explicit_choice_after_showing_domain_and_full_target() {
    let url = "https://xn--bcher-kva.example/login?state=1";
    let params = json!({"requestId":7,"mode":"url","message":"Sign in","elicitationId":"opaque","url":url});
    let ui = Script::new(&["Decline"]);
    assert_eq!(elicit(&ui, "Agent", &params).await.unwrap(), json!({"action":"decline"}));
    assert_eq!(elicit(&ui, "Agent", &params).await.unwrap(), json!({"action":"cancel"}));
    let prompt = lock(&ui.prompts)[0].title.clone();
    for part in ["Agent", "Sign in", "Domain: xn--bcher-kva.example", "Punycode", url] {
        assert!(prompt.contains(part));
    }
    let mut opened = Vec::new();
    let ui = Script::new(&["unexpected", "Open in browser"]);
    assert_eq!(ask_url(&ui, "Agent", url, |_| panic!("unexpected navigation")).await.unwrap(), "cancel");
    assert_eq!(ask_url(&ui, "Agent", url, |s| opened.push(s.to_string())).await.unwrap(), "accept");
    assert_eq!(opened, [url]);
    assert!(!open_url(&ui, "Agent", "http://[::1]:8080/start").await.unwrap());
}

#[tokio::test]
async fn unsafe_urls_are_rejected_before_any_prompt() {
    let ui = Script::new(&[]);
    for url in [
        "file:///tmp/a",
        "javascript:alert(1)",
        "http://example.org",
        "https://a:b@example.org",
        "https://@example.org",
        "https:example.org",
        "https:///example.org",
        "https://example.org/\n",
    ] {
        assert!(open_url(&ui, "Agent", url).await.is_err());
    }
    assert!(lock(&ui.prompts).is_empty());
}

fn permission(kind: &str) -> PermissionRequest {
    PermissionRequest {
        provider: "kiro-acp".into(),
        agent_name: "Kiro".into(),
        pi_session: "pi".into(),
        title: "Run tests".into(),
        kind: None,
        tool_call: Value::Null,
        options: vec![("opaque".into(), "Choice".into(), kind.into())],
    }
}

fn context() -> Value {
    json!({"persistableConsent":true, "workspaceRoot":"/project", "capability":"shell", "resource":"npm run test", "unexpected":42})
}

#[tokio::test]
async fn one_time_choices_send_only_the_offered_option() {
    let ui = Script::new(&["1. reject once: Choice"]);
    let response = consent(&ui, &permission("reject_once"), &context()).await.unwrap();
    assert_eq!(response, json!({"outcome":{"outcome":"selected", "optionId":"opaque"}}));
    let prompts = lock(&ui.prompts);
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0].options, ["1. reject once: Choice"]);
}

#[tokio::test]
async fn persistent_choices_send_only_canonical_workspace_rule() {
    for (kind, label) in [("allow_always", "1. allow always: Choice"), ("reject_always", "1. reject always: Choice")] {
        let ui = Script::new(&[label, "Workspace", "npm run *"]);
        let response = consent(&ui, &permission(kind), &context()).await.unwrap();
        assert_eq!(
            response,
            json!({
                "outcome":{"outcome":"selected", "optionId":"opaque"},
                "_meta":{"kiro":{"consent":{"scope":"workspace", "resource":"npm run *", "workspaceRoot":"/project"}}}
            })
        );
        let prompts = lock(&ui.prompts);
        assert!(prompts[0].title.contains("npm run test"));
        assert!(prompts[1].title.contains("/project"));
        assert_eq!(prompts[2].prefill.as_deref(), Some("npm run test"));
    }
}

#[tokio::test]
async fn incomplete_or_ambiguous_consent_cannot_create_a_rule() {
    let mut request = permission("allow_always");
    let label = "1. allow always: Choice";
    let ui = Script::new(&[label, "Workspace", "*"]);
    for key in ["persistableConsent", "workspaceRoot", "resource"] {
        let mut meta = context();
        meta[key] = Value::Null;
        assert_eq!(consent(&ui, &request, &meta).await, None);
    }
    for steps in [&[label][..], &[label, "Workspace"][..], &[label, "Workspace", " "][..], &["unoffered"][..]] {
        assert_eq!(consent(&Script::new(steps), &request, &context()).await, None);
    }
    request.options.push(("opaque".into(), "Other".into(), "reject_once".into()));
    assert_eq!(consent(&ui, &request, &context()).await, None);
    assert!(lock(&ui.prompts).is_empty());
}
