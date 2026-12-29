//! Only editors that decorate the JS transcript need a second view of the chat.
//! Rust still owns the rows and renders tools and non-message components.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use pi_js::JsRef;
use pi_tui::line_chunks::{LineChunks, flatten_chunks};
use pi_tui::{Component, ComponentRef, MouseResponse, TuiMouseEvent, dispatch_mouse_event};
use serde_json::{Value, json};

use super::components::fullscreen_chat::row_revision;
use super::components::{AssistantMessageComponent, ToolExecutionComponent, UserMessageComponent};
use super::extension_view::SharedJs;
use super::transcript_view::projection::TranscriptRows;
use crate::extensions::HOOK_LIMIT;

#[derive(Clone, Default)]
pub(super) struct Transcript(Rc<RefCell<Option<Bridge>>>);

impl Transcript {
    pub fn mount(&self, editor: Option<&SharedJs>) {
        let view = editor.and_then(|editor| {
            let editor = editor.borrow();
            let js = editor.js();
            if js.blocking_get("__piTranscript").ok()?.is_undefined() {
                return None;
            }
            js.blocking_call_method_opt_ref("__piTranscript", Vec::new()).ok()?
        });
        *self.0.borrow_mut() = view.map(|view| Bridge { view, rows: Vec::new(), width: 0 });
    }
}

struct Row {
    component: Weak<RefCell<dyn Component>>,
    revision: Option<u64>,
}

struct Bridge {
    view: JsRef,
    rows: Vec<Row>,
    width: usize,
}

impl Bridge {
    fn render(&mut self, children: &[ComponentRef], width: usize) -> Result<Vec<String>, String> {
        let mut changes = Vec::new();
        self.rows.truncate(children.len());
        for (index, child) in children.iter().enumerate() {
            let mut row = child.borrow_mut();
            let previous = self.rows.get(index);
            let same = previous.is_some_and(|old| old.component.ptr_eq(&Rc::downgrade(child)));
            if same
                && width == self.width
                && let Some(revision) = row_revision(&mut *row)
                && previous.is_some_and(|old| old.revision == Some(revision))
            {
                continue;
            }
            let data = if let Some(user) = row.as_any().downcast_ref::<UserMessageComponent>() {
                user.extension_row()
            } else if let Some(assistant) = row.as_any().downcast_ref::<AssistantMessageComponent>() {
                assistant.extension_row()
            } else {
                let lines = row.render(width);
                let mut data = row
                    .as_any()
                    .downcast_ref::<ToolExecutionComponent>()
                    .map_or_else(|| json!({"kind": "native"}), ToolExecutionComponent::extension_row);
                data["lines"] = json!(lines);
                data
            };
            changes.push(json!([index, same, data]));
            let snapshot = Row { component: Rc::downgrade(child), revision: row_revision(&mut *row) };
            if index == self.rows.len() {
                self.rows.push(snapshot);
            } else {
                self.rows[index] = snapshot;
            }
        }
        self.width = width;
        let args = vec![json!(width).into(), json!(children.len()).into(), Value::Array(changes).into()];
        let lines = self.view.blocking_call_method_within("render", args, HOOK_LIMIT).map_err(|e| e.message)?;
        serde_json::from_value(lines.into_json()).map_err(|e| e.to_string())
    }

    fn mouse(&self, event: &TuiMouseEvent) -> Option<MouseResponse> {
        let result = self
            .view
            .blocking_call_method_within("handleMouse", vec![json!(event).into()], HOOK_LIMIT)
            .ok()?
            .into_json();
        if let Some(index) = result["native"].as_u64() {
            let child = self.rows.get(index as usize)?.component.upgrade()?;
            let local = TuiMouseEvent {
                y: result["y"].as_i64()? as i32,
                height: result["height"].as_i64()? as i32,
                ..event.clone()
            };
            return dispatch_mouse_event(&child, &local).map(MouseResponse::Forwarded);
        }
        serde_json::from_value(result).ok().map(MouseResponse::Handled)
    }
}

pub(super) struct ChatView {
    fullscreen: Option<ComponentRef>,
    rows: Rc<TranscriptRows>,
    transcript: Transcript,
}

impl ChatView {
    pub fn new(fullscreen: Option<ComponentRef>, rows: Rc<TranscriptRows>, transcript: Transcript) -> Self {
        Self { fullscreen, rows, transcript }
    }
}

impl Component for ChatView {
    fn render(&mut self, width: usize) -> Vec<String> {
        let mut chunks = Vec::new();
        self.render_chunks(width, &mut chunks);
        flatten_chunks(chunks)
    }

    fn render_chunks(&mut self, width: usize, out: &mut LineChunks) {
        self.rows.width.set(width);
        self.rows.painted.set(true);
        let mut bridge = self.transcript.0.borrow_mut();
        if let Some(view) = bridge.as_mut() {
            match view.render(&self.rows.current().borrow().children, width) {
                Ok(lines) => {
                    out.push(Rc::new(lines));
                    return;
                }
                Err(error) => {
                    eprintln!("Extension transcript failed: {error}");
                    *bridge = None;
                }
            }
        }
        if let Some(fullscreen) = &self.fullscreen {
            fullscreen.borrow_mut().render_chunks(width, out);
        } else {
            // The document records ChatView as a single leaf, not a nested Container.
            self.rows.render_regular(width, out);
        }
    }

    fn handle_mouse(&mut self, event: &TuiMouseEvent) -> Option<MouseResponse> {
        if !self.rows.painted.get() || event.width.max(0) as usize != self.rows.width.get() {
            return None;
        }
        if let Some(view) = self.transcript.0.borrow().as_ref() {
            return view.mouse(event);
        }
        self.rows.current().borrow_mut().handle_mouse(event)
    }

    fn invalidate(&mut self) {
        if let Some(view) = self.transcript.0.borrow().as_ref() {
            let _ = view.view.blocking_call_method_within("invalidate", Vec::new(), HOOK_LIMIT);
        }
        self.rows.chat.borrow_mut().invalidate();
        if self.rows.active.get() {
            self.rows.projected.borrow_mut().invalidate();
        }
    }

    fn container_children(&self) -> Option<Vec<ComponentRef>> {
        self.rows.current().borrow().container_children()
    }
}
