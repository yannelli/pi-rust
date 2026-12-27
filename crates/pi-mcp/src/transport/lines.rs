//! Read newline-delimited JSON-RPC messages from a byte stream.

use super::TransportSink;
use crate::error::McpError;
use crate::jsonrpc::JsonRpcMessage;

pub(super) struct JsonRpcLineReader {
    sink: TransportSink,
    max_message_bytes: usize,
    pending: Vec<u8>,
}

impl JsonRpcLineReader {
    pub(super) fn new(sink: TransportSink, max_message_bytes: usize) -> Self {
        Self { sink, max_message_bytes, pending: Vec::new() }
    }

    // Scan only new bytes so each message takes linear time across chunks.
    pub(super) fn read(&mut self, chunk: &[u8]) {
        let mut rest = chunk;
        while let Some(newline) = rest.iter().position(|byte| *byte == b'\n') {
            let line = &rest[..newline];
            rest = &rest[newline + 1..];
            if self.pending.is_empty() {
                self.line(line);
            } else {
                let mut pending = std::mem::take(&mut self.pending);
                pending.extend_from_slice(line);
                self.line(&pending);
            }
        }
        self.pending.extend_from_slice(rest);
        if self.pending.len() > self.max_message_bytes {
            self.pending = Vec::new();
            self.too_large();
        }
    }

    // A final message still needs its newline terminator.
    pub(super) fn end(&mut self) {
        let pending = std::mem::take(&mut self.pending);
        if !String::from_utf8_lossy(&pending).trim().is_empty() {
            self.sink.error(McpError::other("MCP stdio server closed with an incomplete JSON-RPC message"));
        }
    }

    fn line(&self, line: &[u8]) {
        if line.len() > self.max_message_bytes {
            return self.too_large();
        }
        let text = String::from_utf8_lossy(line);
        let text = text.strip_suffix('\r').unwrap_or(&text);
        if text.trim().is_empty() {
            return;
        }
        match JsonRpcMessage::from_json(text) {
            Ok(message) => self.sink.message(message),
            Err(error) => self.sink.error(error),
        }
    }

    fn too_large(&self) {
        self.sink.error(McpError::other(format!("MCP stdio message exceeds {} bytes", self.max_message_bytes)));
    }
}

#[cfg(test)]
mod tests;
