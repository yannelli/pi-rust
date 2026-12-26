//! Keep factory and session_start output off the terminal owned by the early editor.
use std::sync::{Arc, Mutex};

use pi_js::{OutputSink, OutputStream, StdOutput};

tokio::task_local! {
    pub(crate) static STARTUP_OUTPUT: Arc<StartupOutput>;
}

const LIMIT: usize = 256 * 1024;

pub(crate) struct StartupOutput {
    buffer: Mutex<Option<Vec<u8>>>,
}

impl StartupOutput {
    pub fn new() -> Self {
        Self { buffer: Mutex::new(Some(Vec::new())) }
    }

    /// Only terminal output was captured. The editor owns stdout even when stderr is redirected.
    pub fn flush_to_terminal(&self) {
        if let Some(mut text) = self.finish() {
            text.push('\n');
            StdOutput.write(OutputStream::Stdout, text.as_bytes());
        }
    }

    pub fn finish(&self) -> Option<String> {
        let bytes = self.buffer.lock().unwrap().take()?;
        if bytes.is_empty() {
            return None;
        }
        let mut text = pi_tui::strip_terminal_sequences(&String::from_utf8_lossy(&bytes));
        text.retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
        Some(text.trim_end().to_owned())
    }
}

impl OutputSink for StartupOutput {
    fn write(&self, stream: OutputStream, bytes: &[u8]) {
        if self.is_tty(stream)
            && let Some(buffer) = self.buffer.lock().unwrap().as_mut()
        {
            if buffer.len() <= LIMIT {
                let len = bytes.len().min(LIMIT - buffer.len());
                buffer.extend_from_slice(&bytes[..len]);
                if len < bytes.len() {
                    buffer.extend_from_slice(b"\nExtension output truncated");
                }
            }
            return;
        }
        StdOutput.write(stream, bytes);
    }

    fn is_tty(&self, stream: OutputStream) -> bool {
        StdOutput.is_tty(stream)
    }

    fn terminal_size(&self) -> Option<(u16, u16)> {
        StdOutput.terminal_size()
    }

    fn is_process_stdio(&self) -> bool {
        true
    }
}
