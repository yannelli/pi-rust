//! Shell resolution and process-tree kills of the local environment.

use std::path::Path;

use crate::env::{ExecutionError, ExecutionErrorCode};

#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// How a string command reaches the shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommandTransport {
    /// As the last argument.
    Argv,
    /// On standard input (legacy WSL `bash.exe`).
    Stdin,
    /// In the environment variable [`SHELL_COMMAND_ENV_VAR`] (bash on Windows).
    Env,
}

/// The environment variable that carries the command under [`CommandTransport::Env`].
pub(crate) const SHELL_COMMAND_ENV_VAR: &str = "PI_BASH_COMMAND";

/// Bash builds for Windows (Git Bash, MSYS2, Cygwin) cut quoted arguments after about 8 KB and split unquoted
/// ones at newlines (upstream #12340), so `bash -c <command>` can run only part of a command. An environment
/// variable arrives whole. The runner unsets it before the command runs, on the command's first line so that line
/// numbers match `bash -c`, and fails for callers that append the command to the arguments instead.
const WINDOWS_ENV_COMMAND_RUNNER: &str = r#": "${PI_BASH_COMMAND?pi: the command was not passed in PI_BASH_COMMAND}"; eval -- "unset PI_BASH_COMMAND; $PI_BASH_COMMAND""#;

/// A shell program, the arguments before the command, and how the command reaches it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShellConfig {
    pub shell: String,
    pub args: Vec<String>,
    pub transport: CommandTransport,
}

/// Node's `path.win32.normalize` for drive and rooted paths: `/` becomes `\`, empty and `.`
/// segments drop, and `..` removes the previous segment.
fn win32_normalize(path: &str) -> String {
    let path = path.replace('/', "\\");
    let bytes = path.as_bytes();
    let drive = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' { &path[..2] } else { "" };
    let after_drive = &path[drive.len()..];
    let rooted = after_drive.starts_with('\\');
    let mut segments: Vec<&str> = Vec::new();
    for segment in after_drive.split('\\') {
        match segment {
            "" | "." => {}
            ".." => match segments.last() {
                Some(&last) if last != ".." => {
                    segments.pop();
                }
                _ if rooted => {}
                _ => segments.push(".."),
            },
            _ => segments.push(segment),
        }
    }
    let mut tail = segments.join("\\");
    if tail.is_empty() {
        if !rooted {
            tail.push('.');
        }
    } else if after_drive.ends_with('\\') {
        tail.push('\\');
    }
    format!("{drive}{}{tail}", if rooted { "\\" } else { "" })
}

/// The legacy WSL launcher, `bash.exe` under `System32` or `Sysnative` of `system_root`, reads
/// commands from stdin. Without `system_root` only the conventional `C:\Windows` paths count.
fn is_legacy_wsl_bash_path(path: &str, system_root: Option<&str>) -> bool {
    let normalized = win32_normalize(path).to_lowercase();
    if let Some(root) = system_root.filter(|root| !root.is_empty()) {
        if !matches!(root.as_bytes(), [letter, b':', b'\\' | b'/', ..] if letter.is_ascii_alphabetic()) {
            return false;
        }
        return ["System32", "Sysnative"]
            .iter()
            .any(|directory| normalized == win32_normalize(&format!("{root}\\{directory}\\bash.exe")).to_lowercase());
    }
    matches!(
        normalized.as_bytes(),
        [b'a'..=b'z', b':', b'\\', rest @ ..]
            if rest == b"windows\\system32\\bash.exe" || rest == b"windows\\sysnative\\bash.exe"
    )
}

/// `bash.exe` or `bash`. Launchers under `WindowsApps` start WSL, which does not receive Windows environment variables.
fn is_windows_bash_path(path: &str) -> bool {
    let normalized = win32_normalize(path).to_lowercase();
    let mut segments = normalized.split('\\').rev();
    matches!(segments.next(), Some("bash.exe" | "bash")) && !segments.any(|segment| segment == "windowsapps")
}

fn bash_shell_config(shell: String) -> ShellConfig {
    bash_shell_config_on(shell, cfg!(windows))
}

fn bash_shell_config_on(shell: String, windows: bool) -> ShellConfig {
    let (args, transport) = if is_legacy_wsl_bash_path(&shell, std::env::var("SystemRoot").ok().as_deref()) {
        (vec!["-s".into()], CommandTransport::Stdin)
    } else if windows && is_windows_bash_path(&shell) {
        (vec!["-c".into(), WINDOWS_ENV_COMMAND_RUNNER.into()], CommandTransport::Env)
    } else {
        (vec!["-c".into()], CommandTransport::Argv)
    };
    ShellConfig { shell, args, transport }
}

/// The first `name` on `PATH` (upstream runs `which bash` or `where bash.exe`).
fn find_on_path(name: &str) -> Option<String> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
        .map(|path| path.to_string_lossy().into_owned())
}

