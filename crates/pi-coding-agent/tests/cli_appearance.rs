//! `pi` in a terminal reads `appearance.json`. Tests that call `run_interactive` skip `main.rs`.
#![cfg(unix)]

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use pi_tui::utils::strip_terminal_sequences;
use rustix::fs::{Mode, OFlags};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{Winsize, tcsetwinsize};

/// What `pi` draws in a 100 by 40 terminal. Ctrl+D quits it once `expected` is on screen.
fn startup_screen(root: &Path, appearance: &str, expected: &[&str]) -> String {
    let agent = root.join("agent");
    std::fs::create_dir_all(&agent).unwrap();
    std::fs::write(agent.join("settings.json"), r#"{"theme":"dark","quietStartup":false}"#).unwrap();
    std::fs::write(agent.join("appearance.json"), appearance).unwrap();

    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    grantpt(&master).unwrap();
    unlockpt(&master).unwrap();
    let name = ptsname(&master, Vec::new()).unwrap();
    let slave = rustix::fs::open(name.as_c_str(), OFlags::RDWR | OFlags::NOCTTY, Mode::empty()).unwrap();
    tcsetwinsize(&slave, Winsize { ws_row: 40, ws_col: 100, ws_xpixel: 0, ws_ypixel: 0 }).unwrap();

    let mut command = Command::new(env!("CARGO_BIN_EXE_pi"));
    command
        .args(["--offline", "--no-extensions"])
        .current_dir(root)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", root.join("home"))
        .env("PI_CODING_AGENT_DIR", &agent)
        .env("PI_OFFLINE", "1")
        .env("PI_SKIP_VERSION_CHECK", "1")
        .env("TERM", "xterm-256color")
        // Apple Terminal shows the wordmark in place of the pixel logo.
        .env("TERM_PROGRAM", "Apple_Terminal")
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave);
    let mut child = command.spawn().unwrap();
    drop(command);

    let mut keyboard = File::from(master);
    let mut terminal = keyboard.try_clone().unwrap();
    let (send, receive) = channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buffer = [0; 8192];
        // Linux ends a pty with an error instead of an end of file.
        while let Ok(count @ 1..) = terminal.read(&mut buffer) {
            if send.send(buffer[..count].to_vec()).is_err() {
                break;
            }
        }
    });

    let (mut output, mut quitting) = (Vec::new(), false);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let screen = strip_terminal_sequences(&String::from_utf8_lossy(&output));
        if !quitting && expected.iter().all(|text| screen.contains(text)) {
            keyboard.write_all(b"\x04").unwrap();
            quitting = true;
        }
        match receive.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(bytes) => output.extend(bytes),
            Err(RecvTimeoutError::Disconnected) => {
                assert!(child.wait().unwrap().success(), "{screen}");
                return screen;
            }
            Err(RecvTimeoutError::Timeout) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("expected {expected:?} and an exit: {screen}");
            }
        }
    }
}

#[test]
fn startup_applies_the_appearance_file_and_reports_a_broken_one() {
    let root = tempfile::tempdir().unwrap();
    let custom =
        startup_screen(root.path(), r#"{"wordmark":{"text":"Zebra"},"header":{"showHints":false}}"#, &["Zebra"]);
    assert!(!custom.contains("startup help"), "{custom}");

    startup_screen(root.path(), r#"{"header":{"unknown":true}}"#, &["Invalid appearance file", "startup help"]);
}
