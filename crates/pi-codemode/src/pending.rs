//! The namespaces pending when a script starts (upstream `createPendingCalls` in the coding agent's
//! `codemode/execute.ts`): calls of their tools that wait for them, and discovery globals that wait for the ones
//! they name.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::description::{codemode_callable_tools, discovery_catalog};
use crate::discovery::{
    DISCOVERY_GLOBALS, DiscoveryCatalog, DiscoveryNamespace, discover, named_namespaces, spread_args,
};
use crate::execute::NestedRows;
use crate::host::{CodemodeHost, CodemodeToolInfo, PendingNamespace, ToolNamespace};
use crate::names::{find_tool_named, pending_namespace_of};
use crate::sandbox::SandboxFunction;

/// How long a call, or a lookup, waits for a pending namespace's tools.
const PENDING_WAIT: Duration = Duration::from_secs(60);

/// Tools a missing tool's error lists of its namespace.
const MISSING_TOOL_LIST: usize = 10;

/// The namespaces pending when a script starts, and what it knows of them while it runs.
pub(crate) struct ScriptPending {
    host: Arc<dyn CodemodeHost>,
    entries: Vec<PendingNamespace>,
    /// Their names: the script calls their tools by name (`ExecuteOptions::pending_namespaces`).
    pub names: Vec<String>,
}

impl ScriptPending {
    pub fn new(host: Arc<dyn CodemodeHost>) -> Self {
        let entries = host.pending_namespaces();
        let names = entries.iter().map(|entry| entry.namespace.name.clone()).collect();
        Self { host, entries, names }
    }

    fn named(&self, wanted: &[String]) -> Vec<&PendingNamespace> {
        self.entries.iter().filter(|entry| wanted.contains(&entry.namespace.name)).collect()
    }

    /// The callable tools whose names start with one of `namespaces` and `__`.
    fn tools_under(&self, namespaces: &[String]) -> Vec<CodemodeToolInfo> {
        let prefixes: Vec<String> = namespaces.iter().map(|namespace| format!("{namespace}__")).collect();
        let callable = codemode_callable_tools(&self.host.tools());
        callable.into_iter().filter(|tool| prefixes.iter().any(|prefix| tool.name.starts_with(prefix))).collect()
    }

    /// Waits until each of the namespaces `wanted` names stopped being pending, a minute at most.
    async fn wait_for(&self, wanted: &[String], cancel: &CancellationToken) -> Result<(), String> {
        wait_for_pending(&self.named(wanted), cancel).await
    }

    /// Those still pending.
    fn still_pending(&self) -> Vec<&ToolNamespace> {
        self.entries.iter().filter(|entry| entry.ready.outcome().is_none()).map(|entry| &entry.namespace).collect()
    }

    /// How many of them stopped being pending so far: a catalog built before a change is stale.
    fn settled(&self) -> usize {
        self.entries.iter().filter(|entry| entry.ready.outcome().is_some()).count()
    }

    fn unavailable(&self, name: &str, entry: &PendingNamespace) -> String {
        let namespace = &entry.namespace.name;
        let why = match entry.ready.outcome() {
            None => Some(format!("{namespace} is still connecting after a minute")),
            Some(Err(reason)) => Some(format!("{namespace} failed to connect: {reason}")),
            Some(Ok(())) => None,
        };
        if let Some(why) = why {
            return format!("Tool \"{name}\" is not available: {why}");
        }
        let tools: Vec<String> =
            self.tools_under(std::slice::from_ref(namespace)).into_iter().map(|tool| tool.name).collect();
        if tools.is_empty() {
            return format!("Tool \"{name}\" is not available: {namespace} has no tools");
        }
        let more = if tools.len() > MISSING_TOOL_LIST { ", ..." } else { "" };
        let listed = tools[..tools.len().min(MISSING_TOOL_LIST)].join(", ");
        format!("Tool \"{name}\" is not available: {namespace} has no such tool. Its tools: {listed}{more}")
    }

