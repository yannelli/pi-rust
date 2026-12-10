//! Descriptors above stderr that the process inherited, such as extra stdio pipes from a Node
//! parent. As in Node, `fs` calls on their numbers use them.
#![allow(unsafe_code)]

use std::collections::BTreeMap;
use std::fs::File;
use std::sync::{Mutex, OnceLock};

struct Inherited {
    files: Mutex<BTreeMap<u64, File>>,
    first_free: u64,
}

static INHERITED: OnceLock<Inherited> = OnceLock::new();

/// Take ownership of the open descriptors above stderr. Call before the process opens any.
pub(crate) fn capture() {
    INHERITED.get_or_init(|| {
        let files = open_descriptors();
        let first_free = files.keys().next_back().map_or(3, |fd| fd + 1);
        Inherited { files: Mutex::new(files), first_free }
    });
}

#[cfg(unix)]
fn open_descriptors() -> BTreeMap<u64, File> {
    use std::os::fd::FromRawFd;
    let Ok(listing) = std::fs::read_dir("/dev/fd") else { return BTreeMap::new() };
    let listed: Vec<i32> =
        listing.filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok()).filter(|fd| *fd > 2).collect();
    // The listing's own descriptor is closed by now, so the check below drops it.
    listed
        .into_iter()
        // SAFETY: F_GETFD only reads the descriptor's flags.
        .filter(|fd| unsafe { libc::fcntl(*fd, libc::F_GETFD) } >= 0)
        // SAFETY: this runs first in `main`, so no other owner of these descriptors exists.
        .map(|fd| (fd as u64, unsafe { File::from_raw_fd(fd) }))
        .collect()
}

#[cfg(not(unix))]
fn open_descriptors() -> BTreeMap<u64, File> {
    BTreeMap::new()
}

/// The inherited descriptor with this number; the caller owns it from here on.
pub(crate) fn take(fd: u64) -> Option<File> {
    INHERITED.get()?.files.lock().unwrap_or_else(|poison| poison.into_inner()).remove(&fd)
}

/// The lowest number above every inherited descriptor, where `fs` numbering starts.
pub(crate) fn first_free() -> u64 {
    INHERITED.get().map_or(3, |inherited| inherited.first_free)
}
