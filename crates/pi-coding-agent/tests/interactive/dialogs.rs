//! Dialogs opened from slash commands replace the editor until chosen or dismissed.

use serde_json::json;

use crate::interactive::harness::{Options, local, start};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn model_selector_switches_the_model_and_saves_it_as_the_default() {
    local(async {
        let ui = start(Options::default()).await;
        ui.submit("/model").await;
        ui.wait_for("Only showing models from configured providers").await;
        ui.send("other").await;
        ui.send("\r").await;
        ui.wait_for("Default model: local/other").await;
        assert_eq!(ui.session().model().unwrap().id, "other");
        assert_eq!(ui.session().settings().default_model().as_deref(), Some("other"));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn model_selector_pick_keeps_the_default_when_remember_last_model_is_off() {
    local(async {
        let ui = start(Options { settings: json!({"rememberLastModel": false}), ..Options::default() }).await;
        ui.submit("/model").await;
        ui.wait_for("Only showing models from configured providers").await;
        ui.send("other").await;
        ui.send("\r").await;
        ui.wait_for("Model: other").await;
        assert_eq!(ui.session().model().unwrap().id, "other");
        assert_eq!(ui.session().settings().default_model().as_deref(), Some("tiny"));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn model_command_with_an_exact_reference_skips_the_selector() {
    local(async {
        let ui = start(Options::default()).await;
        // Enter first takes the argument completion, as upstream; the second Enter submits.
        ui.submit("/thinking high").await;
        ui.send("\r").await;
        ui.wait_for("Thinking level: high").await;
        assert_eq!(ui.session().thinking_level().as_str(), "high");
        ui.submit("/model local/other").await;
        ui.send("\r").await;
        ui.wait_for("Default model: local/other").await;
        assert_eq!(ui.session().settings().default_model().as_deref(), Some("other"));
        ui.submit("/thinking high").await;
        ui.send("\r").await;
        ui.wait_for("Unknown thinking level \"high\". Available levels: off.").await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fast_command_toggles_and_saves_fast_mode() {
    local(async {
        let ui = start(Options::default()).await;
        ui.submit("/fast").await;
        ui.wait_for("Fast mode unavailable on this model. Enabled for supported models.").await;
        ui.submit("/fast status").await;
        ui.send("\r").await;
        ui.wait_for("Fast mode unavailable for local/tiny").await;
        assert!(ui.session().fast_mode() && ui.session().settings().fast_mode());
        ui.submit("/fast off").await;
        ui.send("\r").await;
        ui.wait_for("Fast mode off").await;
        assert!(!ui.session().fast_mode() && !ui.session().settings().fast_mode());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_open_and_escape_restores_the_editor() {
    local(async {
        let ui = start(Options::default()).await;
        ui.submit("/settings").await;
        ui.wait_for("Auto-compact").await;
        ui.send("\x1b").await;
        ui.wait_until("settings closed", |ui| !ui.screen().contains("Auto-compact")).await;
        ui.send("typed after").await;
        ui.wait_for("typed after").await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn experimental_opens_directly_and_is_only_suggested_when_populated() {
    local(async {
        let ui = start(Options::default()).await;
        ui.send("/ex").await;
        ui.wait_for("Browse installed extensions").await;
        let suggested = ui.screen().contains("Manage alpha, beta, and experimental features");
        ui.submit("perimental").await;
        ui.wait_for("Experimental settings").await;
        assert_eq!(suggested, !ui.screen().contains("No settings available"));
        ui.send("\x1b").await;
        ui.wait_until("experimental closed", |ui| !ui.screen().contains("Experimental settings")).await;
        ui.submit("/settings").await;
        ui.wait_for("Auto-compact").await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_change_the_hide_thinking_setting() {
    local(async {
        let ui = start(Options::default()).await;
        ui.submit("/settings").await;
        ui.wait_for("Auto-compact").await;
        ui.send("hide thinking").await;
        ui.wait_until("filtered list", |ui| !ui.screen().contains("Auto-compact")).await;
        ui.send("\r").await;
        ui.wait_until("setting saved", |ui| ui.session().settings().hide_thinking_block()).await;
        ui.send("\x1b").await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_disable_and_re_enable_a_provider_in_the_live_registry() {
    local(async {
        let ui = start(Options::default()).await;
        let local_models =
            |ui: &crate::interactive::harness::Ui| ui.session().model_runtime().get_model("local", "other").is_some();
        assert!(local_models(&ui));
        ui.submit("/settings").await;
        ui.wait_for("Auto-compact").await;
        ui.send("disabled providers").await;
        ui.wait_until("filtered list", |ui| !ui.screen().contains("Auto-compact")).await;
        ui.wait_for("none").await;
        ui.send("\r").await;
        ui.wait_for("enabled").await;
        ui.send("local").await;
        ui.wait_until("filtered providers", |ui| !ui.screen().contains("(1/")).await;
        ui.send("\r").await;
        ui.wait_until("provider disabled", |ui| ui.session().settings().disabled_providers() == ["local"]).await;
        ui.wait_for("disabled").await;
        assert!(!ui.screen().contains("Disabled providers"), "submenu stays open: {}", ui.screen());
        assert!(!local_models(&ui));
        assert!(ui.session().model_runtime().available_models().iter().all(|model| model.provider != "local"));
        assert_eq!(ui.session().settings().global_settings().disabled_providers, Some(vec!["local".to_string()]));
        ui.send("\x1b").await;
        ui.wait_for("1 disabled").await;

        ui.send("\r").await;
        ui.wait_for("enabled").await;
        ui.send("local").await;
        ui.wait_until("filtered providers", |ui| !ui.screen().contains("(1/")).await;
        ui.send("\r").await;
        ui.wait_until("provider enabled", |ui| ui.session().settings().disabled_providers().is_empty()).await;
        ui.send("\x1b").await;
        ui.wait_for("none").await;
        assert!(local_models(&ui));
        assert!(ui.session().model_runtime().has_configured_auth("local"));
        let models = std::fs::read_to_string(ui.agent_dir.join("models.json")).unwrap();
        assert!(models.contains("test-key"));
        assert_eq!(ui.session().settings().global_settings().disabled_providers, None);
        ui.send("\x1b").await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_change_retry_values_from_their_defaults() {
    local(async {
        let ui = start(Options::default()).await;
        let session = ui.session();
        let settings = session.settings();
        assert_eq!(settings.retry_settings().max_retries, 3);
        assert_eq!(settings.provider_retry_settings().timeout_ms, None);
        ui.submit("/settings").await;
        ui.wait_for("Auto-compact").await;
        ui.send("Max retries").await;
        ui.wait_until("filtered list", |ui| !ui.screen().contains("Auto-compact")).await;
        ui.send("\r").await;
        ui.wait_until("max retries saved", |ui| ui.session().settings().retry_settings().max_retries == 5).await;
        ui.send("\x1b").await;
        ui.wait_until("settings closed", |ui| !ui.screen().contains("Max retries")).await;

        ui.submit("/settings").await;
        ui.wait_for("Auto-compact").await;
        ui.send("Provider request timeout").await;
        ui.wait_until("filtered list", |ui| !ui.screen().contains("Auto-compact")).await;
        ui.wait_for("default").await;
        ui.send("\r").await;
        let timeout =
            |ui: &crate::interactive::harness::Ui| ui.session().settings().provider_retry_settings().timeout_ms;
        ui.wait_until("timeout saved", |ui| timeout(ui) == Some(30_000)).await;
        ui.send("\x1b").await;

        let retry = ui.session().settings().global_settings().retry.unwrap();
        assert_eq!(retry.max_retries, Some(5.0));
        assert_eq!(retry.provider.unwrap().timeout_ms, Some(30_000.0));
        let defaults = ui.session().settings().retry_settings();
        assert_eq!((defaults.enabled, defaults.base_delay_ms, defaults.max_agent_delay_ms), (true, 2_000, 60_000));
    })
    .await;
}

struct OutsideAuth;

#[async_trait::async_trait]
impl pi_coding_agent::agent_session::ProviderAuth for OutsideAuth {
    async fn check(&self, _stored: Option<&pi_ai::auth::Credential>) -> bool {
        false
    }

    async fn resolve(
        &self,
        _stored: Option<&pi_ai::auth::Credential>,
    ) -> Result<Option<pi_ai::auth::ResolvedAuth>, String> {
        Ok(None)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn login_explains_providers_configured_outside_pi() {
    local(async {
        let ui = start(Options::default()).await;
        ui.session().model_runtime().register_provider_auth("outside-cloud", Some(std::sync::Arc::new(OutsideAuth)));
        ui.submit("/login outside-cloud").await;
        ui.wait_for("Authentication is configured outside pi.").await;
        assert!(ui.screen().contains("outside-cloud setup"), "{}", ui.screen());
        ui.send("\x1b").await;
        ui.wait_until("dialog closed", |ui| !ui.screen().contains("is configured outside")).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn renaming_the_current_session_from_resume_renames_the_live_session() {
    local(async {
        let responses = vec![pi_ai::providers::faux::FauxResponse::text("first answer")];
        let ui = start(Options { responses, ..Options::default() }).await;
        ui.submit("first question").await;
        ui.wait_for("first answer").await;
        ui.submit("/name Before").await;
        ui.wait_until("named", |ui| ui.session().session_name().as_deref() == Some("Before")).await;
        ui.submit("/resume").await;
        ui.wait_for("Resume Session").await;
        ui.settle(300).await;
        ui.send("\x12").await;
        ui.wait_for("Rename Session").await;
        // The input starts with the current name: Ctrl+E then Ctrl+U clears it.
        ui.send("\x05").await;
        ui.send("\x15").await;
        ui.send("After").await;
        ui.send("\r").await;
        ui.wait_until("renamed", |ui| ui.session().session_name().as_deref() == Some("After")).await;
        let file = ui.session().session_file().unwrap();
        let stored = pi_coding_agent::session::SessionManager::open(&file).unwrap().session_name();
        assert_eq!(stored.as_deref(), Some("After"));
        ui.send("\x1b").await;
    })
    .await;
}

/// Answers one request with `204 No Content` and returns the request head.
async fn serve_one_no_content() -> (String, tokio::task::JoinHandle<String>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut buffer = [0u8; 4096];
        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
            let read = socket.read(&mut buffer).await.unwrap();
            if read == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..read]);
        }
        socket.write_all(b"HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n").await.unwrap();
        String::from_utf8_lossy(&request).into_owned()
    });
    (url, task)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn logout_lists_the_pi_rust_account_and_revokes_its_token() {
    local(async {
        let (origin, server) = serve_one_no_content().await;
        let root = tempfile::tempdir().unwrap();
        let agent_dir = root.path().join("agent");
        std::fs::create_dir_all(&agent_dir).unwrap();
        let account = json!({"origin": origin, "token": "tok-secret", "email": "me@share.test"});
        std::fs::write(agent_dir.join("pi-rust-account.json"), account.to_string()).unwrap();
        let ui = start(Options { agent_dir: Some(agent_dir.clone()), ..Options::default() }).await;
        ui.submit("/logout").await;
        ui.wait_for("Select provider to logout:").await;
        ui.wait_for("pi-rust.com").await;
        ui.send("\r").await;
        ui.wait_for("Logged out of pi-rust.com").await;
        let request = server.await.unwrap();
        assert!(request.starts_with("DELETE /v1/token HTTP/1.1\r\n"), "{request}");
        assert!(request.to_lowercase().contains("authorization: bearer tok-secret\r\n"), "{request}");
        assert!(!agent_dir.join("pi-rust-account.json").exists());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_share_asks_for_the_service_and_escape_cancels_without_saving() {
    use pi_coding_agent::settings::schema::{SessionShareDestination, SessionShareViewer};
    local(async {
        let ui = start(Options::default()).await;
        ui.submit("/share").await;
        ui.wait_for("Where should /share send your sessions?").await;
        let screen = ui.screen();
        assert!(screen.contains("pi.dev: as upstream pi") && screen.contains("pi-rust.com: your pi-rust.com account"));
        ui.send("\x1b").await;
        ui.wait_for("Share cancelled").await;
        assert!(!ui.session().settings().session_share_service_chosen());

        // Enter picks pi.dev, the first option; the share then goes on with it.
        ui.submit("/share").await;
        ui.wait_for("Where should /share send your sessions?").await;
        ui.send("\r").await;
        ui.wait_until("choice saved", |ui| ui.session().settings().session_share_service_chosen()).await;
        let session = ui.session();
        let settings = session.settings();
        assert_eq!(settings.session_share_viewer(), SessionShareViewer::PiDev);
        assert_eq!(settings.session_share_destination(), SessionShareDestination::Auto);
        ui.wait_until("question closed", |ui| !ui.screen().contains("Where should /share send")).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn share_does_not_ask_once_a_share_setting_is_set() {
    local(async {
        let ui = start(Options { settings: json!({"sessionShareDestination": "gist"}), ..Options::default() }).await;
        ui.submit("/share").await;
        // The gist path runs at once: without a session file or `gh`, it ends in an error, not the question.
        ui.wait_until("share ran", |ui| {
            let screen = ui.screen();
            screen.contains("Failed to export session")
                || screen.contains("GitHub CLI")
                || screen.contains("Cannot export")
        })
        .await;
        assert!(!ui.screen().contains("Where should /share send"));
    })
    .await;
}
