//! A remote overwrite does not open its destination until the client commits the complete transfer.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::errors::Failure;
use crate::fs::{self, Outcome};
use crate::{Handle, Server};

pub(super) struct StagedWrite {
    path: String,
    parents: bool,
    size: usize,
    bytes: Vec<u8>,
    // Only chunks that reached a worker before their predecessors.
    pending: BTreeMap<usize, Vec<u8>>,
}

fn invalid_chunk(path: &str) -> Failure {
    Failure::new("EINVAL", "chunk outside the staged size or over another").path(path)
}

impl StagedWrite {
    pub(super) fn new(path: &str, parents: bool, size: u64, mut first: Vec<u8>) -> Outcome<Self> {
        let too_large = || Failure::new("ENOMEM", "ENOMEM: staged write too large for this machine").path(path);
        let size = usize::try_from(size).map_err(|_| too_large())?;
        let remaining = size.checked_sub(first.len()).ok_or_else(|| invalid_chunk(path))?;
        // Reserve once, but don't zero-fill a size supplied by the peer before those bytes arrive.
        first.try_reserve_exact(remaining).map_err(|_| too_large())?;
        Ok(Self { path: path.into(), parents, size, bytes: first, pending: BTreeMap::new() })
    }

    pub(super) fn put(&mut self, offset: u64, chunk: Vec<u8>) -> Outcome<()> {
        let invalid = || invalid_chunk(&self.path);
        let start = usize::try_from(offset).map_err(|_| invalid())?;
        let end = start.checked_add(chunk.len()).ok_or_else(invalid)?;
        if start < self.bytes.len() || end > self.size {
            return Err(invalid());
        }
        // Received ranges are disjoint. Only the last one starting before end can overlap.
        if let Some((&at, bytes)) = self.pending.range(..end).next_back()
            && at + bytes.len() > start
        {
            return Err(invalid());
        }
        if start == self.bytes.len() {
            self.bytes.extend_from_slice(&chunk);
            while let Some(next) = self.pending.remove(&self.bytes.len()) {
                self.bytes.extend_from_slice(&next);
            }
        } else if !chunk.is_empty() {
            self.pending.insert(start, chunk);
        }
        Ok(())
    }

    pub(super) fn commit(&self) -> Outcome<()> {
        if self.bytes.len() != self.size {
            return Err(Failure::new("EINVAL", "staged write is incomplete").path(&self.path));
        }
        fs::write(&self.path, false, self.parents, &self.bytes).map(|_| ())
    }
}

impl Server {
    /// A commit consumes its handle even on failure. Release the table lock before doing file I/O.
    pub(super) fn staged(&self, id: u64, consume: bool) -> Outcome<Arc<Mutex<StagedWrite>>> {
        let mut handles = self.handles.lock().unwrap();
        let staged = match handles.get(&id) {
            Some(Handle::Staged(staged)) => staged.clone(),
            Some(_) => return Err(Failure::new("EBADF", "not a staged write handle")),
            None => return Err(Failure::new("EBADF", "unknown handle")),
        };
        if consume {
            handles.remove(&id);
        }
        Ok(staged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_impossible_sizes_and_chunks_outside_the_transfer() {
        let open = |size| StagedWrite::new("file", true, size, b"abc".to_vec());
        assert_eq!(open(u64::MAX).err().unwrap().code, "ENOMEM");
        assert_eq!(open(2).err().unwrap().code, "EINVAL");
        let mut staged = open(6).unwrap();
        for offset in [4, u64::MAX] {
            assert_eq!(staged.put(offset, b"def".to_vec()).unwrap_err().code, "EINVAL");
        }
    }

    #[test]
    fn refuses_overlaps_without_filling_a_gap() {
        let mut staged = StagedWrite::new("file", true, 12, b"abc".to_vec()).unwrap();
        staged.put(6, b"ghi".to_vec()).unwrap();
        for offset in [0, 2, 4, 6, 8] {
            assert_eq!(staged.put(offset, b"xyz".to_vec()).unwrap_err().code, "EINVAL");
        }
        staged.put(9, b"jkl".to_vec()).unwrap();
        assert_eq!(staged.bytes, b"abc");
        staged.put(3, b"def".to_vec()).unwrap();
        assert_eq!(staged.bytes, b"abcdefghijkl");
    }
}
