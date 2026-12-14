//! HTTP headers that MCP 2026-07-28 mirrors from the request body: `Mcp-Method`, `Mcp-Name`, and
//! `Mcp-Param-*` for tool arguments a tool's input schema marks with `x-mcp-header`.

use std::collections::HashSet;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value};

/// One tool argument mirrored into a header: the `properties` path to it and the header name part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolHeaderBinding {
    pub path: Vec<String>,
    pub header: String,
}

/// A tool's header bindings, or why its `x-mcp-header` annotations are invalid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolHeaderBindings {
    Valid(Vec<ToolHeaderBinding>),
    Invalid(String),
}

pub type HttpHeaders = Vec<(String, String)>;

const HEADER_ANNOTATION: &str = "x-mcp-header";
const PRIMITIVE_TYPES: [&str; 3] = ["string", "integer", "boolean"];
// Input schemas come from the server; deeper nesting is not worth walking.
const MAX_SCHEMA_DEPTH: usize = 64;
// Keywords whose values are instance data, not schemas, so an `x-mcp-header` key in them is no annotation.
const DATA_KEYWORDS: [&str; 4] = ["const", "default", "enum", "examples"];

fn is_base64_sentinel(value: &str) -> bool {
    value.len() >= 11 && value.starts_with("=?base64?") && value.ends_with("?=")
}

// RFC 9110 token characters.
fn is_header_token(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
}

/// A header value for `value`: as is when it is plain ASCII without leading or trailing whitespace,
/// otherwise Base64 of its UTF-8 in the `=?base64?…?=` form. Values that look like that form are
/// encoded too, so they are not mistaken for it.
pub fn encode_header_value(value: &str) -> String {
    let plain =
        value == value.trim() && !is_base64_sentinel(value) && value.bytes().all(|byte| (0x20..=0x7e).contains(&byte));
    if plain { value.to_string() } else { format!("=?base64?{}?=", STANDARD.encode(value.as_bytes())) }
}

/// `Mcp-Method`, and `Mcp-Name` for the methods that name a tool, prompt, or resource.
pub fn standard_request_headers(method: &str, params: Option<&Value>) -> HttpHeaders {
    let mut headers = vec![("Mcp-Method".to_string(), method.to_string())];
    let key = match method {
        "resources/read" => Some("uri"),
        "tools/call" | "prompts/get" => Some("name"),
        _ => None,
    };
    if let Some(name) = key.and_then(|key| params?.get(key)?.as_str()) {
        headers.push(("Mcp-Name".into(), encode_header_value(name)));
    }
    headers
}

struct Walk {
    bindings: Vec<ToolHeaderBinding>,
    seen: HashSet<String>,
    problem: Option<String>,
}

impl Walk {
    fn visit(&mut self, schema: &Value, path: Option<Vec<String>>, depth: usize) {
        if self.problem.is_some() || depth > MAX_SCHEMA_DEPTH {
            return;
        }
        let schema = match schema {
            Value::Array(items) => {
                for item in items {
                    self.visit(item, None, depth + 1);
                }
                return;
            }
            Value::Object(schema) => schema,
            _ => return,
        };
        if schema.contains_key(HEADER_ANNOTATION) {
            let Some(path) = &path else {
                self.problem = Some(format!("{HEADER_ANNOTATION} outside of nested properties"));
                return;
            };
            match read_annotation(schema, &self.seen) {
                Ok(header) => {
                    self.seen.insert(header.to_ascii_lowercase());
                    self.bindings.push(ToolHeaderBinding { path: path.clone(), header });
                }
                Err(reason) => {
                    self.problem = Some(reason);
                    return;
                }
            }
        }
        for (key, value) in schema {
            match (key.as_str(), &path, value) {
                ("properties", Some(path), Value::Object(properties)) => {
                    for (name, property) in properties {
                        let mut nested = path.clone();
                        nested.push(name.clone());
                        self.visit(property, Some(nested), depth + 1);
                    }
                }
                (key, _, _) if key != HEADER_ANNOTATION && !DATA_KEYWORDS.contains(&key) => {
                    self.visit(value, None, depth + 1);
                }
                _ => {}
            }
        }
    }
}

/// The arguments a tool mirrors into headers (wire input). Annotations are valid only on `string`,
/// `integer`, and `boolean` properties reached from the schema root through `properties` alone, with
/// non-empty token names that are unique ignoring case. Clients on HTTP exclude tools with an invalid
/// annotation.
pub fn tool_header_bindings(input_schema: &Value) -> ToolHeaderBindings {
    let mut walk = Walk { bindings: Vec::new(), seen: HashSet::new(), problem: None };
    let empty = Map::new();
    let schema = input_schema.as_object().unwrap_or(&empty);
    if let Some(Value::Object(properties)) = schema.get("properties") {
        for (name, property) in properties {
            walk.visit(property, Some(vec![name.clone()]), 1);
        }
    }
    for (key, value) in schema {
        if key == HEADER_ANNOTATION {
            walk.problem.get_or_insert_with(|| format!("{HEADER_ANNOTATION} on the schema root"));
        } else if key != "properties" && !DATA_KEYWORDS.contains(&key.as_str()) {
            walk.visit(value, None, 1);
        }
    }
    match walk.problem {
        Some(reason) => ToolHeaderBindings::Invalid(reason),
        None => ToolHeaderBindings::Valid(walk.bindings),
    }
}

