//! Commands that start in a new session, with standard output and error piped back.
//!
//! On Unix a command leads a new session, as [`run_in_new_session`](super::run_in_new_session)
//! describes. `fork`, which that needs, copies this process's page tables, and the child tears
//! them down again when it execs: about 0.8 ms per command with pi's memory, on the thread that
//! starts it. On Linux a command starts with `posix_spawn` instead, whose child borrows this
//! process's memory until it execs, and its exit is awaited through a pidfd. Elsewhere, and where
//! `posix_spawn` cannot do exactly what Tokio's `Command` does, Tokio starts it.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};

use tokio::io::{AsyncRead, AsyncWrite};

/// The writing end of a child's standard input.
pub type ChildInput = Box<dyn AsyncWrite + Send + Unpin>;
/// The reading end of a child's standard output or error.
pub type ChildOutput = Box<dyn AsyncRead + Send + Unpin>;

/// A command that runs in a new session, reads `/dev/null` or a pipe, and writes to pipes.
#[derive(Clone, Debug)]
pub struct SessionCommand {
    program: OsString,
    args: Vec<OsString>,
    env_clear: bool,
    /// Variables set (`Some`) or removed (`None`), in order.
    env: Vec<(OsString, Option<OsString>)>,
    cwd: Option<PathBuf>,
    piped_stdin: bool,
    kill_on_drop: bool,
    no_window: bool,
}

impl SessionCommand {
    pub fn new(program: impl AsRef<OsStr>) -> Self {
        Self {
            program: program.as_ref().to_owned(),
            args: Vec::new(),
            env_clear: false,
            env: Vec::new(),
            cwd: None,
            piped_stdin: false,
            kill_on_drop: false,
            no_window: false,
        }
    }

    pub fn arg(&mut self, arg: impl AsRef<OsStr>) -> &mut Self {
        self.args.push(arg.as_ref().to_owned());
        self
    }

    pub fn args<I, S>(&mut self, args: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.args.extend(args.into_iter().map(|arg| arg.as_ref().to_owned()));
        self
    }

