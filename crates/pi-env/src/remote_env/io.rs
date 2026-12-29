//! Whole-file reads and writes, and directory listings, over daemon handles.

use std::collections::VecDeque;

use pi_chord::Context;
use pi_durable::env::{FileError, FileErrorCode, FileInfo, FileResult};
use serde_json::Value;

use super::readers::{Handle, joined, read_range, to_info};
use super::{RemoteExecutionEnv, object};
use crate::connection::{Json, RemoteError, RequestOptions};
use crate::errors::{Failure, aborted, to_file_error};
use crate::paths::PathStyle;

/// Node's `readFile`: chunk of known-size reads, chunk of unknown-size reads, and the largest file it reads.
const READ_FILE_CHUNK: u64 = 512 * 1024;
const READ_FILE_UNKNOWN_CHUNK: u64 = 64 * 1024;
const READ_FILE_MAX: u64 = (1 << 31) - 1;
/// Node's `writeFile` writes at most this much per call and checks for an abort before each.
const WRITE_CHUNK: usize = 512 * 1024;
const WRITE_DEPTH: usize = 8;

/// The bytes a `readdir` entry sorts by: its raw name bytes, else its UTF-8 name.
fn sort_key(entry: &Value) -> Vec<u8> {
    match entry.get("raw").and_then(Value::as_array) {
        Some(raw) => raw.iter().map(|byte| byte.as_u64().unwrap_or(0) as u8).collect(),
        None => entry.get("name").and_then(Value::as_str).unwrap_or("").as_bytes().to_vec(),
    }
}

impl RemoteExecutionEnv {
    /// Node's `readFile` over a file opened like `open(path, "r")`.
    pub(super) async fn read_file(&self, path: &str, context: &Context) -> FileResult<Vec<u8>> {
        self.file_op(path, context, false, |resolved| async move {
            let (handle, json) = self
                .open("open", object(&[("path", resolved.clone().into()), ("mode", "read".into())]), &resolved)
                .await?;
            let result = read_opened(&handle, &json, &resolved, context).await;
            handle.close().await;
            result
        })
        .await
    }

    /// Stage multi-chunk overwrites when supported and check for cancellation again before commit.
    /// Appends and older daemons write each chunk directly to the open file.
    pub(super) async fn write(&self, path: &str, content: &[u8], append: bool, context: &Context) -> FileResult<()> {
        self.file_op(path, context, append, |resolved| async move {
            let first = content[..content.len().min(WRITE_CHUNK)].to_vec();
            let options = RequestOptions { payload: first, ..Default::default() };
            if content.len() <= WRITE_CHUNK {
                let json = object(&[("path", resolved.into()), ("append", append.into())]);
                self.connection.request("write", json, options).await?;
                return Ok(());
            }

            let (session, info) = self.connection.session_info().await?;
            let mode = WriteMode::select(append, info.features.as_deref());
            let json = mode.open(&resolved, content.len());
            let reply = self.connection.request_now("write", json, session, options);
            let connection = self.connection.clone();
            let style = PathStyle::of_info(&info);
            // If this future is dropped before the opening reply, still collect and close its handle.
            let opening = tokio::spawn(async move {
                let reply = reply.await?;
                let id = reply
                    .json
                    .get("handle")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| RemoteError::lost("Missing write handle from pi-env"))?;
                let handle = Handle { connection, id, session, path: resolved, style };
                Ok(OpenWrite { handle, finished: false })
            });
            let mut write = joined(opening.await)?;
            let result = write.chunks(content, mode, context).await;
            write.finished = true;
            if result.is_ok() && mode == WriteMode::Staged {
                write.handle.request("commit", Json::new(), Vec::new(), None).await?;
            } else {
                write.handle.close().await;
            }
            result
        })
        .await
    }

    pub(super) async fn list(&self, resolved: String, context: &Context) -> Result<Vec<FileInfo>, Failure> {
        let (handle, _) = self.open("opendir", object(&[("path", resolved.clone().into())]), &resolved).await?;
        let mut entries: Vec<Value> = Vec::new();
        let listed = async {
            loop {
                let reply = handle.request("readdir", object(&[("max", 1000.into())]), Vec::new(), None).await?;
                if let Some(Value::Array(page)) = reply.get("entries") {
                    entries.extend(page.iter().cloned());
                }
                if reply.get("done") == Some(&Value::Bool(true)) {
                    return Ok::<_, RemoteError>(());
                }
            }
        }
        .await;
        handle.close().await;
        listed?;
        // Node's `readdir` fails on any entry it cannot lstat. libuv sorts names by their bytes on POSIX; on Windows
        // it keeps the file system's order, which the daemon reports.
        let style = handle.style;
        if style == PathStyle::Posix {
            entries.sort_by_cached_key(sort_key);
        }
        let mut infos = Vec::new();
        for entry in entries {
            if context.is_cancelled() {
                return Err(aborted(Some(&resolved)).into());
            }
            let entry_path = style.resolve(&resolved, entry.get("name").and_then(Value::as_str).unwrap_or(""));
            if let Some(Value::Object(error)) = entry.get("error") {
                return Err(to_file_error(&RemoteError::new(error.clone()), Some(&entry_path)).into());
            }
            if let Some(Value::Object(info)) = entry.get("info")
                && let Ok(info) = to_info(&entry_path, info, style)
            {
                infos.push(info);
            }
        }
        Ok(infos)
    }
}

