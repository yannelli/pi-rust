//! Checks that a schema names every object key of a value, so a Rust field without a schema
//! property fails the test.

use serde_json::Value;

fn resolve<'a>(root: &'a Value, schema: &'a Value) -> &'a Value {
    match schema.get("$ref").and_then(Value::as_str).and_then(|reference| reference.strip_prefix("#/$defs/")) {
        Some(name) => &root["$defs"][name],
        None => schema,
    }
}

/// The schema and its `anyOf` branches, with references followed.
fn branches<'a>(root: &'a Value, schema: &'a Value) -> Vec<&'a Value> {
    let schema = resolve(root, schema);
    let mut found = vec![schema];
    for branch in schema.get("anyOf").and_then(Value::as_array).into_iter().flatten() {
        found.extend(branches(root, branch));
    }
    found
}

/// The schema of `key` in an object schema; `None` when no branch allows the key.
fn property_schema<'a>(root: &'a Value, schema: &'a Value, key: &str) -> Option<Option<&'a Value>> {
    let objects: Vec<&Value> = branches(root, schema)
        .into_iter()
        .filter(|branch| branch.get("type") == Some(&Value::from("object")) || branch.get("properties").is_some())
        .collect();
    if objects.is_empty() {
        return Some(None);
    }
    for object in objects {
        if let Some(property) = object.get("properties").and_then(|properties| properties.get(key)) {
            return Some(Some(property));
        }
        let pattern = object.get("patternProperties").and_then(Value::as_object).and_then(|map| map.values().next());
        let additional = object.get("additionalProperties").filter(|value| value.is_object());
        if let Some(any) = pattern.or(additional) {
            return Some(Some(any));
        }
        let open =
            object.get("properties").is_none() && object.get("additionalProperties") != Some(&Value::Bool(false));
        if open {
            return Some(None);
        }
    }
    None
}

fn item_schemas<'a>(root: &'a Value, schema: &'a Value) -> Vec<&'a Value> {
    branches(root, schema).into_iter().filter_map(|branch| branch.get("items")).collect()
}

fn walk(root: &Value, schema: &Value, value: &Value, path: &str, missing: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let child_path = format!("{path}.{key}");
                match property_schema(root, schema, key) {
                    Some(Some(child_schema)) => walk(root, child_schema, child, &child_path, missing),
                    Some(None) => {}
                    None => missing.push(child_path),
                }
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                for item_schema in item_schemas(root, schema) {
                    walk(root, item_schema, item, &format!("{path}[{index}]"), missing);
                }
            }
        }
        _ => {}
    }
}

/// Paths such as `$.terminal.notifyOnFinish` of the keys in `value` that `root` does not name.
pub fn unnamed_keys(root: &Value, value: &Value) -> Vec<String> {
    let mut missing = Vec::new();
    walk(root, root, value, "$", &mut missing);
    missing
}
