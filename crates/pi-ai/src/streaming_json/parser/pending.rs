//! Showing the unterminated number or literal at the end of the text in snapshots.

use serde_json::Value;

use super::{Scalar, Slot, StreamingJsonParser};
use crate::streaming_json::scalars::pending_scalar_value;
use crate::streaming_json::{JsonPath, value_at};

// An unterminated number longer than this is not shown until it ends, so `snapshot()` stays cheap.
const MAX_PENDING_SCALAR_LENGTH: usize = 64;

/// Where a snapshot shows the unterminated scalar, so the next piece can take it out again.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Overlay {
    Root,
    Element(JsonPath),
    /// The member the scalar replaced, if the key was already there.
    Member(JsonPath, String, Option<Value>),
}

/// An unterminated scalar to show, and the container slot it goes in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Pending {
    Root(Value),
    Element(JsonPath, usize, Value),
    Member(JsonPath, String, Value),
}

/// Show `pending` in `value`. `None` when its container is not where the parser placed it.
pub(crate) fn show(value: &mut Option<Value>, pending: &Pending) -> Option<Overlay> {
    match pending {
        Pending::Root(scalar) => {
            *value = Some(scalar.clone());
            Some(Overlay::Root)
        }
        Pending::Element(path, index, scalar) => match value_at(value, path) {
            Some(Value::Array(items)) if *index == items.len() => {
                items.push(scalar.clone());
                Some(Overlay::Element(path.clone()))
            }
            _ => None,
        },
        Pending::Member(path, key, scalar) => match value_at(value, path) {
            Some(Value::Object(members)) => {
                let previous = members.insert(key.clone(), scalar.clone());
                Some(Overlay::Member(path.clone(), key.clone(), previous))
            }
            _ => None,
        },
    }
}

/// Take a shown scalar out of `value` again.
pub(crate) fn hide(value: &mut Option<Value>, overlay: &Overlay) {
    match overlay {
        Overlay::Root => *value = None,
        Overlay::Element(path) => {
            if let Some(Value::Array(items)) = value_at(value, path) {
                items.pop();
            }
        }
        Overlay::Member(path, key, previous) => {
            if let Some(Value::Object(members)) = value_at(value, path) {
                match previous {
                    Some(previous) => members.insert(key.clone(), previous.clone()),
                    None => members.shift_remove(key),
                };
            }
        }
    }
}

impl StreamingJsonParser {
    /// The unterminated scalar at the end of the text, if a snapshot shows it.
    fn pending(&self) -> Option<Pending> {
        let Some(Scalar { token, slot: Some(slot) }) = &self.scalar else { return None };
        if token.len() > MAX_PENDING_SCALAR_LENGTH {
            return None;
        }
        let scalar = pending_scalar_value(token)?;
        if let Slot::Root = slot {
            return Some(Pending::Root(scalar));
        }
        let path = self.stack.last().filter(|frame| frame.own.is_none()).and_then(|frame| frame.path.clone())?;
        match slot {
            Slot::Element(index) => Some(Pending::Element(path, *index, scalar)),
            Slot::Member(key) => Some(Pending::Member(path, key.clone(), scalar)),
            Slot::Root => None,
        }
    }

    /// Show the unterminated scalar at the end of the text in `value` until the next piece.
    /// Returns what it showed, for copies of the value that follow the same pieces.
    pub(super) fn show_pending_scalar(&mut self) -> Option<Pending> {
        let pending = self.pending()?;
        self.overlay = show(&mut self.value, &pending);
        self.overlay.is_some().then_some(pending)
    }

    pub(super) fn hide_pending_scalar(&mut self) {
        self.shown = false;
        if let Some(overlay) = self.overlay.take() {
            hide(&mut self.value, &overlay);
        }
    }
}
