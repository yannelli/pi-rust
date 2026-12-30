//! Parity checks that compare source files and package manifests.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use super::parse::{const_array_entries, identifiers, long_flags, nested_settings_schemas, serde_fields};
use super::parse::{ts_members, ts_object_members};
use super::report::{Item, Section};
use super::scan::Lang;

const CODING_AGENT: &str = "packages/coding-agent/src";
const RUST_AGENT: &str = "crates/pi-coding-agent/src";

/// Run `fill` on a fresh section; an error becomes a skipped section with that reason.
pub fn build(id: &'static str, title: &'static str, fill: impl FnOnce(&mut Section) -> Result<(), String>) -> Section {
    let mut section = Section::new(id, title);
    match fill(&mut section) {
        Ok(()) => section,
        Err(reason) => Section::skipped(id, title, reason),
    }
}

pub fn read_upstream(upstream: &Path, rel: &str) -> Result<String, String> {
    std::fs::read_to_string(upstream.join(rel)).map_err(|_| format!("upstream file not found: {rel}"))
}

pub fn read_local(root: &Path, rel: &str) -> Result<String, String> {
    std::fs::read_to_string(root.join(rel)).map_err(|error| format!("{rel}: {error}"))
}

pub fn jsdiff(upstream: &Path, ported: &str) -> Section {
    const PACKAGE: &str = "packages/coding-agent/package.json";
    build("jsdiff", "Edit diff dependency", |section| {
        let text = read_upstream(upstream, PACKAGE)?;
        let manifest: serde_json::Value = serde_json::from_str(&text).map_err(|error| format!("{PACKAGE}: {error}"))?;
        section.notes.push(format!("pi-rust ports `diff@{ported}`."));
        match manifest.pointer("/dependencies/diff") {
            Some(value) => {
                let version =
                    value.as_str().ok_or_else(|| format!("dependencies.diff in {PACKAGE} is not a string"))?;
                if version != ported {
                    section.missing.push(Item::new(format!("diff@{version}")).detail("Compare the port with jsdiff."));
                }
            }
            None => section.extra.push(Item::new(format!("diff@{ported}")).detail("Upstream does not declare diff.")),
        }
        Ok(())
    })
}

/// Items only upstream, then items only in pi-rust.
pub fn diff(upstream: &BTreeSet<String>, local: &BTreeSet<String>) -> (Vec<Item>, Vec<Item>) {
    let only = |a: &BTreeSet<String>, b: &BTreeSet<String>| -> Vec<Item> {
        a.difference(b).map(|name| Item::new(name.as_str())).collect()
    };
    (only(upstream, local), only(local, upstream))
}

fn set(names: Vec<String>) -> BTreeSet<String> {
    names.into_iter().collect()
}

fn compare(section: &mut Section, upstream: &BTreeSet<String>, local: &BTreeSet<String>, what: &str) {
    section.notes.push(format!("Upstream has {} {what}; pi-rust has {}.", upstream.len(), local.len()));
    (section.missing, section.extra) = diff(upstream, local);
}

/// Every file with one of `extensions` under `dir`, recursively and in path order.
pub fn files_under(dir: &Path, extensions: &[&str]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| extensions.contains(&ext)) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// Top-level JSON files joined with the agent directory in upstream `config.ts` and pi-rust `config.rs`.
pub fn config_files(upstream: &Path, root: &Path) -> Section {
    build("configFiles", "Agent config files", |section| {
        let up = agent_json_files(&read_upstream(upstream, &format!("{CODING_AGENT}/config.ts"))?, "getAgentDir()");
        let local = agent_json_files(&read_local(root, &format!("{RUST_AGENT}/config.rs"))?, "agent_dir.join");
        compare(section, &up, &local, "JSON config files in the agent directory");
        Ok(())
    })
}

fn agent_json_files(text: &str, anchor: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        if !line.contains(anchor) || trimmed.starts_with("//") || trimmed.starts_with('*') {
            continue;
        }
        let mut rest = line;
        while let Some(start) = rest.find('"') {
            let after = &rest[start + 1..];
            let Some(end) = after.find('"') else { break };
            let value = &after[..end];
            if value.ends_with(".json") && !value.contains('/') && !value.contains('\\') {
                found.insert(value.to_string());
            }
            rest = &after[end + 1..];
        }
    }
    found
}

