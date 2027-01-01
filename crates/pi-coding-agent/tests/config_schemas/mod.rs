//! The published configuration schemas in `crates/pi-coding-agent/schemas/` (upstream
//! `test/config-schemas.test.ts`). Set `PI_UPDATE_SNAPSHOTS=1` to rewrite the generated files.

mod coverage;
mod settings;

use std::path::{Path, PathBuf};

use pi_coding_agent::appearance::parse_appearance;
use pi_coding_agent::config_schemas::{SCHEMA_FILES, render_generated_schemas, schema_url};
use pi_coding_agent::keybindings::keybindings_for;
use pi_coding_agent::theme::THEME_SCHEMA_URL;
use pi_mcp::config::{McpOAuthConfig, ProviderAuth};
use pi_mcp::types::McpProtocolMode;
use pi_mcp::{McpExposure, McpLifecycle, McpServerConfig};
use pi_tui::keys::Key;
use serde_json::{Map, Value, json};

use coverage::unnamed_keys;

fn schemas_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("schemas")
}

pub(crate) fn read_schema(file: &str) -> Value {
    let text = std::fs::read_to_string(schemas_dir().join(file)).unwrap_or_else(|error| panic!("{file}: {error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{file}: {error}"))
}

#[test]
fn generated_schemas_match_the_rust_source() {
    let update = std::env::var("PI_UPDATE_SNAPSHOTS").is_ok_and(|value| value == "1");
    let mut stale = Vec::new();
    for (file, rendered) in render_generated_schemas() {
        let path = schemas_dir().join(file);
        if update {
            std::fs::write(&path, &rendered).expect("write schema");
        } else if std::fs::read_to_string(&path).ok().as_deref() != Some(rendered.as_str()) {
            stale.push(file);
        }
    }
    assert!(stale.is_empty(), "stale schemas (PI_UPDATE_SNAPSHOTS=1 rewrites them): {stale:?}");
}

#[test]
fn every_schema_has_its_published_id() {
    let mut files: Vec<String> = std::fs::read_dir(schemas_dir())
        .expect("schemas dir")
        .map(|entry| entry.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    let mut expected: Vec<String> = SCHEMA_FILES.iter().map(|file| file.to_string()).collect();
    expected.sort();
    assert_eq!(files, expected);
    for file in SCHEMA_FILES {
        let schema = read_schema(file);
        assert_eq!(schema["$schema"], "https://json-schema.org/draft/2020-12/schema", "{file}");
        assert_eq!(schema["$id"], schema_url(file), "{file}");
        assert_eq!(schema["properties"]["$schema"]["type"], "string", "{file} allows $schema");
    }
    assert_eq!(THEME_SCHEMA_URL, schema_url("theme.schema.json"));
    assert_eq!(schema_url("settings.schema.json"), "https://pi-rust.com/schemas/settings.schema.json");
}

#[test]
fn builtin_themes_match_the_theme_schema() {
    let schema = read_schema("theme.schema.json");
    let builtin = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/theme/builtin");
    let mut checked = 0;
    for entry in std::fs::read_dir(builtin).expect("builtin themes") {
        let path = entry.expect("entry").path();
        let theme: Value = serde_json::from_str(&std::fs::read_to_string(&path).expect("read")).expect("parse");
        assert_eq!(theme["$schema"], THEME_SCHEMA_URL, "{}", path.display());
        let errors = pi_schema::schema_errors(&schema, &theme);
        assert!(errors.is_empty(), "{}: {errors:?}", path.display());
        checked += 1;
    }
    assert!(checked >= 2);
}

/// The base key of a key id without its modifiers, as the keybinding pattern reads it.
fn base_key(key: &str) -> &str {
    let mut rest = key;
    while let Some(stripped) =
        ["ctrl+", "shift+", "alt+", "super+"].iter().find_map(|modifier| rest.strip_prefix(modifier))
    {
        rest = stripped;
    }
    rest
}

#[test]
fn default_keybindings_match_the_keybindings_schema() {
    let schema = read_schema("keybindings.schema.json");
    let properties = schema["properties"].as_object().expect("properties");
    for (platform, windows) in [("linux", false), ("darwin", false), ("win32", true)] {
        let mut document = Map::new();
        for (id, definition) in keybindings_for(platform, windows).iter() {
            assert!(properties.contains_key(id), "{id} is not in keybindings.schema.json");
            for key in &definition.default_keys {
                let base = base_key(key);
                let single = base.len() == 1 && base.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit());
                assert!(single || Key::NAMED.contains(&base), "{platform} {id}: {key} does not match the key pattern");
            }
            document.insert(id.to_string(), json!(definition.default_keys));
        }
        let errors = pi_schema::schema_errors(&schema, &Value::Object(document));
        assert!(errors.is_empty(), "{platform}: {errors:?}");
    }
}

