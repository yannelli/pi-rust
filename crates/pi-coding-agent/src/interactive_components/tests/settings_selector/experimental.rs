use super::*;
use crate::interactive_components::settings_selector::SettingsMenu;

#[test]
fn experimental_settings_keep_their_values_across_menus() {
    let _kb = setup();
    let settings = Arc::new(SettingsManager::in_memory(json!({"hideThinkingBlock": false})));
    let open = |menu, stages: &[(&str, &[&str])]| {
        SettingsSelector::build(
            SettingsConfig::from_settings(&settings),
            SettingsCallbacks::persisting(settings.clone()),
            false,
            menu,
            stages,
        )
    };
    let stages: &[(&str, &[&str])] = &[
        ("Alpha", &["hide-thinking"]),
        ("Beta", &["skill-commands"]),
        ("Experimental", &["autocompact", "show-images"]),
    ];
    let standard = open(SettingsMenu::Standard, stages);
    assert!(!standard.settings_list().borrow().items().iter().any(|item| item.id == "hide-thinking"));
    let mut experimental = open(SettingsMenu::Experimental, stages);
    let labels: Vec<_> = experimental.settings_list().borrow().items().iter().map(|item| item.label.clone()).collect();
    assert_eq!(labels, ["Auto-compact (Experimental)", "Skill commands (Beta)", "Hide thinking (Alpha)"]);

    type_label(&mut experimental, "hide thinking");
    experimental.handle_input(keys::ENTER);
    assert_eq!(settings.global_settings().hide_thinking_block, Some(true));
    let standard = open(SettingsMenu::Standard, &[]);
    let list = standard.settings_list();
    let list = list.borrow();
    let item = list.items().iter().find(|item| item.id == "hide-thinking").unwrap();
    assert_eq!(item.label, "Hide thinking");
    assert_eq!(item.current_value, "true");
}

#[test]
fn empty_experimental_menu_only_offers_to_close() {
    let _kb = setup();
    let mut selector = SettingsSelector::build(
        SettingsConfig::default(),
        SettingsCallbacks::default(),
        false,
        SettingsMenu::Experimental,
        &[],
    );
    for width in [36, 100] {
        let screen = plain(&selector.render(width)).join("\n");
        assert!(screen.contains("Experimental settings"), "{screen}");
        assert!(screen.contains("No settings available"), "{screen}");
        assert!(screen.contains("Esc to close"), "{screen}");
        assert!(!screen.contains("Type to search"), "{screen}");
    }
}