/// The header name of a property's annotation, or why the annotation is invalid.
fn read_annotation(schema: &Map<String, Value>, seen: &HashSet<String>) -> Result<String, String> {
    let invalid = |reason: String| format!("{HEADER_ANNOTATION} {reason}");
    let header = match schema.get(HEADER_ANNOTATION) {
        Some(Value::String(header)) if !header.is_empty() => header,
        _ => return Err(invalid("must be a non-empty string".into())),
    };
    if !is_header_token(header) {
        return Err(invalid(format!("\"{header}\" is not a valid header name")));
    }
    if seen.contains(&header.to_ascii_lowercase()) {
        return Err(invalid(format!("\"{header}\" is not unique")));
    }
    let types: Vec<&Value> = match schema.get("type") {
        Some(Value::Array(types)) => types.iter().filter(|kind| *kind != "null").collect(),
        kind => vec![kind.unwrap_or(&Value::Null)],
    };
    let primitive = matches!(types.as_slice(), [Value::String(kind)] if PRIMITIVE_TYPES.contains(&kind.as_str()));
    if !primitive {
        return Err(invalid(format!("\"{header}\" must be on a string, integer, or boolean property")));
    }
    Ok(header.clone())
}

/// `Mcp-Param-*` headers for a tool call. Arguments that are absent, null, or not primitive get no header.
pub fn tool_param_headers(bindings: &[ToolHeaderBinding], args: Option<&Value>) -> HttpHeaders {
    let mut headers = Vec::new();
    for binding in bindings {
        let value = binding.path.iter().try_fold(args, |value, key| Some(value?.as_object()?.get(key)));
        if let Some(encoded) = value.flatten().and_then(param_header_value) {
            headers.push((format!("Mcp-Param-{}", binding.header), encoded));
        }
    }
    headers
}