    pub fn env(&mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> &mut Self {
        self.env.push((key.as_ref().to_owned(), Some(value.as_ref().to_owned())));
        self
    }

    pub fn envs<I, K, V>(&mut self, vars: I) -> &mut Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<OsStr>,
        V: AsRef<OsStr>,
    {
        for (key, value) in vars {
            self.env(key, value);
        }
        self
    }

    pub fn env_remove(&mut self, key: impl AsRef<OsStr>) -> &mut Self {
        self.env.push((key.as_ref().to_owned(), None));
        self
    }

    /// Start from an empty environment instead of this process's; forgets variables set so far.
    pub fn env_clear(&mut self) -> &mut Self {
        self.env_clear = true;
        self.env.clear();
        self
    }

    pub fn current_dir(&mut self, dir: impl AsRef<Path>) -> &mut Self {
        self.cwd = Some(dir.as_ref().to_owned());
        self
    }

    /// Give the command a pipe to write to on standard input instead of `/dev/null`.
    pub fn piped_stdin(&mut self, piped: bool) -> &mut Self {
        self.piped_stdin = piped;
        self
    }

    /// Kill the command when its [`SessionChild`] is dropped before it exited.
    pub fn kill_on_drop(&mut self, kill: bool) -> &mut Self {
        self.kill_on_drop = kill;
        self
    }

    /// On Windows, start the command without a console window (`CREATE_NO_WINDOW`).
    pub fn no_window(&mut self) -> &mut Self {
        self.no_window = true;
        self
    }

    /// Start the command. Must run within a Tokio runtime, whose reactor drives its pipes.
    pub fn spawn(&self) -> io::Result<SessionChild> {
        #[cfg(target_os = "linux")]
        if let Some(spawned) = spawn::spawn(self) {
            return spawned;
        }
        self.spawn_with_tokio()
    }

    fn spawn_with_tokio(&self) -> io::Result<SessionChild> {
        let mut command = tokio::process::Command::new(&self.program);
        command.args(&self.args);
        if self.env_clear {
            command.env_clear();
        }
        for (key, value) in &self.env {
            match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            };
        }
        if let Some(cwd) = &self.cwd {
            command.current_dir(cwd);
        }
        command
            .stdin(if self.piped_stdin { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(self.kill_on_drop);
        #[cfg(unix)]
        super::process::run_in_new_session(&mut command);
        #[cfg(windows)]
        if self.no_window {
            command.creation_flags(super::process::CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        Ok(SessionChild {
            stdin: child.stdin.take().map(|stdin| Box::new(stdin) as ChildInput),
            stdout: child.stdout.take().map(|stdout| Box::new(stdout) as ChildOutput),
            stderr: child.stderr.take().map(|stderr| Box::new(stderr) as ChildOutput),
            process: Process::Tokio(child),
        })
    }

    /// The child's environment: this process's unless cleared, with the changes applied in order.
    #[cfg(target_os = "linux")]
    fn child_env(&self) -> std::collections::BTreeMap<OsString, OsString> {
        let mut env: std::collections::BTreeMap<_, _> =
            if self.env_clear { Default::default() } else { std::env::vars_os().collect() };
        for (key, value) in &self.env {
            match value {
                Some(value) => env.insert(key.clone(), value.clone()),
                None => env.remove(key),
            };
        }
        env
    }
}

/// A running [`SessionCommand`]. Take its pipes before waiting for it.
pub struct SessionChild {
    pub stdin: Option<ChildInput>,
    pub stdout: Option<ChildOutput>,
    pub stderr: Option<ChildOutput>,
    process: Process,
}

enum Process {
    Tokio(tokio::process::Child),
    #[cfg(target_os = "linux")]
    Spawned(spawn::Spawned),
}

impl SessionChild {
    /// The process id, until the exit has been collected.
    pub fn id(&self) -> Option<u32> {
        match &self.process {
            Process::Tokio(child) => child.id(),
            #[cfg(target_os = "linux")]
            Process::Spawned(child) => child.id(),
        }
    }

    /// Wait for the process to exit. Cancel-safe: an exit collected here is kept for the next call.
    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        match &mut self.process {
            Process::Tokio(child) => child.wait().await,
            #[cfg(target_os = "linux")]
            Process::Spawned(child) => child.wait().await,
        }
    }

    /// The exit status if the process has exited, without waiting.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        match &mut self.process {
            Process::Tokio(child) => child.try_wait(),
            #[cfg(target_os = "linux")]
            Process::Spawned(child) => child.try_wait(),
        }
    }

    /// Send the process `SIGKILL` (terminate it on Windows) without waiting for it to exit.
    pub fn start_kill(&mut self) -> io::Result<()> {
        match &mut self.process {
            Process::Tokio(child) => child.start_kill(),
            #[cfg(target_os = "linux")]
            Process::Spawned(child) => child.start_kill(),
        }
    }

    /// Whether the command started with `posix_spawn`.
    #[cfg(all(test, target_os = "linux"))]
    fn spawned_without_fork(&self) -> bool {
        matches!(self.process, Process::Spawned(_))
    }
}

#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod spawn {
    use std::collections::BTreeMap;
    use std::ffi::{CString, OsStr, OsString};
    use std::io;
    use std::mem::MaybeUninit;
    use std::os::fd::{AsRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::process::ExitStatusExt;
    use std::path::{Path, PathBuf};
    use std::process::ExitStatus;
    use std::sync::OnceLock;

    use rustix::process::{Pid, PidfdFlags, Signal, WaitOptions};
    use tokio::io::Interest;
    use tokio::io::unix::AsyncFd;
    use tokio::net::unix::pipe;

    use super::{ChildInput, ChildOutput, Process, SessionChild, SessionCommand};

    /// Start `command` with `posix_spawn`; `None` when Tokio should start it instead: no pidfds
    /// to await the exit with, a program only `execvp` would find, or a failed `posix_spawn`, whose
    /// error Tokio's attempt then reports exactly as before.
    pub(super) fn spawn(command: &SessionCommand) -> Option<io::Result<SessionChild>> {
        if !pidfds_work() {
            return None;
        }
        let env = command.child_env();
        let program = resolve(&command.program, env.get(OsStr::new("PATH")))?;
        let request = Request::new(command, &program, &env)?;
        let pipes = Pipes::new(command.piped_stdin).ok()?;
        let pid = request.spawn(&pipes).ok()?;
        Some(Spawned::start(pid, pipes, command.kill_on_drop))
    }

    /// Whether this kernel has pidfds (Linux 5.3), which a spawned child's exit is awaited with.
    fn pidfds_work() -> bool {
        static WORK: OnceLock<bool> = OnceLock::new();
        *WORK.get_or_init(|| rustix::process::pidfd_open(rustix::process::getpid(), PidfdFlags::empty()).is_ok())
    }

    /// The file `program` names, as `execvp` in the child would find it on the child's `PATH`.
    /// `None` leaves the lookup to Tokio: no `PATH`, a relative directory on it, or no match.
    pub(super) fn resolve(program: &OsStr, path: Option<&OsString>) -> Option<PathBuf> {
        if program.as_bytes().contains(&b'/') {
            return Some(PathBuf::from(program));
        }
        if program.is_empty() {
            return None;
        }
        for dir in std::env::split_paths(path?) {
            if !dir.is_absolute() {
                return None;
            }
            let candidate = dir.join(program);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
        None
    }

    fn is_executable_file(path: &Path) -> bool {
        std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
            && rustix::fs::access(path, rustix::fs::Access::EXEC_OK).is_ok()
    }

    /// What `posix_spawn` takes, prepared before it runs, as the child may not allocate.
    struct Request {
        path: CString,
        _args: Vec<CString>,
        argv: Vec<*mut libc::c_char>,
        _env: Vec<CString>,
        envp: Vec<*mut libc::c_char>,
        cwd: Option<CString>,
    }

    impl Request {
        fn new(command: &SessionCommand, program: &Path, env: &BTreeMap<OsString, OsString>) -> Option<Self> {
            let path = CString::new(program.as_os_str().as_bytes()).ok()?;
            let args = std::iter::once(&command.program)
                .chain(&command.args)
                .map(|arg| CString::new(arg.as_bytes()))
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            let env = env
                .iter()
                .map(|(key, value)| CString::new([key.as_bytes(), b"=", value.as_bytes()].concat()))
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            let cwd = match &command.cwd {
                Some(cwd) => Some(CString::new(cwd.as_os_str().as_bytes()).ok()?),
                None => None,
            };
            let pointers = |strings: &[CString]| -> Vec<*mut libc::c_char> {
                strings.iter().map(|string| string.as_ptr().cast_mut()).chain([std::ptr::null_mut()]).collect()
            };
            Some(Self { path, argv: pointers(&args), _args: args, envp: pointers(&env), _env: env, cwd })
        }

        /// Start the child on `pipes` in a new session, with no signals blocked and `SIGPIPE`,
        /// which Rust programs ignore, back to its default, as Tokio's children start.
        fn spawn(&self, pipes: &Pipes) -> io::Result<Pid> {
            let mut actions = FileActions::new()?;
            match &pipes.stdin {
                Some((child, _)) => actions.dup2(child, 0)?,
                // SAFETY: the path is a NUL-terminated literal and `actions` is initialized.
                None => check(unsafe {
                    libc::posix_spawn_file_actions_addopen(&mut actions.0, 0, c"/dev/null".as_ptr(), libc::O_RDONLY, 0)
                })?,
            }
            actions.dup2(&pipes.stdout.0, 1)?;
            actions.dup2(&pipes.stderr.0, 2)?;
            if let Some(cwd) = &self.cwd {
                // SAFETY: `cwd` is NUL-terminated and outlives the spawn; `actions` is initialized.
                check(unsafe { libc::posix_spawn_file_actions_addchdir_np(&mut actions.0, cwd.as_ptr()) })?;
            }
            let attributes = Attributes::new()?;
            let mut pid: libc::pid_t = 0;
            // SAFETY: every pointer refers to initialized data that outlives the call; `argv` and
            // `envp` are NULL-terminated arrays of NUL-terminated strings owned by `self`.
            check(unsafe {
                libc::posix_spawn(
                    &mut pid,
                    self.path.as_ptr(),
                    &actions.0,
                    &attributes.0,
                    self.argv.as_ptr(),
                    self.envp.as_ptr(),
                )
            })?;
            Pid::from_raw(pid).ok_or_else(|| io::Error::other("posix_spawn returned no process id"))
        }
    }

    fn check(code: libc::c_int) -> io::Result<()> {
        if code == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(code)) }
    }

