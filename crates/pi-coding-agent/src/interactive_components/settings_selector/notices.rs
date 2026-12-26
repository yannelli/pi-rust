//! The Notices submenu: one true/false item per transcript notice of the `notices` setting
//! (upstream `ToggleSettingsSubmenu` with `NOTICE_TOGGLES`).

use std::cell::RefCell;
use std::rc::Rc;

use pi_tui::components::SettingsList;
use pi_tui::components::settings_list::{SettingsListOptions, SubmenuFactory};

use super::SharedCallbacks;
use super::config::SettingsConfig;
use super::items::item;
use crate::settings::schema::Notice;
use crate::theme::get_settings_list_theme;

fn toggle(notice: Notice) -> (&'static str, &'static str) {
    match notice {
        Notice::CacheMisses => {
            ("Cache misses", "Show a notice when a response re-bills a significant part of the prompt cache")
        }
        Notice::CacheWarming => ("Cache warming", "Show the cost of cache warming requests"),
        Notice::CompactionCosts => ("Compaction costs", "Show the cost of compactions and branch summaries"),
        Notice::ReasoningDrops => {
            ("Reasoning drops", "Show a notice when a provider drops reasoning items from a request")
        }
    }
}

pub(super) fn factory(config: &SettingsConfig, callbacks: SharedCallbacks) -> SubmenuFactory {
    let current = Rc::new(RefCell::new(config.notices));
    Rc::new(move |_, done| {
        let items: Vec<_> = Notice::ALL
            .into_iter()
            .map(|notice| {
                let (label, description) = toggle(notice);
                let shown = current.borrow().shown(notice);
                item(notice.key(), label, description, shown.to_string(), &["true", "false"])
            })
            .collect();
        let (changed, callbacks) = (current.clone(), callbacks.clone());
        let max_visible = items.len().min(10);
        Rc::new(RefCell::new(SettingsList::new(
            items,
            max_visible,
            get_settings_list_theme(),
            // Item ids are the notice keys.
            move |id, value| {
                let Some(notice) = Notice::from_key(id) else { return };
                let shown = value == "true";
                changed.borrow_mut().set(notice, Some(shown));
                (callbacks.borrow_mut().on_notice_change)(notice, shown);
            },
            move || done.done(None),
            SettingsListOptions::default(),
        )))
    })
}
