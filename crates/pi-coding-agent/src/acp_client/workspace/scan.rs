//! A slow filesystem must not hold up a prompt or its cancellation.
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;

use super::{Difference, Snapshot, take_until};

const SCAN_TIMEOUT: Duration = Duration::from_secs(2);

fn broad_root(root: &Path, home: &Path) -> bool {
    root.parent().is_none() || home.starts_with(root)
}

pub(in crate::acp_client) fn capture(root: &Path, aborted: impl Fn() -> bool) -> Result<Option<Snapshot>, String> {
    let root = root.to_path_buf();
    scan(aborted, move |stop| {
        let root = root.canonicalize().unwrap_or(root);
        let home = crate::config::home_dir();
        if broad_root(&root, &home.canonicalize().unwrap_or(home)) {
            return None;
        }
        take_until(&root, stop)
    })
}

pub(in crate::acp_client) fn compare(
    root: &Path,
    before: Snapshot,
    aborted: impl Fn() -> bool,
) -> Result<Option<(Snapshot, Vec<Difference>)>, String> {
    let root = root.to_path_buf();
    scan(aborted, move |stop| {
        let changes = before.differences_until(&root, stop)?;
        Some((before, changes))
    })
}

/// Only the caller can commit a snapshot. Even a worker stuck inside a filesystem call
/// cannot publish a stale snapshot into the next turn.
fn scan<T: Send + 'static>(
    aborted: impl Fn() -> bool,
    work: impl FnOnce(&dyn Fn() -> bool) -> Option<T> + Send + 'static,
) -> Result<Option<T>, String> {
    if aborted() {
        return Ok(None);
    }
    let (send, recv) = mpsc::sync_channel(1);
    let stop = CancellationToken::new();
    let _stop_on_return = stop.clone().drop_guard();
    let deadline = Instant::now() + SCAN_TIMEOUT;
    std::thread::Builder::new()
        .name("acp-snapshot".into())
        .spawn(move || {
            let _ = send.send(work(&|| stop.is_cancelled()));
        })
        .map_err(|error| format!("Cannot start ACP workspace scan: {error}"))?;
    loop {
        match recv.recv_timeout(Duration::from_millis(25)) {
            Ok(result) => return Ok(result),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err("ACP workspace scan failed".into()),
            Err(mpsc::RecvTimeoutError::Timeout) if aborted() => return Ok(None),
            Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() >= deadline => {
                return Err("Workspace scan timed out. Only reported edits are available for /undo.".into());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_and_its_ancestors_are_not_projects() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("user");
        assert!(broad_root(&home, &home));
        assert!(broad_root(dir.path(), &home));
        assert!(broad_root(dir.path().ancestors().last().unwrap(), &home));
        assert!(!broad_root(&home.join("project"), &home));
    }

    #[test]
    fn abort_does_not_wait_for_blocked_io() {
        let (release, wait) = mpsc::channel();
        let started = std::cell::Cell::new(false);
        let result = scan(
            || started.replace(true),
            move |_| {
                wait.recv_timeout(Duration::from_secs(3)).unwrap();
                Some(1)
            },
        );
        release.send(()).unwrap();
        assert_eq!(result, Ok(None));
    }
}