    struct FileActions(libc::posix_spawn_file_actions_t);

    impl FileActions {
        fn new() -> io::Result<Self> {
            let mut actions = MaybeUninit::uninit();
            // SAFETY: `init` initializes the value it is given.
            check(unsafe { libc::posix_spawn_file_actions_init(actions.as_mut_ptr()) })?;
            // SAFETY: initialized just above.
            Ok(Self(unsafe { actions.assume_init() }))
        }

        fn dup2(&mut self, fd: &OwnedFd, target: libc::c_int) -> io::Result<()> {
            // SAFETY: `self.0` is initialized; `fd` stays open until the spawn returns.
            check(unsafe { libc::posix_spawn_file_actions_adddup2(&mut self.0, fd.as_raw_fd(), target) })
        }
    }

    impl Drop for FileActions {
        fn drop(&mut self) {
            // SAFETY: initialized in `new` and destroyed only here.
            unsafe { libc::posix_spawn_file_actions_destroy(&mut self.0) };
        }
    }

    struct Attributes(libc::posix_spawnattr_t);

    impl Attributes {
        fn new() -> io::Result<Self> {
            let mut attributes = MaybeUninit::uninit();
            // SAFETY: `init` initializes the value it is given.
            check(unsafe { libc::posix_spawnattr_init(attributes.as_mut_ptr()) })?;
            // SAFETY: initialized just above; dropping `Self` destroys it on the error paths below.
            let mut this = Self(unsafe { attributes.assume_init() });
            // SAFETY: `sigemptyset` and `sigaddset` initialize and fill the sets they are given,
            // and the attribute setters copy them.
            unsafe {
                let mut none = MaybeUninit::<libc::sigset_t>::uninit();
                libc::sigemptyset(none.as_mut_ptr());
                check(libc::posix_spawnattr_setsigmask(&mut this.0, none.as_ptr()))?;
                let mut defaults = MaybeUninit::<libc::sigset_t>::uninit();
                libc::sigemptyset(defaults.as_mut_ptr());
                libc::sigaddset(defaults.as_mut_ptr(), libc::SIGPIPE);
                check(libc::posix_spawnattr_setsigdefault(&mut this.0, defaults.as_ptr()))?;
                let flags = libc::POSIX_SPAWN_SETSID
                    | libc::POSIX_SPAWN_SETSIGMASK as libc::c_short
                    | libc::POSIX_SPAWN_SETSIGDEF as libc::c_short;
                check(libc::posix_spawnattr_setflags(&mut this.0, flags))?;
            }
            Ok(this)
        }
    }

