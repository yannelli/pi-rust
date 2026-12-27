use pi_tui::testing::VirtualTerminal;
use tokio::time::timeout;

use super::*;
use crate::interactive_components::test_support::{keys, setup};

#[tokio::test]
async fn editing_does_not_wait_for_runtime_creation() {
    let _keys = setup();
    let dir = tempfile::tempdir().unwrap();
    let settings = SettingsManager::in_memory(serde_json::json!({}));
    for mode in [TuiMode::Regular, TuiMode::Fullscreen] {
        let terminal = VirtualTerminal::shared(80, 24);
        let mut prompt = StartupEditor::new(terminal.clone(), mode, &settings, dir.path());
        let work = async {
            let input = |data: &str| terminal.borrow().send_input(data);
            input("x");
            input(&keys::ctrl('c'));
            input("\x1b[200~draft\x1b[201~");
            input(keys::LEFT);
            input(keys::ENTER);
            while !terminal.borrow().viewport().iter().any(|line| line.contains("draft")) {
                tokio::task::yield_now().await;
            }
            Ok(42)
        };
        let done = timeout(Duration::from_secs(5), prompt.drive(work, std::future::pending()))
            .await
            .expect("render draft")
            .unwrap();
        assert_eq!(done, Some(42));
        assert!(terminal.borrow().writes().contains("Starting pi"));
        assert!(prompt.attach(Weak::new()));
        assert!(prompt.last_clear.get().is_some());
        assert!(prompt.editor.editor().disable_submit());
        prompt.tui.add_child(prompt.component.clone());
        terminal.borrow().send_input(keys::ENTER);
        terminal.borrow().send_input("!");
        ui_loop::run_pending().unwrap();
        assert_eq!(prompt.editor.get_expanded_text(), "draf!t");
        assert_eq!(terminal.borrow().writes().matches("\x1b[?2004h").count(), 1);
        prompt.tui.stop(Default::default());
    }
}

#[tokio::test]
async fn quitting_during_startup_releases_the_terminal() {
    let _keys = setup();
    let dir = tempfile::tempdir().unwrap();
    let settings = SettingsManager::in_memory(serde_json::json!({}));
    let terminal = VirtualTerminal::shared(80, 24);
    let mut prompt = StartupEditor::new(terminal.clone(), TuiMode::Fullscreen, &settings, dir.path());
    let waiting = async {
        terminal.borrow().send_input(&keys::ctrl('d'));
        std::future::pending::<anyhow::Result<()>>().await
    };
    let result =
        timeout(Duration::from_secs(5), prompt.drive(waiting, std::future::pending())).await.expect("Ctrl+D").unwrap();
    assert!(result.is_none());
    drop(prompt);
    let writes = terminal.borrow().writes();
    let (_, shell) = writes.split_once("\x1b[?1049l").expect("leave fullscreen");
    assert!(!shell.contains("Starting pi"));
    assert!(writes.contains("\x1b[?2004l"));
}
