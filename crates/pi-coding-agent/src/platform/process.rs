//! Running another program in place of pi.

use std::process::Command;

/// Runs `command` with this process's terminal in place of pi. On Unix the program replaces the
/// process, so this returns only an error. Elsewhere pi waits and returns the exit code.
#[cfg(unix)]
pub fn replace(command: &mut Command) -> std::io::Result<i32> {
    use std::os::unix::process::CommandExt;
    Err(command.exec())
}

#[cfg(not(unix))]
pub fn replace(command: &mut Command) -> std::io::Result<i32> {
    command.status().map(|status| status.code().unwrap_or(1))
}