    impl Drop for Attributes {
        fn drop(&mut self) {
            // SAFETY: initialized in `new` and destroyed only here.
            unsafe { libc::posix_spawnattr_destroy(&mut self.0) };
        }
    }

    /// The child's ends first, ours second. All close on exec; `posix_spawn` moves the child's
    /// ends to its standard descriptors.
    struct Pipes {
        stdin: Option<(OwnedFd, OwnedFd)>,
        stdout: (OwnedFd, OwnedFd),
        stderr: (OwnedFd, OwnedFd),
    }

    impl Pipes {
        fn new(piped_stdin: bool) -> io::Result<Self> {
            let pipe = || rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC).map_err(io::Error::from);
            let stdin = if piped_stdin { Some(pipe()?) } else { None };
            let (stdout_read, stdout_write) = pipe()?;
            let (stderr_read, stderr_write) = pipe()?;
            Ok(Self { stdin, stdout: (stdout_write, stdout_read), stderr: (stderr_write, stderr_read) })
        }
    }

    pub(super) struct Spawned {
        pid: Pid,
        /// Readable once the process exits; `None` only while dropping.
        pidfd: Option<AsyncFd<OwnedFd>>,
        status: Option<ExitStatus>,
        kill_on_drop: bool,
    }

    impl Spawned {
        /// Watch the started child and hand out our ends of its pipes, closing the child's. The
        /// child is a zombie until collected here, so its pid cannot name another process.
        fn start(pid: Pid, pipes: Pipes, kill_on_drop: bool) -> io::Result<SessionChild> {
            let Pipes { stdin, stdout, stderr } = pipes;
            let watched = (|| -> io::Result<_> {
                let pidfd = rustix::process::pidfd_open(pid, PidfdFlags::empty())?;
                // SAFETY: an `OwnedFd` stays open, as the same descriptor, until it is dropped.
                let pidfd = unsafe { AsyncFd::register_with_interest(pidfd, Interest::READABLE) }?;
                let stdin = stdin.map(|(_, ours)| pipe::Sender::from_owned_fd(ours)).transpose()?;
                let stdout = pipe::Receiver::from_owned_fd(stdout.1)?;
                let stderr = pipe::Receiver::from_owned_fd(stderr.1)?;
                Ok((pidfd, stdin, stdout, stderr))
            })();
            match watched {
                Ok((pidfd, stdin, stdout, stderr)) => Ok(SessionChild {
                    stdin: stdin.map(|stdin| Box::new(stdin) as ChildInput),
                    stdout: Some(Box::new(stdout) as ChildOutput),
                    stderr: Some(Box::new(stderr) as ChildOutput),
                    process: Process::Spawned(Self { pid, pidfd: Some(pidfd), status: None, kill_on_drop }),
                }),
                Err(error) => {
                    // Out of descriptors, say: a child that cannot be watched or read must not run.
                    let _ = rustix::process::kill_process(pid, Signal::KILL);
                    let _ = rustix::process::waitpid(Some(pid), WaitOptions::empty());
                    Err(error)
                }
            }
        }

        pub(super) fn id(&self) -> Option<u32> {
            self.status.is_none().then(|| self.pid.as_raw_nonzero().get() as u32)
        }

        /// Signal the process unless its exit was collected, after which its pid may be reused.
        fn signal(&self, signal: Signal) -> io::Result<()> {
            match &self.pidfd {
                Some(pidfd) if self.status.is_none() => {
                    Ok(rustix::process::pidfd_send_signal(pidfd.get_ref(), signal)?)
                }
                _ => Ok(()),
            }
        }

        pub(super) async fn wait(&mut self) -> io::Result<ExitStatus> {
            loop {
                if let Some(status) = self.try_wait()? {
                    return Ok(status);
                }
                let Some(pidfd) = &self.pidfd else { return Err(io::ErrorKind::Other.into()) };
                let mut ready = pidfd.readable().await?;
                match collect(self.pid)? {
                    Some(status) => self.status = Some(status),
                    // A pidfd stays readable once its process exited; anything else was spurious.
                    None => ready.clear_ready(),
                }
            }
        }

        pub(super) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
            if self.status.is_none() {
                self.status = collect(self.pid)?;
            }
            Ok(self.status)
        }

        /// As Tokio's: nothing to do once the exit was collected.
        pub(super) fn start_kill(&mut self) -> io::Result<()> {
            self.signal(Signal::KILL)
        }
    }

    /// The exit status of `pid` if it exited, collecting it.
    fn collect(pid: Pid) -> io::Result<Option<ExitStatus>> {
        loop {
            match rustix::process::waitpid(Some(pid), WaitOptions::NOHANG) {
                Ok(exited) => return Ok(exited.map(|(_, status)| ExitStatus::from_raw(status.as_raw()))),
                Err(rustix::io::Errno::INTR) => continue,
                Err(error) => return Err(error.into()),
            }
        }
    }

    impl Drop for Spawned {
        fn drop(&mut self) {
            if self.status.is_some() {
                return;
            }
            if self.kill_on_drop {
                let _ = self.signal(Signal::KILL);
            }
            if matches!(collect(self.pid), Ok(Some(_)) | Err(_)) {
                return;
            }
            // Collect the exit once it comes, as Tokio does for its children: until then the
            // process stays a zombie.
            let (pid, Some(pidfd)) = (self.pid, self.pidfd.take()) else { return };
            match tokio::runtime::Handle::try_current() {
                Ok(runtime) => drop(runtime.spawn(async move {
                    while let Ok(mut ready) = pidfd.readable().await {
                        match collect(pid) {
                            Ok(None) => ready.clear_ready(),
                            _ => return,
                        }
                    }
                })),
                Err(_) => drop(std::thread::Builder::new().name("pi-reap".into()).spawn(move || {
                    let _ = rustix::process::waitpid(Some(pid), WaitOptions::empty());
                    drop(pidfd);
                })),
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn read_all(output: Option<ChildOutput>) -> String {
        let mut text = String::new();
        output.unwrap().read_to_string(&mut text).await.unwrap();
        text
    }

    fn sh(script: &str) -> SessionCommand {
        let mut command = SessionCommand::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    fn pid_of(child: &SessionChild) -> rustix::process::Pid {
        rustix::process::Pid::from_raw(child.id().unwrap() as i32).unwrap()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn runs_in_a_new_session_and_pipes_input_output_and_status() {
        let mut child = sh("echo out; echo err >&2; exit 3").spawn().unwrap();
        #[cfg(target_os = "linux")]
        assert!(child.spawned_without_fork());
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let (out, err) = tokio::join!(read_all(stdout), read_all(stderr));
        assert_eq!((out.as_str(), err.as_str()), ("out\n", "err\n"));
        assert_eq!(child.wait().await.unwrap().code(), Some(3));
        assert_eq!(child.id(), None);
        assert_eq!(child.wait().await.unwrap().code(), Some(3));
        assert_eq!(child.try_wait().unwrap().and_then(|status| status.code()), Some(3));

        // The child leads a new session and process group, and reads the pipe it was given.
        let mut child = sh("read line; echo \"got $line\"").piped_stdin(true).spawn().unwrap();
        let pid = pid_of(&child);
        assert_eq!(rustix::process::getsid(Some(pid)).unwrap(), pid);
        assert_eq!(rustix::process::getpgid(Some(pid)).unwrap(), pid);
        assert!(child.try_wait().unwrap().is_none());
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(b"hello\n").await.unwrap();
        drop(stdin);
        assert_eq!(read_all(child.stdout.take()).await, "got hello\n");
        assert!(child.wait().await.unwrap().success());

        // Without a pipe, standard input is `/dev/null`.
        let mut child = sh("cat; echo done").spawn().unwrap();
        assert!(child.stdin.is_none());
        assert_eq!(read_all(child.stdout.take()).await, "done\n");
        assert!(child.wait().await.unwrap().success());
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn starts_children_in_the_state_tokio_starts_them_in() {
        // The standard descriptors and only what any child inherits, no blocked signals, and
        // `SIGPIPE` back to its default. A test runner can leave descriptors open without
        // close-on-exec, which every child inherits; the spawn's own all close.
        let inherited: Vec<u32> = std::fs::read_dir("/proc/self/fd")
            .unwrap()
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok()?.parse().ok())
            .filter(|fd: &u32| {
                let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{fd}")).unwrap_or_default();
                let flags = info.lines().find_map(|line| line.strip_prefix("flags:")).map(str::trim);
                flags.and_then(|flags| u32::from_str_radix(flags, 8).ok()).is_some_and(|flags| flags & 0o2_000_000 == 0)
            })
            .collect();
        let mut child = sh("echo ready; read line").piped_stdin(true).spawn().unwrap();
        assert!(child.spawned_without_fork());
        let pid = child.id().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut ready = [0; 6];
        stdout.read_exact(&mut ready).await.unwrap();
        assert_eq!(&ready, b"ready\n");
        let open: Vec<u32> = std::fs::read_dir(format!("/proc/{pid}/fd"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap().parse().unwrap())
            .collect();
        assert!([0, 1, 2].iter().all(|fd| open.contains(fd)), "{open:?}");
        let leaked: Vec<u32> = open.into_iter().filter(|fd| *fd > 2 && !inherited.contains(fd)).collect();
        assert_eq!(leaked, Vec::<u32>::new(), "descriptors leaked into the child");
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
        let mask = |name: &str| {
            let line = status.lines().find_map(|line| line.strip_prefix(name)).unwrap();
            u64::from_str_radix(line.trim(), 16).unwrap()
        };
        assert_eq!(mask("SigBlk:"), 0);
        assert_eq!(mask("SigIgn:") & (1 << (libc::SIGPIPE - 1)), 0);
        child.stdin.take().unwrap().write_all(b"line\n").await.unwrap();
        assert!(child.wait().await.unwrap().success());

        // The working directory and environment as asked.
        let dir = tempfile::tempdir().unwrap();
        let mut command = sh("pwd -P; echo \"$KEPT|${REMOVED-unset}|$ADDED\"");
        command
            .env("KEPT", "kept")
            .env("REMOVED", "x")
            .env_remove("REMOVED")
            .env("ADDED", "a")
            .env("ADDED", "added")
            .current_dir(dir.path());
        let mut child = command.spawn().unwrap();
        let out = read_all(child.stdout.take()).await;
        assert!(child.wait().await.unwrap().success());
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(Path::new(lines[0]), dir.path().canonicalize().unwrap());
        assert_eq!(lines[1], "kept|unset|added");

        // A cleared environment keeps only what is set after clearing.
        let mut command = SessionCommand::new("/usr/bin/env");
        command.env("GONE", "1").env_clear().env("ONLY", "this");
        let mut child = command.spawn().unwrap();
        assert!(child.spawned_without_fork());
        assert_eq!(read_all(child.stdout.take()).await, "ONLY=this\n");
        assert!(child.wait().await.unwrap().success());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn finds_programs_on_the_childs_path_as_execvp_would() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let tool = dir.path().join("tool");
        std::fs::write(&tool, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.path().join("plain"), "").unwrap();
        std::fs::create_dir(dir.path().join("folder")).unwrap();
        let path = OsString::from(format!("/nonexistent:{}", dir.path().display()));
        let resolve = |program: &str, path: Option<&OsString>| spawn::resolve(OsStr::new(program), path);
        assert_eq!(resolve("tool", Some(&path)), Some(tool));
        assert_eq!(resolve("./x", None), Some(PathBuf::from("./x")));
        // Not an executable file, not found, no `PATH`, or a relative directory: Tokio looks it up.
        assert_eq!(resolve("plain", Some(&path)), None);
        assert_eq!(resolve("folder", Some(&path)), None);
        assert_eq!(resolve("missing", Some(&path)), None);
        assert_eq!(resolve("tool", None), None);
        assert_eq!(resolve("tool", Some(&OsString::from("bin:/usr/bin"))), None);
        assert_eq!(resolve("", Some(&path)), None);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn leaves_names_only_execvp_finds_and_failures_to_tokio() {
        // No `PATH` in a cleared environment: `execvp` searches its default path.
        let mut command = SessionCommand::new("sh");
        command.env_clear().args(["-c", "echo found"]);
        let mut child = command.spawn().unwrap();
        #[cfg(target_os = "linux")]
        assert!(!child.spawned_without_fork());
        assert_eq!(read_all(child.stdout.take()).await, "found\n");
        assert!(child.wait().await.unwrap().success());
        for program in ["/nonexistent/program", "no-such-program-anywhere"] {
            let error = SessionCommand::new(program).spawn().err().unwrap();
            assert_eq!(error.kind(), io::ErrorKind::NotFound, "{program}");
        }
        let dir = tempfile::tempdir().unwrap();
        let error = SessionCommand::new("/bin/sh").current_dir(dir.path().join("gone")).spawn().err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn kills_on_request_and_on_drop() {
        let mut child = sh("sleep 30").spawn().unwrap();
        child.start_kill().unwrap();
        let status = child.wait().await.unwrap();
        assert_eq!(std::os::unix::process::ExitStatusExt::signal(&status), Some(9));
        // Once the exit is collected the pid may name another process; killing does nothing.
        assert!(child.start_kill().is_ok());

        let mut command = sh("sleep 30");
        command.kill_on_drop(true);
        let child = command.spawn().unwrap();
        let pid = pid_of(&child);
        drop(child);
        // Killed, and on Linux collected: the pid no longer names even a zombie.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !killed(pid) {
            assert!(std::time::Instant::now() < deadline, "child {pid:?} still runs or was not collected");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    #[cfg(target_os = "linux")]
    fn killed(pid: rustix::process::Pid) -> bool {
        rustix::process::test_kill_process(pid).is_err()
    }

    /// Tokio collects dropped children when it next hears of an exit, so a zombie counts.
    #[cfg(not(target_os = "linux"))]
    fn killed(pid: rustix::process::Pid) -> bool {
        let ps = std::process::Command::new("ps").args(["-o", "stat=", "-p"]).arg(pid.to_string()).output();
        ps.map_or(true, |ps| {
            let stat = String::from_utf8_lossy(&ps.stdout);
            stat.trim().is_empty() || stat.trim().starts_with('Z')
        })
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_dropped_child_is_collected_once_it_exits() {
        let child = sh("sleep 0.2").spawn().unwrap();
        assert!(child.spawned_without_fork());
        let pid = pid_of(&child);
        drop(child);
        assert!(rustix::process::test_kill_process(pid).is_ok(), "not killed without kill_on_drop");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while rustix::process::test_kill_process(pid).is_ok() {
            assert!(std::time::Instant::now() < deadline, "child {pid:?} was not collected");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }
}
