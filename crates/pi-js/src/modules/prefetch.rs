//! Transpiling a module graph ahead of the JavaScript thread. Worker threads follow the static
//! imports and `require` calls of the files an import is about to load and fill the transpile
//! cache, so the loader finds those files transpiled instead of transpiling them in turn.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use crate::resolve::{ResolveKind, normalize};
use crate::runtime::state::Shared;

/// The most threads one prefetch starts; more mostly contend for memory bandwidth.
const MAX_WORKERS: usize = 4;

/// File extensions the loader transpiles; other files on disk load without the transpile cache.
const SCRIPT_EXTENSIONS: [&str; 8] = ["js", "mjs", "cjs", "ts", "mts", "cts", "tsx", "jsx"];

#[derive(Default)]
struct Crawl {
    state: Mutex<CrawlState>,
    changed: Condvar,
}

#[derive(Default)]
struct CrawlState {
    queue: VecDeque<PathBuf>,
    seen: HashSet<PathBuf>,
    /// Workers transpiling a file, which may queue more.
    active: usize,
}

impl CrawlState {
    fn add(&mut self, files: impl IntoIterator<Item = PathBuf>) {
        for file in files {
            if self.seen.insert(file.clone()) {
                self.queue.push_back(file);
            }
        }
    }
}

/// Transpile `roots` and the modules they request on background threads. On a single core the
/// threads would only take time from the JavaScript thread, so nothing starts there.
pub(crate) fn start(shared: Arc<Shared>, roots: impl IntoIterator<Item = PathBuf>) {
    let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
    let crawl = Arc::new(Crawl::default());
    let queued = {
        let mut state = crawl.lock();
        state.add(roots.into_iter().map(|root| normalize(&root)));
        state.queue.len()
    };
    for _ in 0..queued.min(cores.saturating_sub(1)).min(MAX_WORKERS) {
        let (shared, crawl) = (shared.clone(), crawl.clone());
        let spawned = std::thread::Builder::new().name("pi-js-prefetch".into()).spawn(move || crawl.run(&shared));
        if spawned.is_err() {
            break;
        }
    }
}

/// Ends the turn of a worker, also when transpiling panicked: queues what the file requests.
struct Turn<'a> {
    crawl: &'a Crawl,
    requested: Vec<PathBuf>,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut state = self.crawl.lock();
        state.active -= 1;
        state.add(std::mem::take(&mut self.requested));
        drop(state);
        self.crawl.changed.notify_all();
    }
}

impl Crawl {
    fn lock(&self) -> MutexGuard<'_, CrawlState> {
        self.state.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    fn run(&self, shared: &Shared) {
        while let Some(file) = self.next(shared) {
            let mut turn = Turn { crawl: self, requested: Vec::new() };
            turn.requested = requested_files(shared, &file);
        }
    }

    /// The next file, waiting while busy workers may still queue some; `None` once the graph
    /// is done or the runtime stopped.
    fn next(&self, shared: &Shared) -> Option<PathBuf> {
        let mut state = self.lock();
        loop {
            if !shared.alive.load(Ordering::SeqCst) {
                return None;
            }
            if let Some(file) = state.queue.pop_front() {
                state.active += 1;
                return Some(file);
            }
            if state.active == 0 {
                return None;
            }
            state = self.changed.wait(state).unwrap_or_else(|poison| poison.into_inner());
        }
    }
}

/// Transpile `file` into the cache and resolve the files it requests that the loader transpiles.
fn requested_files(shared: &Shared, file: &Path) -> Vec<PathBuf> {
    let key = file.display().to_string();
    let source = match super::registered_source(shared, &key) {
        Some(source) => source.to_string(),
        None if is_script(&key) => match std::fs::read_to_string(file) {
            Ok(source) => source,
            Err(_) => return Vec::new(),
        },
        None => return Vec::new(),
    };
    let Ok(transpiled) = shared.transpiler.get_or_transpile(file, &source) else { return Vec::new() };
    let resolve = |specifier: &String, kind| match super::resolve_in(
        shared,
        &shared.config.cwd,
        &|_| false,
        specifier,
        Some(&key),
        kind,
    ) {
        Ok(("file", found)) if is_script(&found) || super::registered_source(shared, &found).is_some() => {
            Some(PathBuf::from(found))
        }
        _ => None,
    };
    let requests = &transpiled.requests;
    let imports = requests.imports.iter().filter_map(|specifier| resolve(specifier, ResolveKind::Import));
    imports.chain(requests.requires.iter().filter_map(|specifier| resolve(specifier, ResolveKind::Require))).collect()
}

fn is_script(file: &str) -> bool {
    Path::new(file)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| SCRIPT_EXTENSIONS.iter().any(|known| extension.eq_ignore_ascii_case(known)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{JsRuntime, JsRuntimeOptions};

    #[test]
    fn follows_imports_and_requires_to_the_files_the_loader_transpiles() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let files = [
            (
                "a.ts",
                "import type { T } from \"./types\";\nimport { b } from \"./b\";\nimport data from \"./data.json\" with { type: \"json\" };\nimport { readFileSync } from \"node:fs\";\nexport const a: T = b + require(\"./c.cjs\");\n",
            ),
            ("b.ts", "export const b = 1;\n"),
            ("c.cjs", "module.exports = require(\"./d.js\");\n"),
            ("d.js", "module.exports = 2;\n"),
            ("types.ts", "export type T = number;\n"),
            ("data.json", "{}"),
        ];
        for (name, source) in files {
            std::fs::write(root.join(name), source).unwrap();
        }
        let runtime = JsRuntime::new(JsRuntimeOptions::new(root)).unwrap();
        let shared = runtime.handle().shared().clone();
        let before = shared.transpiler.len();
        let crawl = Crawl::default();
        crawl.lock().add([normalize(&root.join("a.ts"))]);
        crawl.run(&shared);
        let mut seen: Vec<String> =
            crawl.lock().seen.iter().map(|file| file.file_name().unwrap().to_string_lossy().into_owned()).collect();
        seen.sort();
        assert_eq!(seen, ["a.ts", "b.ts", "c.cjs", "d.js"]);
        assert_eq!(shared.transpiler.len(), before + 4);
    }
}
