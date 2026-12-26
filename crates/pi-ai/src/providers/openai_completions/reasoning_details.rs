//! OpenRouter-style `reasoning_details`: validated, merged while streaming,
//! stored as the thinking signature, and replayed on later turns.

use serde_json::{Map, Value};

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

pub(super) fn parse_reasoning_details(signature: Option<&str>) -> Option<Vec<Value>> {
    let parsed: Value = serde_json::from_str(signature?).ok()?;
    let details = parsed.as_array()?;
    (!details.is_empty() && details.iter().all(is_reasoning_detail)).then(|| details.clone())
}

/// Older sessions stored one encrypted detail in a tool call's `thoughtSignature`.
pub(super) fn parse_legacy_encrypted_detail(signature: Option<&str>) -> Option<Value> {
    let parsed: Value = serde_json::from_str(signature?).ok()?;
    let valid = is_reasoning_detail(&parsed)
        && parsed["type"] == "reasoning.encrypted"
        && parsed["id"].as_str().is_some_and(|id| !id.is_empty())
        && parsed["data"].as_str().is_some_and(|data| !data.is_empty());
    valid.then_some(parsed)
}
