//! The tool namespaces extensions declare (upstream `harness/namespaces.ts`), which code mode lists and the tool task
//! reads to know which are pending.

use std::sync::Arc;

use pi_codemode::js::locale_compare;

use super::define::{Extension, ToolNamespace};

/// The namespaces the extensions declare (`Extension::namespaces`), by name (the first declaration of a name wins),
/// sorted by name.
pub(crate) fn declared_namespaces(extensions: &[Arc<Extension>]) -> Vec<ToolNamespace> {
    let mut declared: Vec<ToolNamespace> = Vec::new();
    for namespace in extensions.iter().flat_map(|extension| &extension.namespaces) {
        if !declared.iter().any(|known| known.name == namespace.name) {
            declared.push(namespace.clone());
        }
    }
    declared.sort_by(|a, b| locale_compare(&a.name, &b.name));
    declared
}

/// The names of the declared namespaces that are pending (`ToolNamespace::pending`: their tools may still arrive).
pub(crate) fn pending_namespaces(extensions: &[Arc<Extension>]) -> Vec<String> {
    let declared = declared_namespaces(extensions).into_iter();
    declared.filter(|namespace| namespace.pending).map(|namespace| namespace.name).collect()
}