pub fn cli_flags(upstream: &Path, root: &Path) -> Section {
    build("cliFlags", "CLI flags", |section| {
        let up = long_flags(&read_upstream(upstream, &format!("{CODING_AGENT}/cli/args.ts"))?);
        let parser = read_local(root, &format!("{RUST_AGENT}/cli.rs"))?;
        let help = read_local(root, &format!("{RUST_AGENT}/cli_help.rs"))?;
        compare(section, &up, &long_flags(&format!("{parser}\n{help}")), "long flags");
        Ok(())
    })
}

pub fn settings(upstream: &Path, root: &Path) -> Section {
    build("settings", "Settings keys", |section| {
        let source = read_upstream(upstream, &format!("{CODING_AGENT}/core/settings-schema.ts"))?;
        let anchors = ["export const SettingsSchema", "export interface Settings", "export type Settings"];
        let (anchor, keys) =
            ts_members(&source, &anchors).ok_or("no Settings schema or interface found in settings-schema.ts")?;
        let rust = read_local(root, &format!("{RUST_AGENT}/settings/schema.rs"))?;
        let local = serde_fields(&rust, "Settings").ok_or("no `pub struct Settings` in settings/schema.rs")?;
        section.notes.push(format!("Upstream keys come from `{anchor}`."));
        let (mut keys, mut local) = (set(keys), set(local));
        let nested = NestedSettings { source: &source, rust: &rust };
        nested.add(anchor, "", &mut keys, &mut local, 0);
        compare(section, &keys, &local, "settings keys (top level and nested objects such as `terminal.*`)");
        Ok(())
    })
}

/// The nested settings objects of upstream `settings-schema.ts` and pi-rust `settings/schema.rs`.
struct NestedSettings<'a> {
    source: &'a str,
    rust: &'a str,
}

impl NestedSettings<'_> {
    /// Adds `<key>.<member>` for each upstream `<Name>SettingsSchema` object under `anchor` whose Rust
    /// struct `<Name>Settings` exists, then for the objects nested in it. pi-rust adds its own members
    /// to some of them, such as `terminal.notifyOnFinish`.
    fn add(&self, anchor: &str, prefix: &str, keys: &mut BTreeSet<String>, local: &mut BTreeSet<String>, depth: u8) {
        if depth > 2 {
            return;
        }
        for (key, schema) in nested_settings_schemas(self.source, anchor) {
            let schema_anchor = format!("const {schema} =");
            let struct_name = schema.trim_end_matches("Schema");
            let (Some(upstream), Some(fields)) =
                (ts_object_members(self.source, &schema_anchor), serde_fields(self.rust, struct_name))
            else {
                continue;
            };
            let path = format!("{prefix}{key}");
            keys.extend(upstream.iter().map(|member| format!("{path}.{member}")));
            local.extend(fields.iter().map(|member| format!("{path}.{member}")));
            self.add(&schema_anchor, &format!("{path}."), keys, local, depth + 1);
        }
    }
}

pub fn slash_commands(upstream: &Path, root: &Path) -> Section {
    build("slashCommands", "Slash commands", |section| {
        let source = read_upstream(upstream, &format!("{CODING_AGENT}/core/slash-commands.ts"))?;
        let up = const_array_entries(&source, "BUILTIN_SLASH_COMMANDS", Lang::Ts)
            .ok_or("no BUILTIN_SLASH_COMMANDS upstream")?;
        let dir = root.join(RUST_AGENT).join("interactive");
        let local = files_under(&dir, &["rs"])
            .iter()
            .filter_map(|path| std::fs::read_to_string(path).ok())
            .find_map(|text| const_array_entries(&text, "BUILTIN_SLASH_COMMANDS", Lang::Rust))
            .ok_or("no BUILTIN_SLASH_COMMANDS under crates/pi-coding-agent/src/interactive")?;
        compare(section, &set(up), &set(local), "built-in slash commands");
        Ok(())
    })
}

/// File stems in `dir` whose text defines a tool of that name.
fn tool_stems(dir: &Path, extension: &str, defines: impl Fn(&str, &str) -> bool) -> Result<BTreeSet<String>, String> {
    let files = files_under(dir, &[extension]);
    if files.is_empty() {
        return Err(format!("no .{extension} files in {}", dir.display()));
    }
    let stems = files.iter().filter(|path| path.parent() == Some(dir)).filter_map(|path| {
        let stem = path.file_stem()?.to_str()?.to_string();
        let text = std::fs::read_to_string(path).ok()?;
        defines(&stem, &text).then_some(stem)
    });
    Ok(stems.collect())
}

