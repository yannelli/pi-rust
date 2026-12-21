//! Transpiling a module graph ahead of the JavaScript thread. Worker threads follow the static
//! imports, and the `require` calls outside functions, of the files an import is about to load
//! and fill the transpile cache, so the loader finds those files transpiled. The cache is keyed
//! by content, so this work cannot change what a module evaluates.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use crate::resolve::{ModuleResolver, ResolveKind, normalize};
use crate::runtime::THREAD_STACK_BYTES;
use crate::runtime::state::Shared;

/// The most worker threads of one runtime; more mostly contend for memory bandwidth.
const MAX_WORKERS: usize = 4;

/// File extensions the loader transpiles; other files on disk load without the transpile cache.
const SCRIPT_EXTENSIONS: [&str; 8] = ["js", "mjs", "cjs", "ts", "mts", "cts", "tsx", "jsx"];

/// The prefetch work of one runtime.
#[derive(Default)]
pub(crate) struct Prefetch {
    state: Mutex<PrefetchState>,
    changed: Condvar,
    /// A package cache of its own, so a lookup made early cannot decide what an import finds
    /// after an extension changed a `package.json`.
    resolver: ModuleResolver,
}

#[derive(Default)]
struct PrefetchState {
    queue: VecDeque<PathBuf>,
    seen: HashSet<PathBuf>,
    /// Workers transpiling a file, which may queue more.
    active: usize,
    /// Running worker threads.
    workers: usize,
}

impl PrefetchState {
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
pub(crate) fn start(shared: &Arc<Shared>, roots: impl IntoIterator<Item = PathBuf>) {
    let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
    let limit = cores.saturating_sub(1).min(MAX_WORKERS);
    if limit == 0 {
        return;
    }
    let prefetch = &shared.prefetch;
    let spawn = {
        let mut state = prefetch.lock();
        state.add(roots.into_iter().map(|root| normalize(&root)));
        let spawn = state.queue.len().min(limit.saturating_sub(state.workers));
        state.workers += spawn;
        spawn
    };
    prefetch.changed.notify_all();
    for _ in 0..spawn {
        let worker = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("pi-js-prefetch".into())
            // Parsing recurses as deep as on the JavaScript thread.
            .stack_size(THREAD_STACK_BYTES)
            .spawn(move || worker.prefetch.run(&worker));
        if spawned.is_err() {
            prefetch.lock().workers -= 1;
        }
    }
}

/// A worker thread's slot in the pool. It frees the slot when it finds no more work, under the
/// lock that `start` counts workers with, or when the thread ends by a panic.
struct Worker<'a> {
    prefetch: &'a Prefetch,
    retired: bool,
}

impl Worker<'_> {
    /// The next file, waiting while busy workers may still queue some; `None` once the queue is
    /// done or the runtime stopped.
    fn next(&mut self, shared: &Shared) -> Option<PathBuf> {
        let mut state = self.prefetch.lock();
        loop {
            let alive = shared.alive.load(Ordering::SeqCst);
            if alive && let Some(file) = state.queue.pop_front() {
                state.active += 1;
                return Some(file);
            }
            if !alive || state.active == 0 {
                state.workers -= 1;
                self.retired = true;
                return None;
            }
            state = self.prefetch.changed.wait(state).unwrap_or_else(|poison| poison.into_inner());
        }
    }
}

impl Drop for Worker<'_> {
    fn drop(&mut self) {
        if !self.retired {
            self.prefetch.lock().workers -= 1;
        }
    }
}

/// Ends the turn of a worker, also when transpiling panicked: queues what the file requests.
struct Turn<'a> {
    prefetch: &'a Prefetch,
    requested: Vec<PathBuf>,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut state = self.prefetch.lock();
        state.active -= 1;
        state.add(std::mem::take(&mut self.requested));
        drop(state);
        self.prefetch.changed.notify_all();
    }
}

