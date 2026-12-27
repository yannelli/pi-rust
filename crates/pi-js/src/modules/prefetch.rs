//! Transpiling and compiling a module graph ahead of the JavaScript thread. Worker threads follow
//! the static imports, and the `require` calls outside functions, of the files an import is about
//! to load. They fill the transpile cache and compile ES modules to bytecode. The JavaScript
//! thread still reads and resolves each file itself, and uses a result only for the same content.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use super::compile::{CompiledModules, Compiler};
use crate::resolve::{ModuleResolver, ResolveKind, canonical, normalize};
use crate::runtime::THREAD_STACK_BYTES;
use crate::runtime::state::Shared;
use crate::transpile::{ModuleFormat, transpile};
use crate::virtual_modules::VirtualModule;

/// The most worker threads of one runtime; more mostly contend for memory bandwidth.
const MAX_WORKERS: usize = 4;

/// What the workers read between [`start`] and [`Prefetch::end`] at most. An import of more loads
/// the rest on the JavaScript thread.
const MAX_FILES: usize = 8192;
const MAX_SOURCE_BYTES: usize = 64 * 1024 * 1024;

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
    pub(crate) compiled: CompiledModules,
}

#[derive(Default)]
struct PrefetchState {
    /// Keys of modules to visit: absolute paths and names of virtual modules.
    queue: VecDeque<String>,
    seen: HashSet<String>,
    /// Workers visiting a module, which may queue more.
    active: usize,
    /// Running worker threads.
    workers: usize,
    /// Bumped by [`Prefetch::end`]; what a worker finds in an earlier round is dropped.
    round: u64,
    /// Files and source bytes visited in this round.
    files: usize,
    bytes: usize,
}

impl PrefetchState {
    /// Queue unseen `keys` before the queued ones, so workers visit modules in about the order an
    /// import loads them: depth first.
    fn add(&mut self, keys: Vec<String>) {
        for key in keys.into_iter().rev() {
            if self.seen.insert(key.clone()) {
                self.queue.push_front(key);
            }
        }
    }
}

