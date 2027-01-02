//! Running another program in place of pi.

use std::collections::BTreeMap;
use std::process::Command;
use std::sync::Mutex;

use pi_ai::env::ChildProcessEnv as _;

/// The program that takes the terminal after pi exits (`ctx.shutdown({ then })`).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub struct NextProgram {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Added to the environment of pi.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

static NEXT: Mutex<Option<NextProgram>> = Mutex::new(None);

/// Makes the end of the process start `next` in place of pi.
pub fn set_next(next: NextProgram) {
    *NEXT.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(next);
}

pub fn take_next() -> Option<NextProgram> {
    NEXT.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take()
}

impl NextProgram {
    /// Runs the program as [`replace`] does; the exit code is 1 when it does not start.
    pub fn run(&self) -> i32 {
        let mut command = Command::new(&self.command);
        command.args(&self.args).child_process_env().envs(&self.env);
        replace(&mut command).unwrap_or_else(|error| {
            eprintln!("Error: cannot start {}: {error}", self.command);
            1
        })
    }
}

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