async fn read_opened(handle: &Handle, json: &Json, resolved: &str, context: &Context) -> Result<Vec<u8>, Failure> {
    if let Some(Value::Object(error)) = json.get("statError") {
        return Err(RemoteError::new(error.clone()).into());
    }
    if context.is_cancelled() {
        return Err(aborted(Some(resolved)).into());
    }
    let stat = json.get("stat").and_then(Value::as_object);
    let regular = stat.and_then(|stat| stat.get("kind")).and_then(Value::as_str) == Some("file");
    let size = if regular { stat.and_then(|stat| stat.get("size")).and_then(Value::as_u64).unwrap_or(0) } else { 0 };
    if size > READ_FILE_MAX {
        let message = format!("File size ({size}) is greater than 2 GiB");
        return Err(FileError::new(FileErrorCode::Unknown, message, Some(resolved.into())).into());
    }
    if size == 0 {
        // Unknown size: sequential reads until the end, as for FIFOs and devices.
        let mut bytes = Vec::new();
        loop {
            if context.is_cancelled() {
                return Err(aborted(Some(resolved)).into());
            }
            let chunk = handle.pread(None, READ_FILE_UNKNOWN_CHUNK).await?;
            if chunk.is_empty() {
                return Ok(bytes);
            }
            bytes.extend_from_slice(&chunk);
        }
    }
    if size <= READ_FILE_CHUNK {
        return Ok(handle.pread(Some(0), size).await?);
    }
    match read_range(handle, 0, size, READ_FILE_CHUNK, || context.is_cancelled()).await? {
        Some(bytes) => Ok(bytes),
        None => Err(aborted(Some(resolved)).into()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WriteMode {
    Append,
    Overwrite,
    Staged,
}

impl WriteMode {
    fn select(append: bool, features: Option<&[String]>) -> Self {
        if append {
            Self::Append
        } else if features.is_some_and(|features| features.iter().any(|feature| feature == "stagedWrite")) {
            Self::Staged
        } else {
            Self::Overwrite
        }
    }

    fn open(self, path: &str, size: usize) -> Json {
        match self {
            Self::Staged => object(&[("path", path.into()), ("stage", true.into()), ("size", size.into())]),
            _ => object(&[("path", path.into()), ("append", (self == Self::Append).into()), ("keep", true.into())]),
        }
    }
}

struct OpenWrite {
    handle: Handle,
    finished: bool,
}

impl Drop for OpenWrite {
    fn drop(&mut self) {
        if !self.finished {
            let close = self.handle.send_now("close", Json::new(), Vec::new());
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                runtime.spawn(close);
            }
        }
    }
}

impl OpenWrite {
    async fn chunks(&self, content: &[u8], mode: WriteMode, context: &Context) -> Result<(), Failure> {
        let mut pending = VecDeque::with_capacity(WRITE_DEPTH);
        let mut cancelled = false;
        for (index, chunk) in content[WRITE_CHUNK..].chunks(WRITE_CHUNK).enumerate() {
            if mode != WriteMode::Append && context.is_cancelled() {
                cancelled = true;
                break;
            }
            let (op, json) = match mode {
                WriteMode::Staged => ("stageChunk", object(&[("offset", ((index + 1) * WRITE_CHUNK).into())])),
                _ => ("writeChunk", Json::new()),
            };
            pending.push_back(self.handle.send_now(op, json, chunk.to_vec()));
            if pending.len() >= WRITE_DEPTH {
                pending.pop_front().unwrap().await?;
            }
        }
        // A failed chunk takes precedence over a later cancellation.
        for reply in pending {
            reply.await?;
        }
        if cancelled || (mode == WriteMode::Staged && context.is_cancelled()) {
            return Err(aborted(Some(&self.handle.path)).into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_daemons_and_appends_keep_the_file_open_for_chunks() {
        for features in [None, Some(&["listFiles".to_string()][..])] {
            let mode = WriteMode::select(false, features);
            assert_eq!(mode, WriteMode::Overwrite);
            assert_eq!(
                mode.open("p", 600_000),
                object(&[("path", "p".into()), ("append", false.into()), ("keep", true.into())])
            );
        }
        let features = ["stagedWrite".to_string()];
        let append = WriteMode::select(true, Some(&features));
        assert_eq!(append, WriteMode::Append);
        assert_eq!(
            append.open("p", 600_000),
            object(&[("path", "p".into()), ("append", true.into()), ("keep", true.into())])
        );
    }
}