impl Prefetch {
    fn lock(&self) -> MutexGuard<'_, PrefetchState> {
        self.state.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    fn run(&self, shared: &Shared) {
        let mut worker = Worker { prefetch: self, retired: false };
        while let Some(file) = worker.next(shared) {
            let mut turn = Turn { prefetch: self, requested: Vec::new() };
            turn.requested = requested_files(shared, &self.resolver, &file);
        }
    }
}

/// Transpile `file` into the cache and resolve the files it requests that the loader transpiles.
fn requested_files(shared: &Shared, resolver: &ModuleResolver, file: &Path) -> Vec<PathBuf> {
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
        resolver,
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
                "import type { T } from \"./types\";\nimport { b } from \"./b\";\nimport data from \"./data.json\" with { type: \"json\" };\nimport { readFileSync } from \"node:fs\";\nexport const a: T = b + require(\"./c.cjs\") + data.n + readFileSync.length;\n",
            ),
            ("b.ts", "export const b = 1;\n"),
            ("c.cjs", "module.exports = require(\"./d.js\");\nexports.later = () => require(\"./e.js\");\n"),
            ("d.js", "module.exports = 2;\n"),
            ("e.js", "module.exports = 3;\n"),
            ("types.ts", "export type T = number;\n"),
            ("data.json", "{\"n\": 1}"),
        ];
        for (name, source) in files {
            std::fs::write(root.join(name), source).unwrap();
        }
        let runtime = JsRuntime::new(JsRuntimeOptions::new(root)).unwrap();
        let shared = runtime.handle().shared().clone();
        let before = shared.transpiler.len();
        let prefetch = &shared.prefetch;
        {
            let mut state = prefetch.lock();
            state.add([normalize(&root.join("a.ts"))]);
            state.workers += 1;
        }
        prefetch.run(&shared);
        let state = prefetch.lock();
        let mut seen: Vec<String> =
            state.seen.iter().map(|file| file.file_name().unwrap().to_string_lossy().into_owned()).collect();
        seen.sort();
        assert_eq!(seen, ["a.ts", "b.ts", "c.cjs", "d.js"]);
        assert_eq!((state.active, state.workers), (0, 0));
        assert_eq!(shared.transpiler.len(), before + 4);
    }

    #[test]
    fn workers_share_one_pool_and_stop_with_the_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for index in 0..40 {
            let import = if index < 39 { format!("import \"./m{}\";\n", index + 1) } else { String::new() };
            let source = format!("{import}export const n{index}: number = {index};\n");
            std::fs::write(root.join(format!("m{index}.ts")), source).unwrap();
        }
        let runtime = JsRuntime::new(JsRuntimeOptions::new(root)).unwrap();
        let shared = runtime.handle().shared().clone();
        let before = shared.transpiler.len();
        let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
        let limit = cores.saturating_sub(1).min(MAX_WORKERS);
        let idle = |shared: &Shared| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while shared.prefetch.lock().workers > 0 {
                assert!(std::time::Instant::now() < deadline, "the workers end");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        for _ in 0..3 {
            start(&shared, [root.join("m0.ts"), root.join("m20.ts")]);
            assert!(shared.prefetch.lock().workers <= limit);
        }
        idle(&shared);
        std::fs::write(root.join("next.ts"), "export const next = 1;\n").unwrap();
        start(&shared, [root.join("next.ts")]);
        idle(&shared);
        let done = if limit > 0 { 41 } else { 0 };
        assert_eq!(shared.transpiler.len(), before + done, "a start after the workers ended runs again");
        for index in 40..240 {
            let source = format!("import \"./m{}\";\nexport const n{index} = {index};\n", index + 1);
            std::fs::write(root.join(format!("m{index}.ts")), source).unwrap();
        }
        start(&shared, [root.join("m40.ts")]);
        drop(runtime);
        idle(&shared);
        std::fs::write(root.join("late.ts"), "export const late = 1;\n").unwrap();
        let stopped = shared.transpiler.len();
        start(&shared, [root.join("late.ts")]);
        idle(&shared);
        assert_eq!(shared.transpiler.len(), stopped, "nothing runs after shutdown");
    }
}
