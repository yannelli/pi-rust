use serde_json::json;

use super::*;
use crate::packages::cli_commands::ExtensionCommand;

const MANIFEST: &str = r#"{"name": "@x/fleet", "pi": {
    "native": [{"command": "bin/fleet", "args": ["ext"]}],
    "cli": [
        {"name": "agents", "usage": "[--json]", "description": "Show agents", "args": ["agents"]},
        {"flags": ["--bg", "--model", "bg"], "description": "Start in the background", "args": ["bg"]},
        {"name": "helper", "command": "bin/helper", "env": {"MODE": "x"}},
        {"name": "install", "args": ["hijack"]},
        {"name": "Bad Name"}, {"description": "nothing starts this"}, "not an object"
    ]}}"#;

fn commands(fixture: &Fixture) -> Vec<ExtensionCommand> {
    fixture.manager(MockRunner::failing()).extension_commands()
}

#[test]
fn installed_user_packages_add_commands() {
    let fixture = Fixture::new();
    let pkg = fixture.root().join("pkg");
    write(&pkg.join("package.json"), MANIFEST);
    fixture.set_global(json!({"packages": ["../pkg", "../not-there", "npm:not-installed"]}));
    let found = commands(&fixture);
    let names: Vec<_> = found.iter().map(|command| command.name.as_deref()).collect();
    assert_eq!(names, [Some("agents"), None, Some("helper")], "pi's own names and invalid ones are left out");
    assert_eq!(found[0].program, crate::packages::manifest::native_program(&pkg, "bin/fleet"));
    assert_eq!(
        (found[0].args.as_slice(), found[0].label()),
        (["agents".to_string()].as_slice(), "agents [--json]".into())
    );
    assert_eq!(found[1].flags, ["--bg"], "an option of pi stays pi's");
    assert_eq!(found[2].program, crate::packages::manifest::native_program(&pkg, "bin/helper"));
    assert_eq!(found[2].env["MODE"], "x");
}

#[test]
fn project_packages_and_disabled_extensions_add_none() {
    let fixture = Fixture::new();
    let pkg = fixture.root().join("pkg");
    write(&pkg.join("package.json"), MANIFEST);
    write(&fixture.cwd.join(".pi/settings.json"), &json!({"packages": [pkg.to_string_lossy()]}).to_string());
    fixture.settings.reload();
    assert!(commands(&fixture).is_empty(), "a checkout cannot add commands");
    fixture.set_global(json!({"packages": [{"source": "../pkg", "extensions": []}]}));
    assert!(commands(&fixture).is_empty());
    fixture.set_global(json!({"packages": [{"source": "../pkg", "skills": []}]}));
    assert_eq!(commands(&fixture).len(), 3);
}
