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

fn has_valid_common_fields(object: &Map<String, Value>) -> bool {
    let optional = |key: &str, check: fn(&Value) -> bool| object.get(key).is_none_or(check);
    optional("id", |value| value.is_null() || value.is_string())
        && optional("format", Value::is_string)
        && optional("index", Value::is_number)
}

/// Whether a stored `detail` is a well-formed `reasoning_details` entry.
fn is_reasoning_detail(detail: &Value) -> bool {
    let Some(object) = detail.as_object() else { return false };
    let optional = |key: &str, check: fn(&Value) -> bool| object.get(key).is_none_or(check);
    has_valid_common_fields(object)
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

/// Validate a streamed `reasoning_details` wire delta. Signature-only `reasoning.text` deltas (`text`
/// omitted or `null`, as OpenRouter and Bifrost send Claude's final signature chunk) get `text: ""`.
pub(super) fn parse_reasoning_detail(detail: &Value) -> Option<Value> {
    if is_reasoning_detail(detail) {
        return Some(detail.clone());
    }
    let object = detail.as_object()?;
    let signature_only = has_valid_common_fields(object)
        && object.get("type").and_then(Value::as_str) == Some("reasoning.text")
        && object.get("text").is_none_or(Value::is_null)
        && object.get("signature").and_then(Value::as_str).is_some_and(|signature| !signature.is_empty());
    signature_only.then(|| {
        let mut normalized = object.clone();
        normalized.insert("text".into(), Value::String(String::new()));
        Value::Object(normalized)
    })
}

/// Deltas of one entry share a type and, when both carry one, an `index`.
fn same_entry(last: &Value, detail: &Value) -> bool {
    let index = |value: &Value| value.get("index").and_then(Value::as_f64);
    last["type"] == detail["type"]
        && match (index(last), index(detail)) {
            (Some(last), Some(index)) => last == index,
            _ => true,
        }
}

/// Append a streamed detail, merging consecutive text or summary deltas of the same entry.
/// Entries with a different `index` and encrypted entries stay discrete.
pub(super) fn append_reasoning_detail(details: &mut Vec<Value>, detail: &Value) {
    let kind = detail["type"].as_str().unwrap_or_default();
    let field = match kind {
        "reasoning.text" => Some("text"),
        "reasoning.summary" => Some("summary"),
        _ => None,
    };
    if let (Some(field), Some(last)) = (field, details.last_mut())
        && same_entry(last, detail)
    {
        let addition = detail[field].as_str().unwrap_or_default();
        let merged = format!("{}{addition}", last[field].as_str().unwrap_or_default());
        last[field] = Value::String(merged);
        // `signature` and `format` fill when empty, `id` and `index` only when absent.
        let empty = |value: &Value| value.is_null() || value.as_str() == Some("");
        let keys: &[(&str, bool)] = &[("signature", true), ("id", false), ("format", true), ("index", false)];
        for (key, fill_empty) in keys {
            let missing = if *fill_empty { empty(&last[*key]) } else { last[*key].is_null() };
            let signed = *key != "signature" || (kind == "reasoning.text" && !empty(&detail[*key]));
            if signed && missing && !detail[*key].is_null() {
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