const DOCUMENTED_APPEARANCE: &str = r##"{
  "$schema": "https://pi-rust.com/schemas/appearance.schema.json",
  "logo": { "pixels": ["ttt.", "l.t.", "ll.r", "l..r"], "colors": { "t": "#DE5E28", "l": "#A33B1A", "r": "#E6984F" } },
  "wordmark": { "text": "Pi", "colors": ["#DE5E28", "#E6984F"] },
  "header": { "showLogo": true, "showVersion": true, "showHints": true }
}"##;

#[test]
fn appearance_schema_matches_the_appearance_parser() {
    let schema = read_schema("appearance.schema.json");
    let documented: Value = serde_json::from_str(DOCUMENTED_APPEARANCE).expect("json");
    parse_appearance(DOCUMENTED_APPEARANCE).expect("pi accepts the documented appearance");
    assert!(unnamed_keys(&schema, &documented).is_empty());
    assert_eq!(pi_schema::schema_errors(&schema, &documented), Vec::<String>::new());

    let nulls = json!({ "logo": null, "wordmark": { "text": null }, "header": { "showHints": null } });
    parse_appearance(&nulls.to_string()).expect("pi accepts null fields");
    assert!(pi_schema::check(&schema, &nulls));

    for invalid in [
        json!({ "logo": { "size": 2 } }),
        json!({ "theme": "dark" }),
        json!({ "wordmark": { "colors": [] } }),
        json!({ "logo": { "pixels": ["ab", "a", "a", "a", "a", "a", "a", "a", "a"] } }),
    ] {
        assert!(parse_appearance(&invalid.to_string()).is_err(), "pi accepts {invalid}");
        assert!(!pi_schema::check(&schema, &invalid), "appearance.schema.json accepts {invalid}");
    }
}

/// Every field set, without `..Default::default()`, so a new field does not compile until it is here.
fn every_mcp_field() -> McpServerConfig {
    McpServerConfig {
        kind: Some("http".into()),
        command: Some("server".into()),
        args: Some(vec!["--stdio".into()]),
        env: Some(Map::from_iter([("TOKEN".into(), json!("x"))])),
        cwd: Some("/tmp".into()),
        url: Some("https://mcp.example/mcp".into()),
        headers: Some(Map::from_iter([("Authorization".into(), json!("Bearer x"))])),
        oauth: Some(McpOAuthConfig {
            client_id: Some("id".into()),
            client_secret: Some("${SECRET}".into()),
            callback_port: Some(8080),
            callback_url: Some("http://localhost:8080/oauth/callback".into()),
            scope: Some("read".into()),
            client_name: Some("pi".into()),
            client_registration: Some("dcr".into()),
            auth_server_metadata_url: Some("https://auth.example/.well-known/oauth-authorization-server".into()),
        }),
        auth: Some(ProviderAuth { provider: "github-copilot".into() }),
        exposure: Some(McpExposure::Deferred),
        description: Some("Docs".into()),
        tool_exposure: Some(Map::from_iter([("search_*".into(), json!("direct"))])),
        enabled: Some(true),
        timeout: Some(60.0),
        protocol: Some(McpProtocolMode::Stateless),
        lifecycle: Some(McpLifecycle::Lazy),
        extra: Map::new(),
    }
}

#[test]
fn mcp_schema_names_every_server_field() {
    let schema = read_schema("mcp.schema.json");
    let document = json!({
        "$schema": schema_url("mcp.schema.json"),
        "autoEnableCodemode": false,
        "lifecycle": "lazy",
        "mcpServers": { "docs": every_mcp_field() },
    });
    let missing = unnamed_keys(&schema, &document);
    assert!(missing.is_empty(), "mcp.schema.json does not name {missing:?}");
    assert_eq!(pi_schema::schema_errors(&schema, &document), Vec::<String>::new());
    let invalid = json!({ "mcpServers": { "docs": { "url": "https://x", "exposure": "public" } } });
    assert!(!pi_schema::check(&schema, &invalid));
}