/// Visit `roots` and the modules they request on background threads. On a single core the threads
/// would only take time from the JavaScript thread, so nothing starts there.
pub(crate) fn start(shared: &Arc<Shared>, roots: impl IntoIterator<Item = PathBuf>) {
    let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
    let limit = cores.saturating_sub(1).min(MAX_WORKERS);
    if limit == 0 {
        return;
    }
    let prefetch = &shared.prefetch;
    let spawn = {
        let mut state = prefetch.lock();
        // The key an import resolves to, with symbolic links followed.
        state.add(roots.into_iter().map(|root| canonical(&normalize(&root)).display().to_string()).collect());
        // One root usually leads to many modules, so the pool does not wait for them to queue.
        let spawn = if state.queue.is_empty() { 0 } else { limit.saturating_sub(state.workers) };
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
    /// The next module and its round, waiting while busy workers may still queue some; `None` once
    /// the queue is done or the runtime stopped.
    fn next(&mut self, shared: &Shared) -> Option<(String, u64)> {
        let mut state = self.prefetch.lock();
        loop {
            let alive = shared.alive.load(Ordering::SeqCst);
            let in_budget = state.files < MAX_FILES;
            if alive
                && in_budget
                && let Some(key) = state.queue.pop_front()
            {
                state.active += 1;
                state.files += 1;
                return Some((key, state.round));
            }
            if !alive || !in_budget || state.active == 0 {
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

/// Ends the visit of a worker, also when it panicked.
struct Visit<'a>(&'a Prefetch);

impl Drop for Visit<'_> {
    fn drop(&mut self) {
        self.0.lock().active -= 1;
        self.0.changed.notify_all();
    }
}

impl Prefetch {
    fn lock(&self) -> MutexGuard<'_, PrefetchState> {
        self.state.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    /// The import the prefetch was for is done: drop the modules nobody loaded and queue no more.
    pub(crate) fn end(&self) {
        let mut state = self.lock();
        state.round += 1;
        (state.files, state.bytes) = (0, 0);
        state.queue.clear();
        self.compiled.clear(state.round);
        // A later import may need what this one did not use.
        state.seen.retain(|key| self.compiled.is_loaded(key));
    }

    /// Take `bytes` of source from the budget of `round`, before reading them.
    fn reserve(&self, bytes: usize, round: u64) -> bool {
        let mut state = self.lock();
        let fits = state.round == round && bytes <= MAX_SOURCE_BYTES - state.bytes;
        if fits {
            state.bytes += bytes;
        }
        fits
    }

    fn queue(&self, keys: Vec<String>, round: u64) {
        let mut state = self.lock();
        if state.round == round {
            state.add(keys);
        }
        drop(state);
        self.changed.notify_all();
    }

    fn run(&self, shared: &Shared) {
        let mut worker = Worker { prefetch: self, retired: false };
        let mut compiler = None;
        while let Some((key, round)) = worker.next(shared) {
            let _visit = Visit(self);
            self.visit(shared, &key, round, &mut compiler);
        }
    }

    /// Transpile the module `key` into the cache, queue the modules it requests, and compile it.
    fn visit(&self, shared: &Shared, key: &str, round: u64, compiler: &mut Option<Compiler>) {
        let registered = super::registered_source(shared, key);
        let modules = shared.modules.virtual_modules.read().unwrap_or_else(|poison| poison.into_inner());
        if registered.is_none()
            && let Some(module) = modules.get(key)
        {
            // The loader compiles the few lines of a virtual module; its imports are the work.
            if let VirtualModule::Source(source) = module
                && let Ok(transpiled) = transpile(Path::new("virtual.mjs"), source, shared.transpiler.options())
            {
                drop(modules);
                self.queue(self.requested(shared, None, &transpiled.requests.imports, &[]), round);
            }
            return;
        }
        drop(modules);
        let size = match &registered {
            Some(source) => source.len(),
            None if is_script(key) => std::fs::metadata(key).map_or(0, |file| file.len() as usize),
            None => return,
        };
        if !self.reserve(size, round) {
            return;
        }
        let path = Path::new(key);
        let result = match registered {
            Some(source) => shared.transpiler.get_or_transpile_in_memory(path, &source),
            None => {
                let Ok(source) = std::fs::read_to_string(path) else { return };
                shared.transpiler.get_or_transpile(path, &source)
            }
        };
        let Ok(transpiled) = result else { return };
        let requests = &transpiled.requests;
        self.queue(self.requested(shared, Some(key), &requests.imports, &requests.requires), round);
        // Bytecode does not keep import attributes, which tell two loads of one file apart.
        if transpiled.format != ModuleFormat::Esm || requests.attributes {
            return;
        }
        let Some(claim) = self.compiled.claim(key, round) else { return };
        if compiler.is_none() {
            *compiler = Compiler::new(shared.config.max_stack_size).ok();
        }
        let text = super::esm_text(key, &transpiled).0;
        if let Some(code) = compiler.as_mut().and_then(|compiler| compiler.compile(key, text)) {
            claim.finish(transpiled, code);
        }
    }

    /// The modules among `imports` and `requires` of the module `from` that the workers can visit.
    fn requested(&self, shared: &Shared, from: Option<&str>, imports: &[String], requires: &[String]) -> Vec<String> {
        let resolve = |specifier: &String, kind| {
            let cwd = &shared.config.cwd;
            match super::resolve_in(shared, &self.resolver, cwd, &|_| false, specifier, from, kind) {
                Ok(("virtual", name)) => Some(name),
                Ok(("file", found)) if is_script(&found) || super::registered_source(shared, &found).is_some() => {
                    Some(found)
                }
                _ => None,
            }
        };
        let imports = imports.iter().filter_map(|specifier| resolve(specifier, ResolveKind::Import));
        imports.chain(requires.iter().filter_map(|specifier| resolve(specifier, ResolveKind::Require))).collect()
    }
}

fn is_script(file: &str) -> bool {
    Path::new(file)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| SCRIPT_EXTENSIONS.iter().any(|known| extension.eq_ignore_ascii_case(known)))
}

#[cfg(test)]
#[path = "prefetch_tests.rs"]
mod tests;