/// Git for Windows reports its POSIX shell as `<root>\usr\bin\sh.exe`.
const GIT_FOR_WINDOWS_SHELL_SUFFIX: &str = "\\usr\\bin\\sh.exe";

/// `<root>\bin\bash.exe` for a `git var GIT_SHELL_PATH` of `<root>\usr\bin\sh.exe`. That launcher sets up
/// `MSYSTEM` and `PATH` for `usr\bin\bash.exe`.
fn git_bash_of_git_shell(git_shell: &str) -> Option<String> {
    let git_shell = win32_normalize(git_shell);
    let root_len = git_shell.len().checked_sub(GIT_FOR_WINDOWS_SHELL_SUFFIX.len())?;
    if !git_shell.as_bytes()[root_len..].eq_ignore_ascii_case(GIT_FOR_WINDOWS_SHELL_SUFFIX.as_bytes()) {
        return None;
    }
    Some(win32_normalize(&format!("{}\\bin\\bash.exe", &git_shell[..root_len])))
}

/// Git Bash of the Git for Windows installation whose `git.exe` is on `PATH`, wherever it is installed
/// (`git var GIT_SHELL_PATH`, Git 2.47+).
fn find_git_bash_of_git_on_path() -> Option<String> {
    let git = find_on_path("git.exe")?;
    let mut command = std::process::Command::new(git);
    command
        .args(["var", "GIT_SHELL_PATH"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().ok()?;
    let started = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < std::time::Duration::from_secs(5) => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut stdout = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut stdout).ok()?;
    if !status.success() {
        return None;
    }
    git_bash_of_git_shell(stdout.trim()).filter(|bash| Path::new(bash).exists())
}

/// The shell for string commands: `custom` when given, else Git Bash under Program Files, Git Bash of `git.exe`
/// on `PATH`, or `bash.exe` on `PATH` on Windows, and `/bin/bash`, `bash` on `PATH`, or `sh` elsewhere.
pub(crate) fn shell_config(custom: Option<&str>) -> Result<ShellConfig, ExecutionError> {
    if let Some(custom) = custom.filter(|custom| !custom.is_empty()) {
        if Path::new(custom).exists() {
            // A relative path names the file found relative to this process, not a program on `PATH`.
            let config = bash_shell_config(custom.to_string());
            let absolute = std::path::absolute(custom).map(|path| path.to_string_lossy().into_owned());
            return Ok(ShellConfig { shell: absolute.unwrap_or(config.shell), ..config });
        }
        let message = format!("Custom shell path not found: {custom}");
        return Err(ExecutionError::new(ExecutionErrorCode::ShellUnavailable, message));
    }
    if cfg!(windows) {
        let candidates: Vec<String> = ["ProgramFiles", "ProgramFiles(x86)"]
            .iter()
            .filter_map(|name| std::env::var(name).ok())
            .map(|root| format!("{root}\\Git\\bin\\bash.exe"))
            .collect();
        if let Some(found) = candidates.iter().find(|candidate| Path::new(candidate).exists()) {
            return Ok(bash_shell_config(found.clone()));
        }
        // Before the generic lookup, which usually finds the WSL launcher in System32 first.
        if let Some(found) = find_git_bash_of_git_on_path() {
            return Ok(bash_shell_config(found));
        }
        if let Some(found) = find_on_path("bash.exe") {
            return Ok(bash_shell_config(found));
        }
        let searched: Vec<String> = candidates.iter().map(|path| format!("  {path}")).collect();
        let message = format!(
            "No bash shell found. Options:\n  1. Install Git for Windows: https://git-scm.com/download/win\n  2. Add your bash to PATH (Cygwin, MSYS2, etc.)\n  3. Configure an explicit shellPath\n\nSearched Git Bash in:\n{}\n  the Git for Windows installation of git.exe on PATH",
            searched.join("\n")
        );
        return Err(ExecutionError::new(ExecutionErrorCode::ShellUnavailable, message));
    }
    if Path::new("/bin/bash").exists() {
        return Ok(bash_shell_config("/bin/bash".into()));
    }
    if let Some(found) = find_on_path("bash") {
        return Ok(bash_shell_config(found));
    }
    Ok(ShellConfig { shell: "sh".into(), args: vec!["-c".into()], transport: CommandTransport::Argv })
}

/// Make `command` start in a new session without a controlling terminal, as Node's `detached` does,
/// so it cannot open the terminal through `/dev/tty` and take its foreground process group. The
/// command also leads a new process group, which `kill_process_tree` signals.
#[cfg(unix)]
#[allow(unsafe_code)]
pub fn run_in_new_session(command: &mut tokio::process::Command) {
    // SAFETY: the hook runs between fork and exec and only makes the async-signal-safe setsid call.
    unsafe {
        command.pre_exec(|| rustix::process::setsid().map(drop).map_err(Into::into));
    }
}

/// Kill a process and its descendants: its process group on Unix, `taskkill /F /T` on Windows. Best effort.
#[cfg(unix)]
pub(crate) fn kill_process_tree(pid: u32) {
    use rustix::process::{Pid, Signal, kill_process, kill_process_group};
    let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) else { return };
    if kill_process_group(pid, Signal::KILL).is_err() {
        let _ = kill_process(pid, Signal::KILL);
    }
}

