//! Reasoning replay data of Chat Completions: the reasoning fields, OpenRouter-style
//! `reasoning_details` (validated and merged while streaming), GitHub Copilot's `reasoning_opaque`,
//! and how they are stored in a thinking block's `thinkingSignature`.

use serde_json::{Map, Value, json};

use super::convert::REASONING_FIELDS;

/// Replay data stored in `thinkingSignature`. Sessions keep every format ever written, so each
/// must stay decodable:
/// - `Field`: the field name itself, e.g. `reasoning_content`; the text is replayed in that field.
/// - `Details`: a JSON array of OpenRouter `reasoning_details`, replayed as is.
/// - `Opaque`: a JSON object `{ field?, reasoning_opaque }` with GitHub Copilot's opaque reasoning
///   state, replayed next to the text. No `field` means the opaque value came without text.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum ThinkingSignature {
    Field(&'static str),
    Details(Vec<Value>),
    Opaque { field: Option<&'static str>, opaque: String },
}

fn reasoning_field(field: &str) -> Option<&'static str> {
    REASONING_FIELDS.into_iter().find(|known| *known == field)
}

/// Decode a stored `thinkingSignature`; `None` when it is empty or not one of the known formats.
pub(super) fn decode_thinking_signature(signature: Option<&str>) -> Option<ThinkingSignature> {
    let signature = signature.filter(|signature| !signature.is_empty())?;
    if let Some(field) = reasoning_field(signature) {
        return Some(ThinkingSignature::Field(field));
    }
    // Only the JSON formats start with these characters; skip parsing anything else.
    match signature.as_bytes()[0] {
        b'[' => {
            let parsed: Value = serde_json::from_str(signature).ok()?;
            let details = parsed.as_array()?;
            (!details.is_empty() && details.iter().all(is_reasoning_detail))
                .then(|| ThinkingSignature::Details(details.clone()))
        }
        b'{' => {
            let parsed: Value = serde_json::from_str(signature).ok()?;
            let object = parsed.as_object()?;
            let opaque = object.get("reasoning_opaque").and_then(Value::as_str).filter(|opaque| !opaque.is_empty())?;
            let field = match object.get("field") {
                None => None,
                Some(field) => Some(reasoning_field(field.as_str()?)?),
            };
            Some(ThinkingSignature::Opaque { field, opaque: opaque.to_string() })
        }
        _ => None,
    }
}

/// Encode replay data for `thinkingSignature`, in the format [`decode_thinking_signature`] reads.
pub(super) fn encode_thinking_signature(signature: &ThinkingSignature) -> String {
    match signature {
        ThinkingSignature::Field(field) => (*field).to_string(),
        ThinkingSignature::Details(details) => Value::Array(details.clone()).to_string(),
        ThinkingSignature::Opaque { field, opaque } => {
            let mut object = Map::new();
            if let Some(field) = field {
                object.insert("field".into(), json!(field));
            }
            object.insert("reasoning_opaque".into(), json!(opaque));
            Value::Object(object).to_string()
        }
    }
}

/// Whether `detail` is a well-formed `reasoning_details` entry.
pub(super) fn is_reasoning_detail(detail: &Value) -> bool {
    let Some(object) = detail.as_object() else { return false };
    let optional = |key: &str, check: fn(&Value) -> bool| object.get(key).is_none_or(check);
    let common = optional("id", |value| value.is_null() || value.is_string())
        && optional("format", Value::is_string)
        && optional("index", Value::is_number);
    common
        && match object.get("type").and_then(Value::as_str) {
            Some("reasoning.summary") => object.get("summary").is_some_and(Value::is_string),
            Some("reasoning.encrypted") => object.get("data").is_some_and(Value::is_string),
            Some("reasoning.text") => {
                object.get("text").is_some_and(Value::is_string)
                    && optional("signature", |value| value.is_null() || value.is_string())
            }
            _ => false,
        }
}

/// Append a streamed detail, merging consecutive text or summary deltas.
pub(super) fn append_reasoning_detail(details: &mut Vec<Value>, detail: &Value) {
    let kind = detail["type"].as_str().unwrap_or_default();
    let field = match kind {
        "reasoning.text" => Some("text"),
        "reasoning.summary" => Some("summary"),
        _ => None,
    };
    if let (Some(field), Some(last)) = (field, details.last_mut())
        && last["type"] == kind
    {
        let addition = detail[field].as_str().unwrap_or_default();
        let merged = format!("{}{addition}", last[field].as_str().unwrap_or_default());
        last[field] = Value::String(merged);
        // `signature` and `format` fill when empty, `id` and `index` only when absent.
        let empty = |value: &Value| value.is_null() || value.as_str() == Some("");
        let keys: &[(&str, bool)] = &[("signature", true), ("id", false), ("format", true), ("index", false)];
        for (key, fill_empty) in keys {
            let missing = if *fill_empty { empty(&last[*key]) } else { last[*key].is_null() };
            if (*key != "signature" || kind == "reasoning.text") && missing && !detail[*key].is_null() {
                last[*key] = detail[*key].clone();
            }
        }
        return;
    }
    details.push(detail.clone());
}

/// Older sessions stored one encrypted detail in a tool call's `thoughtSignature`.
pub(super) fn parse_legacy_encrypted_detail(signature: Option<&str>) -> Option<Value> {
    let parsed: Value = serde_json::from_str(signature.filter(|signature| signature.starts_with('{'))?).ok()?;
    let valid = is_reasoning_detail(&parsed)
        && parsed["type"] == "reasoning.encrypted"
        && parsed["id"].as_str().is_some_and(|id| !id.is_empty())
        && parsed["data"].as_str().is_some_and(|data| !data.is_empty());
    valid.then_some(parsed)
}
