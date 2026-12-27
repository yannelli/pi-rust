//! Drafts shared with the bundled JavaScript editor use UTF-16 columns, not byte offsets.
use serde::{Deserialize, Serialize};

use super::Editor;
use super::segment::PasteRegistry;
use super::state::{EditorSnapshot, TextState};

#[derive(Serialize, Deserialize)]
pub struct EditorDraft {
    current: Frame,
    undo: Vec<Frame>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Frame {
    lines: Vec<String>,
    cursor_line: usize,
    cursor_col: usize,
    pastes: Vec<(u32, String)>,
    paste_counter: u32,
}

impl Frame {
    fn new(state: &TextState, pastes: &PasteRegistry, paste_counter: u32) -> Self {
        let before = &state.lines[state.cursor_line][..state.cursor_col];
        Self {
            lines: state.lines.clone(),
            cursor_line: state.cursor_line,
            cursor_col: before.encode_utf16().count(),
            pastes: pastes.iter().map(|(id, text)| (id, text.to_owned())).collect(),
            paste_counter,
        }
    }

    fn snapshot(self) -> Option<EditorSnapshot> {
        let line = self.lines.get(self.cursor_line)?;
        let mut units = 0;
        let mut col = 0;
        for ch in line.chars() {
            if units >= self.cursor_col {
                break;
            }
            units += ch.len_utf16();
            col += ch.len_utf8();
        }
        if units != self.cursor_col || self.paste_counter as usize != self.pastes.len() {
            return None;
        }
        let mut pastes = PasteRegistry::default();
        for (id, text) in self.pastes {
            if id == 0 || id > self.paste_counter || pastes.get(id).is_some() {
                return None;
            }
            pastes.set(id, text);
        }
        let state = TextState { lines: self.lines, cursor_line: self.cursor_line, cursor_col: col };
        Some(EditorSnapshot { state, pastes, paste_counter: self.paste_counter })
    }
}

impl Editor {
    pub fn draft(&self, include_undo: bool) -> EditorDraft {
        self.read(|core| {
            let mut undo = Vec::new();
            if include_undo {
                for snapshot in core.undo_stack.snapshots() {
                    undo.push(Frame::new(&snapshot.state, &snapshot.pastes, snapshot.paste_counter));
                }
            }
            EditorDraft { current: Frame::new(&core.state, &core.pastes, core.paste_counter), undo }
        })
    }

    /// Reject invalid editor state before replacing any part of the visible draft.
    pub fn restore_draft(&self, draft: EditorDraft) -> bool {
        let Some(current) = draft.current.snapshot() else { return false };
        let Some(undo) = draft.undo.into_iter().map(Frame::snapshot).collect::<Option<Vec<_>>>() else {
            return false;
        };
        self.with(|core| {
            core.set_text("");
            core.undo_stack.clear();
            for snapshot in undo {
                core.undo_stack.push(&snapshot);
            }
            core.state = current.state;
            core.pastes = current.pastes;
            core.paste_counter = current.paste_counter;
            core.emit_change();
        });
        true
    }

    /// Unlike set_text, a cancelled or transferred draft must not remain undoable here.
    pub fn discard_draft(&self) {
        self.with(|core| {
            core.set_text("");
            core.undo_stack.clear();
        });
    }
}
