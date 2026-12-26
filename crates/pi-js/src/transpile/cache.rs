//! Transpile results cached by content hash, in memory and optionally on disk.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use super::disk::DiskCache;
use super::{TranspileOptions, Transpiled, transpile};
use crate::error::JsError;

/// Bumped when the cached format or the transform changes.
const CACHE_VERSION: &str = concat!("pi-js-transpile-4-", env!("CARGO_PKG_VERSION"), "-oxc-0.153");

/// Thread-safe transpile cache. Entries are keyed by the SHA-256 of the source text, the file
/// extension, and the options, so a renamed file with the same content reuses its entry. A
/// source that one thread is transpiling makes the others wait for its result.
#[derive(Debug, Default)]
pub struct TranspileCache {
    options: TranspileOptions,
    disk: Option<DiskCache>,
    memory: Mutex<Entries>,
    settled: Condvar,
}

#[derive(Debug, Default)]
struct Entries {
    done: HashMap<String, Arc<Transpiled>>,
    pending: HashSet<String>,
}

/// Clears a pending key when its transpile ends, also by an error or a panic.
struct Pending<'a> {
    cache: &'a TranspileCache,
    key: &'a str,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        self.cache.entries().pending.remove(self.key);
        self.cache.settled.notify_all();
    }
}

impl TranspileCache {
    /// A cache kept in memory, and also in `dir` when one is given.
    pub fn new(options: TranspileOptions, dir: Option<PathBuf>) -> Self {
        Self { options, disk: dir.map(DiskCache::new), ..Self::default() }
    }

    pub(crate) fn background(options: TranspileOptions, dir: PathBuf, runtime: tokio::runtime::Handle) -> Self {
        Self { options, disk: Some(DiskCache::background(dir, runtime)), ..Self::default() }
    }

    pub fn options(&self) -> &TranspileOptions {
        &self.options
    }

    /// The cached result for this source, transpiling it on a miss.
    pub fn get_or_transpile(&self, path: &Path, source: &str) -> Result<Arc<Transpiled>, JsError> {
        self.lookup(path, source, true)
    }

    /// [`Self::get_or_transpile`] without the disk, for sources built into the program: they
    /// transpile faster than their disk entries load, and a cold start would write one file each.
    pub fn get_or_transpile_in_memory(&self, path: &Path, source: &str) -> Result<Arc<Transpiled>, JsError> {
        self.lookup(path, source, false)
    }

    fn entries(&self) -> MutexGuard<'_, Entries> {
        self.memory.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    fn lookup(&self, path: &Path, source: &str, disk: bool) -> Result<Arc<Transpiled>, JsError> {
        let key = self.key(path, source);
        let mut entries = self.entries();
        loop {
            if let Some(hit) = entries.done.get(&key) {
                return Ok(hit.clone());
            }
            if entries.pending.insert(key.clone()) {
                break;
            }
            entries = self.settled.wait(entries).unwrap_or_else(|poison| poison.into_inner());
        }
        drop(entries);
        let _pending = Pending { cache: self, key: &key };
        let disk = self.disk.as_ref().filter(|cache| disk && cache.accepts(source.len()));
        let result = match disk.and_then(|cache| cache.read(&key)) {
            Some(cached) => Arc::new(cached),
            None => {
                let fresh = Arc::new(transpile(path, source, &self.options)?);
                if let Some(cache) = disk {
                    cache.write(&key, &fresh);
                }
                fresh
            }
        };
        self.entries().done.insert(key.clone(), result.clone());
        Ok(result)
    }

    /// Number of entries held in memory.
    pub fn len(&self) -> usize {
        self.entries().done.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn key(&self, path: &Path, source: &str) -> String {
        let extension = if path.to_string_lossy().ends_with(".d.ts") {
            "d.ts"
        } else {
            path.extension().and_then(|ext| ext.to_str()).unwrap_or_default()
        };
        let mut context = ring::digest::Context::new(&ring::digest::SHA256);
        for part in [CACHE_VERSION, &self.options.cache_key(), extension] {
            context.update(part.as_bytes());
            context.update(&[0]);
        }
        context.update(source.as_bytes());
        context.finish().as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
    }
}