fn param_header_value(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(encode_header_value(text)),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Number(number) if number.is_i64() || number.is_u64() => Some(number.to_string()),
        Value::Number(number) => {
            let float = number.as_f64()?;
            (float.is_finite() && float.fract() == 0.0 && float.abs() < 1e15).then(|| format!("{}", float as i64))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn binding(path: &[&str], header: &str) -> ToolHeaderBinding {
        ToolHeaderBinding { path: path.iter().map(|part| part.to_string()).collect(), header: header.into() }
    }

    // The examples of the 2026-07-28 Streamable HTTP spec.
    #[test]
    fn encodes_header_values() {
        for (value, encoded) in [
            ("us-west1", "us-west1"),
            ("us west 1", "us west 1"),
            ("", ""),
            ("Hello, 世界", "=?base64?SGVsbG8sIOS4lueVjA==?="),
            (" padded ", "=?base64?IHBhZGRlZCA=?="),
            ("line1\nline2", "=?base64?bGluZTEKbGluZTI=?="),
            ("\tindented", "=?base64?CWluZGVudGVk?="),
            ("=?base64?literal?=", "=?base64?PT9iYXNlNjQ/bGl0ZXJhbD89?="),
        ] {
            assert_eq!(encode_header_value(value), encoded, "{value:?}");
        }
    }

    #[test]
    fn names_the_method_and_the_tool_prompt_or_resource() {
        let headers = |method: &str, params: Value| standard_request_headers(method, Some(&params));
        let pairs = |pairs: &[(&str, &str)]| -> HttpHeaders {
            pairs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()
        };
        assert_eq!(headers("tools/list", json!({})), pairs(&[("Mcp-Method", "tools/list")]));
        assert_eq!(
            headers("tools/call", json!({ "name": "my-tool" })),
            pairs(&[("Mcp-Method", "tools/call"), ("Mcp-Name", "my-tool")])
        );
        assert_eq!(
            headers("prompts/get", json!({ "name": "greet" })),
            pairs(&[("Mcp-Method", "prompts/get"), ("Mcp-Name", "greet")])
        );
        assert_eq!(
            headers("resources/read", json!({ "uri": "file:///a%20b.txt" })),
            pairs(&[("Mcp-Method", "resources/read"), ("Mcp-Name", "file:///a%20b.txt")])
        );
        assert_eq!(headers("tools/call", json!({ "name": "café" }))[1].1, "=?base64?Y2Fmw6k=?=");
    }

    #[test]
    fn collects_annotations_reached_through_properties() {
        let schema = json!({
            "type": "object",
            "properties": {
                "region": { "type": "string", "x-mcp-header": "Region" },
                "options": {
                    "type": "object",
                    "properties": { "verbose": { "type": ["boolean", "null"], "x-mcp-header": "Verbose" } }
                },
                "count": { "type": "integer", "x-mcp-header": "Count" },
                "query": { "type": "string" }
            }
        });
        assert_eq!(
            tool_header_bindings(&schema),
            ToolHeaderBindings::Valid(vec![
                binding(&["region"], "Region"),
                binding(&["options", "verbose"], "Verbose"),
                binding(&["count"], "Count"),
            ])
        );
    }

    #[test]
    fn ignores_the_key_in_instance_data() {
        let schema = json!({
            "type": "object",
            "properties": { "config": { "type": "object", "default": { "x-mcp-header": "nope" } } }
        });
        assert_eq!(tool_header_bindings(&schema), ToolHeaderBindings::Valid(Vec::new()));
    }

    // The invalid tools of the conformance scenario `http-invalid-tool-headers`.
    #[test]
    fn rejects_invalid_annotations() {
        let cases = [
            ("empty", json!({ "value": { "type": "string", "x-mcp-header": "" } })),
            ("object", json!({ "data": { "type": "object", "x-mcp-header": "Data" } })),
            ("array", json!({ "items": { "type": "array", "items": { "type": "string" }, "x-mcp-header": "Items" } })),
            ("null", json!({ "nil": { "type": "null", "x-mcp-header": "Nil" } })),
            ("number", json!({ "ratio": { "type": "number", "x-mcp-header": "Ratio" } })),
            ("untyped", json!({ "value": { "x-mcp-header": "Value" } })),
            (
                "duplicate",
                json!({ "field1": { "type": "string", "x-mcp-header": "Region" }, "field2": { "type": "string", "x-mcp-header": "Region" } }),
            ),
            (
                "duplicate ignoring case",
                json!({ "field1": { "type": "string", "x-mcp-header": "MyField" }, "field2": { "type": "string", "x-mcp-header": "myfield" } }),
            ),
            ("space", json!({ "value": { "type": "string", "x-mcp-header": "My Region" } })),
            ("colon", json!({ "value": { "type": "string", "x-mcp-header": "Region:Primary" } })),
            ("non-ASCII", json!({ "value": { "type": "string", "x-mcp-header": "Région" } })),
            ("control character", json!({ "value": { "type": "string", "x-mcp-header": "Region\t1" } })),
            (
                "array items",
                json!({ "list": { "type": "array", "items": { "type": "string", "x-mcp-header": "Item" } } }),
            ),
            ("composition", json!({ "value": { "anyOf": [{ "type": "string", "x-mcp-header": "Value" }] } })),
        ];
        for (case, properties) in cases {
            let schema = json!({ "type": "object", "properties": properties });
            assert!(matches!(tool_header_bindings(&schema), ToolHeaderBindings::Invalid(_)), "{case}");
        }
    }

    #[test]
    fn rejects_annotations_in_definitions_and_on_the_root() {
        let defs = json!({ "type": "object", "$defs": { "id": { "type": "string", "x-mcp-header": "Id" } } });
        assert!(matches!(tool_header_bindings(&defs), ToolHeaderBindings::Invalid(_)));
        let root = json!({ "type": "object", "x-mcp-header": "Root" });
        assert!(matches!(tool_header_bindings(&root), ToolHeaderBindings::Invalid(_)));
    }

    fn param_bindings() -> Vec<ToolHeaderBinding> {
        vec![
            binding(&["region"], "Region"),
            binding(&["priority"], "Priority"),
            binding(&["verbose"], "Verbose"),
            binding(&["options", "mode"], "Mode"),
        ]
    }

    #[test]
    fn mirrors_strings_integers_and_booleans() {
        let args = json!({ "region": " us-west1", "priority": 42, "verbose": false, "options": { "mode": "fast" } });
        let expected: HttpHeaders = [
            ("Mcp-Param-Region", "=?base64?IHVzLXdlc3Qx?="),
            ("Mcp-Param-Priority", "42"),
            ("Mcp-Param-Verbose", "false"),
            ("Mcp-Param-Mode", "fast"),
        ]
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
        assert_eq!(tool_param_headers(&param_bindings(), Some(&args)), expected);
    }

    #[test]
    fn omits_absent_null_and_non_primitive_values() {
        let args = json!({ "region": null, "priority": 1.5, "options": "flat" });
        assert!(tool_param_headers(&param_bindings(), Some(&args)).is_empty());
        assert!(tool_param_headers(&param_bindings(), None).is_empty());
    }
}