/// `%SystemRoot%`, or `C:\Windows` when it is unset or empty.
#[cfg(any(windows, test))]
fn windows_directory(system_root: Option<std::ffi::OsString>) -> std::path::PathBuf {
    system_root.filter(|root| !root.is_empty()).map(Into::into).unwrap_or_else(|| "C:\\Windows".into())
}

/// Kill a process and its descendants: its process group on Unix, `taskkill /F /T` on Windows. Best effort.
#[cfg(windows)]
pub(crate) fn kill_process_tree(pid: u32) {
    use std::os::windows::process::CommandExt;
    let root = windows_directory(std::env::var_os("SystemRoot"));
    let _ = std::process::Command::new(root.join("System32").join("taskkill.exe"))
        .args(["/F", "/T", "/PID", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

/// The exit code of a finished process; a signal is `128 + signal`.
pub(crate) fn exit_code(status: std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return 128 + signal;
    }
    status.code().unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_wsl_launchers_follow_the_windows_directory() {
        let cases = [
            ("C:\\Windows\\System32\\bash.exe", None, true),
            ("c:/windows/sysnative/BASH.EXE", None, true),
            ("D:\\WinNT\\System32\\bash.exe", Some("D:\\WinNT"), true),
            ("D:\\WinNT\\Sysnative\\bash.exe", Some("D:\\WinNT"), true),
            ("D:/WinNT/./System32/../System32/bash.exe", Some("D:\\WinNT\\"), true),
            ("D:\\WinNT\\System32\\bash.exe", Some(""), false),
            ("D:\\WinNT\\System32\\bash.exe", None, false),
            ("C:\\Windows\\System32\\bash.exe", Some("D:\\WinNT"), false),
            ("E:\\Windows\\System32\\bash.exe", Some("D:\\WinNT"), false),
            ("D:\\WinNT\\System32\\bash.exe", Some("WinNT"), false),
            ("C:\\Git\\bin\\bash.exe", None, false),
        ];
        for (path, root, expected) in cases {
            assert_eq!(is_legacy_wsl_bash_path(path, root), expected, "{path} with SystemRoot={root:?}");
        }
    }

    // Upstream #12340: bash on Windows cuts long arguments and splits them at newlines.
    #[test]
    fn windows_bash_gets_the_command_in_an_environment_variable() {
        let config = |path: &str, windows| bash_shell_config_on(path.into(), windows);
        for path in ["C:\\Program Files\\Git\\bin\\bash.exe", "C:/msys64/usr/bin/BASH.EXE", "D:\\cygwin64\\bin\\bash"] {
            let found = config(path, true);
            assert_eq!((found.args.len(), found.transport), (2, CommandTransport::Env), "{path}");
            assert_eq!(config(path, false).transport, CommandTransport::Argv, "{path}");
        }
        for path in [
            "C:\\Users\\me\\AppData\\Local\\Microsoft\\WindowsApps\\bash.exe",
            "C:\\Users\\me\\AppData\\Local\\Microsoft\\WindowsApps\\Canonical.Ubuntu\\bash.exe",
            "C:\\Program Files\\Git\\usr\\bin\\dash.exe",
        ] {
            let found = config(path, true);
            assert_eq!(
                (found.args.as_slice(), found.transport),
                (["-c".into()].as_slice(), CommandTransport::Argv),
                "{path}"
            );
        }
    }

    #[test]
    fn git_bash_is_the_launcher_of_the_reported_git_for_windows_root() {
        let cases = [
            ("C:/Portable/PortableGit/usr/bin/sh.exe", Some("C:\\Portable\\PortableGit\\bin\\bash.exe")),
            ("G:\\Programmi Aggiuntivi\\Git\\USR\\BIN\\SH.EXE", Some("G:\\Programmi Aggiuntivi\\Git\\bin\\bash.exe")),
            ("D:/Tools/sh.exe", None),
            ("sh.exe", None),
            ("", None),
        ];
        for (git_shell, expected) in cases {
            assert_eq!(git_bash_of_git_shell(git_shell).as_deref(), expected, "{git_shell}");
        }
    }

    #[test]
    fn an_empty_system_root_falls_back_to_the_default_windows_directory() {
        let default = std::path::PathBuf::from("C:\\Windows");
        assert_eq!(windows_directory(None), default);
        assert_eq!(windows_directory(Some("".into())), default);
        assert_eq!(windows_directory(Some("D:\\WinNT".into())), std::path::PathBuf::from("D:\\WinNT"));
    }
}