pub fn tools(upstream: &Path, root: &Path) -> Section {
    build("tools", "Built-in tools", |section| {
        let dir = upstream.join(CODING_AGENT).join("core/tools");
        if !dir.is_dir() {
            return Err(format!("upstream directory not found: {CODING_AGENT}/core/tools"));
        }
        let up = tool_stems(&dir, "ts", |stem, text| text.contains(&format!("name: \"{stem}\"")))?;
        let local_dir = root.join(RUST_AGENT).join("tools");
        let local = tool_stems(&local_dir, "rs", |stem, text| {
            text.contains(&format!("\"{stem}\""))
                && (text.contains("AgentTool") || text.contains(&format!("name: \"{stem}\"")))
        })?;
        compare(section, &up, &local, "tool files");
        Ok(())
    })
}

pub fn extension_api(upstream: &Path, root: &Path) -> Section {
    build("extensionApi", "Extension API", |section| {
        let source = read_upstream(upstream, &format!("{CODING_AGENT}/core/extensions/types.ts"))?;
        let (_, names) = ts_members(&source, &["export interface ExtensionAPI"])
            .ok_or("no `export interface ExtensionAPI` in types.ts")?;
        let mut seen = HashSet::new();
        let files = files_under(&root.join(RUST_AGENT).join("extensions"), &["rs", "js", "mjs", "cjs", "ts"]);
        for text in files.iter().filter_map(|path| std::fs::read_to_string(path).ok()) {
            identifiers(&text, &mut seen);
        }
        let names = set(names);
        section.notes.push(format!(
            "ExtensionAPI declares {} members; {} files under `{RUST_AGENT}/extensions` were searched for each name. Only members with no match are listed.",
            names.len(),
            files.len()
        ));
        section.missing =
            names.iter().filter(|name| !seen.contains(*name)).map(|name| Item::new(name.as_str())).collect();
        Ok(())
    })
}

fn child_dirs(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.') && name != "node_modules")
        .collect();
    names.sort();
    names
}

pub fn packages(upstream: &Path, root: &Path) -> Section {
    build("packages", "Packages", |section| {
        let up = child_dirs(&upstream.join("packages"));
        if up.is_empty() {
            return Err("upstream directory not found or empty: packages".into());
        }
        let crates = child_dirs(&root.join("crates"));
        let local: BTreeSet<String> = crates.iter().filter(|name| name.starts_with("pi-")).cloned().collect();
        let mapped: BTreeSet<String> = up.iter().map(|name| format!("pi-{name}")).collect();
        section.notes.push(format!(
            "Upstream package `x` maps to crate `pi-x`. Upstream has {} packages; pi-rust has {} crates.",
            up.len(),
            local.len()
        ));
        section.missing = up
            .iter()
            .filter(|name| !local.contains(&format!("pi-{name}")))
            .map(|name| Item::new(name.as_str()))
            .collect();
        section.extra = local.difference(&mapped).map(|name| Item::new(name.as_str())).collect();
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_splits_both_sides() {
        let a: BTreeSet<String> = ["x", "y"].map(String::from).into();
        let b: BTreeSet<String> = ["y", "z"].map(String::from).into();
        let (missing, extra) = diff(&a, &b);
        assert_eq!((missing[0].name.as_str(), extra[0].name.as_str()), ("x", "z"));
    }

    #[test]
    fn tool_files_are_told_apart_from_helpers() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("bash.ts"), "export const t = { name: \"bash\", x: 1 };").unwrap();
        std::fs::write(dir.path().join("truncate.ts"), "export const limit = 1;").unwrap();
        let stems = tool_stems(dir.path(), "ts", |stem, text| text.contains(&format!("name: \"{stem}\""))).unwrap();
        assert_eq!(stems, BTreeSet::from(["bash".to_string()]));
        assert!(tool_stems(&dir.path().join("none"), "ts", |_, _| true).is_err());
    }

    #[test]
    fn missing_upstream_files_skip_the_section() {
        let dir = tempfile::tempdir().unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for section in [cli_flags(dir.path(), root), settings(dir.path(), root), slash_commands(dir.path(), root)] {
            assert!(
                matches!(&section.status, super::super::report::Status::Skipped(reason) if reason.contains("not found")),
                "{}",
                section.id
            );
        }
        assert!(matches!(tools(dir.path(), root).status, super::super::report::Status::Skipped(_)));
        assert!(matches!(packages(dir.path(), root).status, super::super::report::Status::Skipped(_)));
    }
}
