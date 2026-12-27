//! Use the upstream components only while an extension overrides their prototypes.

use std::rc::Rc;
use std::sync::{Arc, Weak};

use pi_tui::ComponentRef;
use serde_json::Value;

use super::components::{AssistantMessageComponent, UserMessageComponent};
use super::mode::InteractiveMode;
use crate::extensions::{ExtensionError, ExtensionRunner};
use crate::markdown_transform::MessageMeta;

#[derive(Default)]
pub(super) struct MessagePatches {
    user: Option<Weak<ExtensionRunner>>,
    assistant: Option<Weak<ExtensionRunner>>,
}

impl MessagePatches {
    fn apply(&self, row: &ComponentRef) {
        let mut row = row.borrow_mut();
        let any = row.as_any_mut();
        if let Some(message) = any.downcast_mut::<UserMessageComponent>() {
            message.set_patch(self.user.clone().map(PatchedMessage::new));
        } else if let Some(message) = any.downcast_mut::<AssistantMessageComponent>() {
            message.set_patch(self.assistant.clone().map(PatchedMessage::new));
        }
    }
}

impl InteractiveMode {
    pub(super) fn add_message_row(&self, row: ComponentRef) {
        self.state.borrow().extensions.message_patches.apply(&row);
        self.add_to_chat(row);
    }

    pub(super) fn set_message_patches(&self, user: bool, assistant: bool) {
        let runner = self.session().extension_runner().as_ref().map(Arc::downgrade);
        let patches = MessagePatches { user: runner.clone().filter(|_| user), assistant: runner.filter(|_| assistant) };
        // Session replay precedes session_start. Retain the original rows and their metadata.
        for row in &self.ui.chat.borrow().children {
            patches.apply(row);
        }
        self.extensions_state().message_patches = patches;
        self.request_render();
    }
}

pub(super) struct PatchedMessage {
    runner: Weak<ExtensionRunner>,
    cached: Option<(usize, Rc<Vec<String>>)>,
}

impl PatchedMessage {
    fn new(runner: Weak<ExtensionRunner>) -> Self {
        Self { runner, cached: None }
    }

    pub(super) fn invalidate(&mut self) {
        self.cached = None;
    }

    pub(super) fn render(
        &mut self,
        width: usize,
        meta: Option<&MessageMeta>,
        input: impl FnOnce() -> Value,
    ) -> Option<Rc<Vec<String>>> {
        let runner = self.runner.upgrade().filter(|runner| !runner.is_stale())?;
        if let Some((cached_width, lines)) = &self.cached
            && *cached_width == width
        {
            return Some(lines.clone());
        }
        let mut input = input();
        if let Some(meta) = meta {
            input["id"] = Value::from(meta.id.as_str());
            input["timestamp"] = Value::from(meta.timestamp.as_str());
        }
        match runner.render_patched_component(input, width) {
            Ok(lines) => {
                let lines = Rc::new(lines);
                self.cached = Some((width, lines.clone()));
                Some(lines)
            }
            Err(error) => {
                // Keep the native message visible and don't retry a broken patch every frame.
                self.runner = Weak::new();
                runner.emit_error(ExtensionError {
                    extension_path: "message component".into(),
                    event: "render".into(),
                    error,
                    stack: None,
                });
                None
            }
        }
    }
}
