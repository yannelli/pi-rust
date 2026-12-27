//! Route the live indicator to the mounted editor or the separate status row.

use serde_json::{Value, json};

use super::extension_view::call_js;
use super::mode::InteractiveMode;
use crate::extension_ui::PromptLayout;

impl InteractiveMode {
    pub(super) fn embeds_working_status(&self) -> bool {
        let state = self.state.borrow();
        if state.extensions.editor.is_some() {
            return state.extensions.editor_embeds_status;
        }
        self.editor.embed_working_status()
            && !matches!(state.chat_style.prompt_layout, Some(PromptLayout::Harbor | PromptLayout::Rail))
    }

    pub(super) fn place_status_indicator(&self) {
        let Some(active) = self.state.borrow().active_status.clone() else { return };
        self.ui.status.borrow_mut().clear();
        self.editor.set_working_status_indicator(None);
        let embed = self.embeds_working_status();
        if !embed {
            self.ui.status.borrow_mut().add_child(active);
        } else if !self.has_custom_editor() {
            self.editor.set_working_status_indicator(Some(active));
        }
        self.state.borrow_mut().active_status_embedded = embed;
    }

    /// An editor can request a render from its setter. Only send changed frames.
    pub(super) fn sync_editor_status(&self, width: usize) {
        let state = self.state.borrow();
        if !state.extensions.editor_embeds_status {
            return;
        }
        let Some(editor) = state.extensions.editor.clone() else { return };
        let frame = state.active_status.as_ref().map(|active| {
            let mut indicator = active.borrow_mut();
            (indicator.render_in_border(width), indicator.render_spinner_in_border(width))
        });
        if frame == state.extensions.editor_status_frame {
            return;
        }
        drop(state);
        let value = frame.as_ref().map_or(Value::Null, |(line, spinner)| json!({ "line": line, "spinner": spinner }));
        self.extensions_state().editor_status_frame = frame;
        call_js(&editor, "__piWorkingStatus", vec![value]);
        self.request_render();
    }
}
