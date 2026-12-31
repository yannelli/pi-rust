//! A startup benchmark must leave the terminal and exit without a keystroke.
#![cfg(unix)]

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use rustix::fs::{Mode, OFlags};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{LocalModes, Winsize, tcgetattr, tcsetwinsize};
use tokio::process::Command;

use crate::cli_support;

async fn benchmark(root: &Path, mut command: Command) -> String {
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    grantpt(&master).unwrap();
    unlockpt(&master).unwrap();
    let name = ptsname(&master, Vec::new()).unwrap();
    let slave =
        rustix::fs::open(name.as_c_str(), OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC, Mode::empty()).unwrap();
    tcsetwinsize(&slave, Winsize { ws_row: 40, ws_col: 120, ws_xpixel: 0, ws_ypixel: 0 }).unwrap();
    let original = tcgetattr(&slave).unwrap();

    cli_support::isolate(command.as_std_mut(), root);
    let mut child = command
        .arg("--offline")
        .current_dir(root)
        .env("PATH", "/usr/bin:/bin")
        .env("TERM", "xterm-256color")
        .env("PI_STARTUP_BENCHMARK", "1")
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave.try_clone().unwrap())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    drop(command);
    let reader = tokio::task::spawn_blocking(move || {
        let mut output = Vec::new();
        if let Err(error) = File::from(master).read_to_end(&mut output) {
            // A Linux PTY reports EIO instead of EOF when the last slave closes.
            assert_eq!(error.raw_os_error(), Some(rustix::io::Errno::IO.raw_os_error()), "{error}");
        }
        String::from_utf8_lossy(&output).into_owned()
    });
    let status = tokio::time::timeout(Duration::from_secs(60), child.wait()).await.expect("benchmark exit").unwrap();
    let restored = tcgetattr(&slave).unwrap();
    drop(slave);
    let output = reader.await.unwrap();
    assert!(status.success(), "{status}: {output}");
    assert_eq!(restored.local_modes - LocalModes::PENDIN, original.local_modes - LocalModes::PENDIN);
    assert!(output.contains("\x1b[?2004h") && output.contains("\x1b[?2004l"), "{output}");
    output
}

#[tokio::test]
async fn reports_interactive_init_and_exits_without_input() {
    let root = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_pi"));
    command.env_clear().arg("--no-extensions").env("PI_TIMING", "1");
    let output = benchmark(root.path(), command).await;
    assert!(output.contains("interactiveMode.init: "), "{output}");
}

#[tokio::test]
async fn shuts_down_extensions_without_timings() {
    let root = tempfile::tempdir().unwrap();
    let extensions = root.path().join("agent/extensions");
    std::fs::create_dir_all(&extensions).unwrap();
    std::fs::write(
        extensions.join("probe.ts"),
        r#"import { appendFileSync } from 'node:fs';
export default function(pi) {
    pi.on('session_shutdown', (event, ctx) => appendFileSync(ctx.cwd + '/shutdown', event.reason));
}"#,
    )
    .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_pi"));
    command.env_clear();
    let output = benchmark(root.path(), command).await;
    assert!(!output.contains("Startup Timings"), "{output}");
    assert_eq!(std::fs::read_to_string(root.path().join("shutdown")).unwrap(), "quit");
}