    /// A call to one of their tools that the script started without: it shows as a running row while it waits for
    /// the namespace, then runs the tool the name names among the namespace's ([`find_tool_named`]:
    /// `tools.Docs.Search` calls `docs__Search`, which runs `docs__search`), or fails saying whether the namespace
    /// failed, is still connecting, or has no such tool.
    pub async fn execute(
        &self,
        rows: &NestedRows,
        name: String,
        args: Option<Value>,
        cancel: CancellationToken,
    ) -> Result<Option<Value>, String> {
        // The sandbox calls only under one of `names`, by the namespace's name and the rest as the script wrote it.
        let namespace = pending_namespace_of(&name, &self.names).unwrap_or_default().to_string();
        let row = rows.start(&name, args.as_ref());
        let found = match self.named(std::slice::from_ref(&namespace)).first() {
            None => Err(format!("Unknown tool \"{name}\"")),
            Some(entry) => match wait_for_pending(&[entry], &cancel).await {
                Ok(()) => {
                    let tools = self.tools_under(std::slice::from_ref(&namespace));
                    let tool = find_tool_named(&tools, &name, |tool| &tool.name).cloned();
                    tool.ok_or_else(|| self.unavailable(&name, entry))
                }
                Err(error) => Err(error),
            },
        };
        match found {
            Ok(tool) => rows.run(row, &tool, args, cancel).await,
            Err(error) => {
                rows.fail(row, &error, &cancel);
                Err(error)
            }
        }
    }
}

/// Waits until each of `entries` stopped being pending, [`PENDING_WAIT`] at most. Fails when `cancel` fires.
async fn wait_for_pending(entries: &[&PendingNamespace], cancel: &CancellationToken) -> Result<(), String> {
    if entries.is_empty() {
        return Ok(());
    }
    let settled = futures::future::join_all(entries.iter().map(|entry| entry.ready.wait()));
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err("The operation was aborted".into()),
        _ = settled => Ok(()),
        () = tokio::time::sleep(PENDING_WAIT) => Ok(()),
    }
}

/// The catalog of `tools`, the tools that arrived under a pending namespace since, and the namespaces, those still
/// pending marked so.
fn build_catalog(tools: &[CodemodeToolInfo], pending: &ScriptPending) -> DiscoveryCatalog {
    let known: HashSet<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
    let arrived = pending.tools_under(&pending.names).into_iter().filter(|tool| !known.contains(tool.name.as_str()));
    let all: Vec<CodemodeToolInfo> = tools.iter().cloned().chain(arrived).collect();
    let mut catalog = discovery_catalog(&all);
    for namespace in pending.still_pending() {
        match catalog.namespaces.iter_mut().find(|known| known.name == namespace.name) {
            Some(known) => known.pending = true,
            None => catalog.namespaces.push(DiscoveryNamespace { pending: true, ..namespace.into() }),
        }
    }
    catalog
}

/// A catalog and how many pending namespaces had settled when it was built.
type BuiltCatalog = (Arc<DiscoveryCatalog>, usize);

/// `api()`, `searchTools()`, `describeTool()`, and `describeNamespace()` over the script's nested tools and their
/// namespaces, also the tools that arrived under a pending namespace. A lookup that names a pending namespace
/// ([`named_namespaces`]) waits for it first, a minute at most; a search across namespaces answers from what is
/// there and lists the namespaces still connecting. The catalog is built on the first call and again after a
/// pending namespace settled, so scripts that look nothing up do not pay for it.
pub(crate) fn discovery_globals(
    tools: Arc<Vec<CodemodeToolInfo>>,
    pending: Arc<ScriptPending>,
) -> Vec<SandboxFunction> {
    let catalog: Mutex<Option<BuiltCatalog>> = Mutex::default();
    let built_for = pending.clone();
    let current = Arc::new(move || {
        let mut catalog = catalog.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let settled = built_for.settled();
        match catalog.as_ref() {
            Some((built, at)) if *at == settled => built.clone(),
            _ => {
                let built = Arc::new(build_catalog(&tools, &built_for));
                *catalog = Some((built.clone(), settled));
                built
            }
        }
    });
    DISCOVERY_GLOBALS
        .iter()
        .map(|name| {
            let (pending, current) = (pending.clone(), current.clone());
            SandboxFunction::new(*name, move |args, cancel| {
                let (pending, current) = (pending.clone(), current.clone());
                async move {
                    let args = spread_args(args);
                    let named: Vec<String> = named_namespaces(&current(), name, &args)
                        .into_iter()
                        .filter(|namespace| namespace.pending)
                        .map(|namespace| namespace.name.clone())
                        .collect();
                    pending.wait_for(&named, &cancel).await?;
                    discover(&current(), name, &args)
                }
            })
            .with_spread()
        })
        .collect()
}
