//! JSON Schemas of the configuration files (upstream `scripts/generate-schemas.ts`), published at
//! <https://pi-rust.com/schemas/> from `crates/pi-coding-agent/schemas/`. Keybindings, themes, and
//! models are rendered from the Rust tables. The settings, appearance, and MCP schemas are kept by
//! hand, and the `config_schemas` tests check them against the Rust types.

use pi_tui::keys::Key;
use serde_json::{Map, Value, json};

use crate::keybindings::keybindings_for;
use crate::theme::theme_json_schema;

pub const SCHEMA_BASE_URL: &str = "https://pi-rust.com/schemas";
const SCHEMA_DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";
const GENERATED_COMMENT: &str = "Generated from the Rust source. Do not edit it by hand; run PI_UPDATE_SNAPSHOTS=1 cargo test -p pi-coding-agent config_schemas.";

/// Every published schema file in `schemas/`.
pub const SCHEMA_FILES: [&str; 6] = [
    "settings.schema.json",
    "models.schema.json",
    "keybindings.schema.json",
    "theme.schema.json",
    "appearance.schema.json",
    "mcp.schema.json",
];

/// The published URL of a schema file, which is also its `$id`.
pub fn schema_url(file: &str) -> String {
    format!("{SCHEMA_BASE_URL}/{file}")
}

/// The file name and text of each schema rendered from the Rust source.
pub fn render_generated_schemas() -> Vec<(&'static str, String)> {
    vec![
        ("models.schema.json", pi_ai::MODELS_SCHEMA_JSON.to_string()),
        ("keybindings.schema.json", render_document("keybindings.schema.json", keybindings_schema())),
        ("theme.schema.json", render_document("theme.schema.json", theme_json_schema())),
    ]
}

fn render_document(file: &str, schema: Value) -> String {
    let mut document = Map::new();
    document.insert("$schema".into(), SCHEMA_DRAFT.into());
    document.insert("$id".into(), schema_url(file).into());
    document.insert("$comment".into(), GENERATED_COMMENT.into());
    if let Value::Object(fields) = schema {
        document.extend(fields);
    }
    let mut text = serde_json::to_string_pretty(&Value::Object(document)).expect("a schema serializes");
    text.push('\n');
    text
}

/// A key id such as `ctrl+shift+p` (upstream `KeyIdSchema`). The escapes are those of upstream so
/// the pattern stays valid in Unicode-mode ECMAScript regular expressions.
fn key_id_schema() -> Value {
    let escape = |name: &str| {
        name.chars().fold(String::new(), |mut escaped, ch| {
            if "\\^$.*+?()[]{}|".contains(ch) {
                escaped.push('\\');
            }
            escaped.push(ch);
            escaped
        })
    };
    let modifiers = ["ctrl", "shift", "alt", "super"].join("|");
    let duplicates =
        ["ctrl", "shift", "alt", "super"].map(|modifier| format!("{modifier}\\+.*{modifier}\\+")).join("|");
    let named = Key::NAMED.iter().map(|name| escape(name)).collect::<Vec<_>>().join("|");
    let pattern = format!("^(?!.*(?:{duplicates}))(?:(?:{modifiers})\\+){{0,4}}(?:[a-z0-9]|{named})$");
    json!({
        "type": "string",
        "pattern": pattern,
        "description": "Key identifier with optional ctrl, shift, alt, or super modifiers.",
    })
}

/// `keybindings.json`: every keybinding id with its description (upstream `KeybindingsSchema`).
/// The ids and descriptions are the same on every platform; only the default keys differ.
fn keybindings_schema() -> Value {
    let mut properties = Map::new();
    properties.insert("$schema".into(), json!({ "type": "string" }));
    for (id, definition) in keybindings_for("linux", false).iter() {
        let mut value = json!({ "$ref": "#/$defs/KeybindingValue" });
        if let Some(description) = &definition.description {
            value["description"] = description.as_str().into();
        }
        properties.insert(id.to_string(), value);
    }
    json!({
        "type": "object",
        "properties": properties,
        "additionalProperties": { "$ref": "#/$defs/KeybindingValue" },
        "$defs": {
            "KeybindingValue": { "anyOf": [key_id_schema(), { "type": "array", "items": key_id_schema() }] },
        },
    })
}
