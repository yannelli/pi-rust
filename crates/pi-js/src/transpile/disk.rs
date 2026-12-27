//! Disk entries are disposable. A miss, an unusable directory, or a busy writer must not prevent an import.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use super::Transpiled;

const MIN_SOURCE_BYTES: usize = 4096;
const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Debug)]
pub(super) struct DiskCache {
    dir: PathBuf,
    background: Option<Background>,
}

#[derive(Debug)]
struct Background {
    runtime: tokio::runtime::Handle,
    writers: Arc<tokio::sync::Semaphore>,
    private: OnceLock<bool>,
    cleanup: OnceLock<()>,
}

impl DiskCache {
    pub(super) fn new(dir: PathBuf) -> Self {
        Self { dir, background: None }
    }

    pub(super) fn background(dir: PathBuf, runtime: tokio::runtime::Handle) -> Self {
        Self {
            dir,
            background: Some(Background {
                runtime,
                writers: Arc::new(tokio::sync::Semaphore::new(4)),
                private: OnceLock::new(),
                cleanup: OnceLock::new(),
            }),
        }
    }

    pub(super) fn accepts(&self, bytes: usize) -> bool {
        let Some(bg) = &self.background else { return true };
        bytes >= MIN_SOURCE_BYTES && *bg.private.get_or_init(|| crate::cache_dir::private_dir(&self.dir).is_ok())
    }

    pub(super) fn read(&self, key: &str) -> Option<Transpiled> {
        if self.background.is_some() {
            let bytes = fs::read(self.dir.join(format!("{key}.bin"))).ok()?;
            super::binary::decode(key, &bytes)
        } else {
            let bytes = fs::read(self.dir.join(format!("{key}.json"))).ok()?;
            serde_json::from_slice(&bytes).ok()
        }
    }

    pub(super) fn write(&self, key: &str, value: &Arc<Transpiled>) {
        let Some(bg) = &self.background else {
            if fs::create_dir_all(&self.dir).is_ok()
                && let Ok(bytes) = serde_json::to_vec(value.as_ref())
            {
                let _ = write_entry(&self.dir, &format!("{key}.json"), &bytes);
            }
            return;
        };
        // Never queue an unbounded number of source maps behind a slow disk.
        let Ok(permit) = bg.writers.clone().try_acquire_owned() else { return };
        let dir = self.dir.clone();
        let key = key.to_owned();
        let value = value.clone();
        let cleanup = bg.cleanup.set(()).is_ok();
        bg.runtime.spawn_blocking(move || {
            if let Ok(bytes) = super::binary::encode(&key, &value) {
                let _ = write_entry(&dir, &format!("{key}.bin"), &bytes);
            }
            drop(permit);
            if cleanup {
                prune(&dir);
            }
        });
    }
}

fn write_entry(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(bytes)?;
    file.persist(dir.join(name))?;
    Ok(())
}

fn prune(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(key) = name.to_str().and_then(|s| s.strip_suffix(".bin")) else { continue };
        if key.len() == 64
            && key.bytes().all(|byte| byte.is_ascii_hexdigit())
            && let Ok(modified) = entry.metadata().and_then(|m| m.modified())
            && modified.elapsed().is_ok_and(|age| age > MAX_AGE)
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_only_removes_old_entries() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join(format!("{}.bin", "a".repeat(64)));
        let new = dir.path().join(format!("{}.bin", "b".repeat(64)));
        let other = dir.path().join("package.json");
        for file in [&old, &other] {
            fs::File::create(file).unwrap().set_modified(std::time::SystemTime::UNIX_EPOCH).unwrap();
        }
        fs::write(&new, "fresh").unwrap();
        prune(dir.path());
        assert!(!old.exists());
        assert!(new.exists() && other.exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn shared_directories_and_symlinks_are_not_trusted() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("private");
        let cache = |path| DiskCache::background(path, tokio::runtime::Handle::current());
        assert!(cache(dir.clone()).accepts(MIN_SOURCE_BYTES));
        let link = root.path().join("link");
        symlink(&dir, &link).unwrap();
        assert!(!cache(link).accepts(MIN_SOURCE_BYTES));
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!cache(dir).accepts(MIN_SOURCE_BYTES));
    }
}
