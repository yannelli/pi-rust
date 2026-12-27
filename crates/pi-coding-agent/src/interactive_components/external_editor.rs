//! Editing text in an external editor (upstream `modes/interactive/external-editor.ts`).

use std::io::Write;
use std::path::Path;
use std::process::Stdio;

/// How an external edit ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternalEditorResult {
    /// The editor exited with status 0; the file content without a final newline.
    Complete(String),
    /// The editor could not start or exited with an error; upstream's message for it.
    Failed(String),
}

/// The configured editor command: `$VISUAL`, `$EDITOR`, then `notepad` or `nano`.
pub fn default_editor_command() -> String {
    ["VISUAL", "EDITOR"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_else(|| if cfg!(windows) { "notepad" } else { "nano" }.to_string())
}

/// `code N`, else the signal name, as upstream prints `code ?? signal`.
fn exit_text(status: std::process::ExitStatus) -> String {
    if let Some(code) = status.code() {
        return format!("code {code}");
    }
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return signal_name(signal);
    }
    status.to_string()
}

/// Node's name of a signal that ends a process.
#[cfg(unix)]
fn signal_name(signal: i32) -> String {
    use rustix::process::Signal;
    let names = [
        (Signal::HUP, "SIGHUP"),
        (Signal::INT, "SIGINT"),
        (Signal::QUIT, "SIGQUIT"),
        (Signal::ILL, "SIGILL"),
        (Signal::TRAP, "SIGTRAP"),
        (Signal::ABORT, "SIGABRT"),
        (Signal::BUS, "SIGBUS"),
        (Signal::FPE, "SIGFPE"),
        (Signal::KILL, "SIGKILL"),
        (Signal::USR1, "SIGUSR1"),
        (Signal::SEGV, "SIGSEGV"),
        (Signal::USR2, "SIGUSR2"),
        (Signal::PIPE, "SIGPIPE"),
        (Signal::ALARM, "SIGALRM"),
        (Signal::TERM, "SIGTERM"),
        (Signal::XCPU, "SIGXCPU"),
        (Signal::XFSZ, "SIGXFSZ"),
        (Signal::SYS, "SIGSYS"),
    ];
    let name = names.iter().find(|(known, _)| known.as_raw() == signal);
    name.map_or_else(|| format!("signal {signal}"), |(_, name)| (*name).to_string())
}

/// A fresh `pi-editor-*` directory under the temp dir, removed on drop.
struct TempDirectory(std::path::PathBuf);

impl TempDirectory {
    fn create(base: &Path) -> std::io::Result<Self> {
        for attempt in 0u32..100 {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.subsec_nanos())
                .unwrap_or_default();
            let name = format!("pi-editor-{:x}{:08x}{attempt}", std::process::id(), nanos);
            let path = base.join(name);
            match crate::agent_session::output_file::create_private_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(std::io::Error::other("could not create a temporary directory"))
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Writes `content` to a temporary `prompt.md`, runs `command` on it with the terminal attached,
/// and reads the result back. The command is split on spaces; Windows runs it through the shell.
pub async fn edit_in_external_editor(command: &str, content: &str) -> ExternalEditorResult {
    edit_in(&std::env::temp_dir(), command, content).await
}

/// A failed file call, in Node's words. Callers start the editor from key handlers, so a full or
/// unwritable temp dir ends here instead of failing the handler.
fn file_failed(error: &std::io::Error, syscall: &str, path: &Path) -> ExternalEditorResult {
    let error = pi_js::JsError::from_io(error, syscall, Some(&path.display().to_string()));
    ExternalEditorResult::Failed(format!("External editor failed: {}; prompt unchanged", error.message))
}

async fn edit_in(base: &Path, command: &str, content: &str) -> ExternalEditorResult {
    let failed = |message: String| ExternalEditorResult::Failed(message);
    let directory = match TempDirectory::create(base) {
        Ok(directory) => directory,
        Err(error) => return file_failed(&error, "mkdtemp", &base.join("pi-editor-XXXXXX")),
    };
    let path = directory.0.join("prompt.md");
    if let Err(error) = std::fs::write(&path, content) {
        return file_failed(&error, "open", &path);
    }
    let mut stdout = std::io::stdout();
    let _ = write!(stdout, "Launching external editor: {command}\nPi will resume when the editor exits.\n");
    let _ = stdout.flush();

    let mut parts = command.split(' ');
    let editor = parts.next().unwrap_or_default();
    let mut child = if cfg!(windows) {
        let mut shell = tokio::process::Command::new("cmd");
        shell.arg("/C").arg(editor).args(parts).arg(&path);
        shell
    } else {
        let mut direct = tokio::process::Command::new(editor);
        direct.args(parts).arg(&path);
        direct
    };
    child.stdin(Stdio::inherit()).stdout(Stdio::inherit()).stderr(Stdio::inherit());
    match child.status().await {
        Ok(status) if status.success() => {}
        Ok(status) => return failed(format!("External editor exited with {}; prompt unchanged", exit_text(status))),
        Err(_) => return failed(format!("Failed to launch external editor: {command}")),
    }
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
            ExternalEditorResult::Complete(text.strip_suffix('\n').unwrap_or(text).to_string())
        }
        Err(error) => file_failed(&error, "open", &path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Upstream #10585: a full or unwritable temp dir must fail the edit, not the key handler.
    #[tokio::test]
    async fn reports_a_temp_dir_it_cannot_write_to() {
        let root = tempfile::tempdir().unwrap();
        let ExternalEditorResult::Failed(message) = edit_in(&root.path().join("missing"), "true", "original").await
        else {
            panic!("the edit should fail");
        };
        assert!(message.starts_with("External editor failed: ENOENT"), "{message}");
        assert!(message.ends_with("; prompt unchanged"), "{message}");
    }

    // Upstream #11592: failures must be reported, not silently ignored.
    #[cfg(unix)]
    #[tokio::test]
    async fn reports_an_editor_that_fails_or_cannot_be_launched() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let script = root.path().join("killed.sh");
        std::fs::write(&script, "#!/bin/sh\nkill -TERM $$\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        for (command, message) in [
            (script.to_str().unwrap(), "External editor exited with SIGTERM; prompt unchanged"),
            ("false", "External editor exited with code 1; prompt unchanged"),
            ("pi-no-such-editor --wait", "Failed to launch external editor: pi-no-such-editor --wait"),
        ] {
            let result = edit_in(root.path(), command, "original").await;
            assert_eq!(result, ExternalEditorResult::Failed(message.into()));
        }
    }
}
