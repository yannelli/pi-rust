//! The compiler only sees resources selected by the normal discovery and trust passes.
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use pi_js::{HostValue, JsError};
use pi_rust_compile::Session;
use serde_json::{Value, json};

use super::ops::{Args, error};
use super::{ExtensionRunner, LoadEntry};
use crate::agent_session::{RuntimeDiagnostic, lock};
use crate::resources::{SourceOrigin, SourceScope};

#[cfg(test)]
#[path = "compiler_tests.rs"]
mod tests;

fn activation(entry: &LoadEntry) -> bool {
    entry.resolved_path.file_name().is_some_and(|name| name == "activate.js")
        && entry.source_info.as_ref().is_some_and(|info| {
            info.scope == SourceScope::User
                && info.origin == SourceOrigin::Package
                && crate::packages::parse_git_url(&info.source)
                    .is_some_and(|git| git.host == "github.com" && git.path == "yannelli/pi-rust-compile")
        })
}

pub(super) struct Compiler {
    session: Session,
    descriptors: HashMap<PathBuf, Value>,
}

impl Compiler {
    pub(super) fn start(
        agent_dir: &Path,
        entries: &[LoadEntry],
        flags: &BTreeMap<String, Value>,
        diagnostics: &mut Vec<RuntimeDiagnostic>,
    ) -> Option<Self> {
        if !entries.iter().any(activation) {
            return None;
        }
        let setting = |flag: &str, env| {
            flags.get(flag).and_then(Value::as_str).map(str::to_owned).or_else(|| pi_ai::env::process_env_value(env))
        };
        let mode = setting("compile", "PI_COMPILE");
        let bypass = setting("compile-bypass", "PI_COMPILE_BYPASS");
        let session = Session::new(agent_dir, mode.as_deref(), bypass.as_deref())
            .map_err(|e| diagnostics.push(RuntimeDiagnostic::warning(format!("Native compilation disabled: {e}"))))
            .ok()?;
        let mut compiler = Self { session, descriptors: HashMap::new() };
        compiler.prepare(entries, &mut Vec::new());
        Some(compiler)
    }

    pub(super) fn prepare(&mut self, entries: &[LoadEntry], files: &mut Vec<PathBuf>) {
        for entry in entries {
            let path = &entry.resolved_path;
            if entry.native.is_some() || self.descriptors.contains_key(path) {
                continue;
            }
            if activation(entry) {
                self.descriptors.insert(path.clone(), json!({"settings":true}));
            } else if let Some(id) = self.session.prepare(path)
                && let Some(extension) = self.session.extension(id)
            {
                self.descriptors.insert(path.clone(), json!({"id":id, "handlers":extension.registrations()}));
            }
        }
        files.retain(|path| !self.descriptors.contains_key(path));
    }

    pub(super) fn imports(&self, entries: &[LoadEntry]) -> Vec<LoadEntry> {
        entries.iter().filter(|entry| !self.descriptors.contains_key(&entry.resolved_path)).cloned().collect()
    }

    pub(super) fn descriptors(&self, entries: &[LoadEntry]) -> Vec<Value> {
        entries
            .iter()
            .map(|entry| {
                let mut value = entry.to_json();
                if let Some(compiled) = self.descriptors.get(&entry.resolved_path) {
                    value["compiled"] = compiled.clone();
                }
                value
            })
            .collect()
    }
}

pub(super) fn sync(runner: &ExtensionRunner, name: &str, args: &Args) -> Result<HostValue, JsError> {
    let mut compiler = lock(runner.compiler.get().ok_or_else(|| error("Native compiler not loaded"))?);
    let session = &mut compiler.session;
    let index = |i| {
        args.json_ref(i)
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| error("Invalid compiler index"))
    };
    let result = match name {
        "menu" => session.menu(),
        "toggle" => {
            session.toggle(index(0)?).map_err(error)?;
            Value::Null
        }
        "run" => {
            let extension = session.extension(index(0)?).ok_or_else(|| error("Unknown compiled extension"))?;
            let inputs = args.json_ref(2).and_then(Value::as_array).ok_or_else(|| error("Missing native arguments"))?;
            extension.invoke(index(1)?, inputs).ok_or_else(|| error("Invalid native arguments"))?
        }
        _ => return Err(error("Unknown compiler operation")),
    };
    Ok(HostValue::Json(result))
}
