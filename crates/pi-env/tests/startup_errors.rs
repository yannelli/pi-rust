//! Upstream `test/connection.test.ts`: the errors of a daemon that fails to start, and a ready daemon that exits.
//! The stand-in daemons are `sh` scripts, so these run on Unix only.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::FutureExt;
use pi_env::{Connection, ConnectionOptions, Json, RemoteError, RequestOptions, is_connection_lost};

/// A connection whose "daemon" is `script` run by `sh`; the script receives `serve --token <hex>` as `$1` to `$3`.
fn connect(script: &str) -> Connection {
    Connection::new(ConnectionOptions::new(sh(script)))
}

fn sh(script: &str) -> Vec<String> {
    vec!["sh".into(), "-c".into(), script.into(), "sh".into()]
}

async fn start_error(connection: &Connection) -> RemoteError {
    let error = connection.info().await.expect_err("the start fails");
    connection.close();
    error
}

/// A frame of `kind` (2 result, 3 error) with `json`, written to a file in `dir`. Its id is a placeholder.
fn hello_frame(dir: &std::path::Path, kind: u8, json: serde_json::Value) -> String {
    let body = json.to_string();
    let mut frame = Vec::new();
    frame.extend(((9 + body.len()) as u32).to_be_bytes());
    frame.push(kind);
    frame.extend(1u32.to_be_bytes());
    frame.extend((body.len() as u32).to_be_bytes());
    frame.extend(body.as_bytes());
    let file = dir.join("hello.frame");
    std::fs::write(&file, frame).expect("write the frame");
    file.to_string_lossy().into_owned()
}

/// The command of a daemon that reads the client's 40-byte `hello` frame, writes `motd`, its sync line and `frame`
/// under the request's id, then runs `then`.
fn fake_daemon_command(frame: &str, then: &str) -> Vec<String> {
    let script = format!(
        r#"request=$(mktemp)
head -c 40 >"$request"
printf 'motd\nPI-ENV %s\n' "$3"; head -c 5 "$0"; dd if="$request" bs=1 skip=5 count=4 2>/dev/null; tail -c +10 "$0"
rm -f "$request"
{then}"#
    );
    vec!["sh".to_string(), "-c".into(), script, frame.into()]
}

/// Answers `hello` with `frame`, then exits on the next request while a process it started keeps stdout and stderr
/// open for 3 s.
fn fake_daemon(frame: &str) -> Connection {
    Connection::new(ConnectionOptions::new(fake_daemon_command(frame, "head -c 1 >/dev/null\nsleep 3 &\nexit 0")))
}

/// Answers `hello` with `frame` and exits 5 at once, while the client's stdout reader is held for 300 ms on the
/// `motd` before the sync line: the exit and the end of stderr come before the answer is read.
fn daemon_exiting_before_its_answer_is_read(frame: &str) -> Connection {
    let options = ConnectionOptions::new(fake_daemon_command(frame, "exit 5")).with_on_log(Arc::new(|text: &str| {
        if text.contains("motd") {
            tokio::task::block_in_place(|| std::thread::sleep(Duration::from_millis(300)));
        }
    }));
    Connection::new(options)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn includes_the_end_of_stderr_when_the_daemon_exits_before_it_is_ready() {
    let error = start_error(&connect("printf 'ssh: Permission denied (publickey).\\n' >&2; exit 255")).await;
    assert!(is_connection_lost(&error));
    assert_eq!(
        error.message,
        "pi-env exited with code 255 before it was ready\nremote stderr:\nssh: Permission denied (publickey)."
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn keeps_the_message_unchanged_when_the_daemon_wrote_nothing_printable_to_stderr() {
    assert_eq!(start_error(&connect("exit 3")).await.message, "pi-env exited with code 3 before it was ready");
    let error = start_error(&connect(r"printf ' \n\007\033[0m\n' >&2; exit 3")).await;
    assert_eq!(error.message, "pi-env exited with code 3 before it was ready");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn drops_terminal_escapes_and_c0_and_c1_control_characters_keeping_other_text() {
    let script = concat!(
        r"printf '\033[31mred\033[0m\r\nbell\007 del\177\tc1:\302\205\302\235 end\n",
        "Überprüfung fehlgeschlagen ✗\\n\\n' >&2; exit 1",
    );
    let error = start_error(&connect(script)).await;
    assert_eq!(
        error.message,
        "pi-env exited with code 1 before it was ready\nremote stderr:\nred\nbell del\tc1: end\nÜberprüfung fehlgeschlagen ✗"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn keeps_only_the_last_20_lines_of_stderr() {
    let script = r#"i=0; while [ $i -lt 30 ]; do echo "line $i" >&2; i=$((i + 1)); done; exit 1"#;
    let error = start_error(&connect(script)).await;
    let lines: Vec<String> = (10..30).map(|index| format!("line {index}")).collect();
    assert_eq!(
        error.message,
        format!("pi-env exited with code 1 before it was ready\nremote stderr:\n{}", lines.join("\n"))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn keeps_only_the_last_2000_characters_of_stderr() {
    let script = r"{ printf 'first\n'; head -c 5000 /dev/zero | tr '\000' x; printf '\n'; } >&2; exit 1";
    let error = start_error(&connect(script)).await;
    let tail = error.message.split("\nremote stderr:\n").nth(1).unwrap_or_default();
    assert_eq!(tail, "x".repeat(1999));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn passes_stderr_to_on_log_unchanged_and_flushes_an_unfinished_character() {
    for (script, logged_text, tail) in [
        (r"printf '\033[31mred\033[0m\n' >&2; exit 1", "\u{1b}[31mred\u{1b}[0m\n", "red"),
        (r"printf 'x\360\237' >&2; exit 7", "x\u{fffd}", "x\u{fffd}"),
    ] {
        let logged = Arc::new(Mutex::new(String::new()));
        let sink = logged.clone();
        let options = ConnectionOptions::new(sh(script))
            .with_on_log(Arc::new(move |text: &str| sink.lock().unwrap().push_str(text)));
        let error = start_error(&Connection::new(options)).await;
        assert_eq!(logged.lock().unwrap().as_str(), logged_text);
        assert!(error.message.ends_with(&format!("\nremote stderr:\n{tail}")), "{}", error.message);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reports_only_the_stderr_of_the_attempt_that_failed() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let counter = attempts.clone();
    let connection = Connection::new(ConnectionOptions::computed(Arc::new(move || {
        let attempt = counter.fetch_add(1, Ordering::SeqCst) + 1;
        async move { Ok(sh(&format!("echo 'failure {attempt}' >&2; exit 1"))) }.boxed()
    })));
    let first = connection.info().await.expect_err("first start");
    assert!(first.message.contains("failure 1"), "{}", first.message);
    let second = connection.info().await.expect_err("second start");
    connection.close();
    assert!(second.message.contains("failure 2"), "{}", second.message);
    assert!(!second.message.contains("failure 1"), "{}", second.message);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn keeps_the_fields_of_a_hello_the_daemon_refused() {
    let dir = tempfile::Builder::new().prefix("pi-env-hello-").tempdir().unwrap();
    let refusal = serde_json::json!({"code": "EINVAL", "message": "hello refused", "path": "/daemon", "extra": 1});
    let connection = fake_daemon(&hello_frame(dir.path(), 3, refusal));
    for _ in 0..2 {
        let error = connection.info().await.expect_err("refused");
        assert_eq!(error.code, "EINVAL");
        assert_eq!(error.path.as_deref(), Some("/daemon"));
        assert_eq!(error.fields.get("extra"), Some(&serde_json::json!(1)));
        assert!(error.message.starts_with("hello refused"), "{}", error.message);
        assert!(!is_connection_lost(&error));
    }
    connection.close();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reads_an_answer_the_daemon_wrote_before_it_exited() {
    let dir = tempfile::Builder::new().prefix("pi-env-hello-").tempdir().unwrap();
    for refusal in [
        serde_json::json!({"code": "EINVAL", "message": "hello refused"}),
        serde_json::json!({"code": "EINVAL", "message": "hello refused", "lost": true}),
    ] {
        let refused =
            start_error(&daemon_exiting_before_its_answer_is_read(&hello_frame(dir.path(), 3, refusal))).await;
        assert_eq!((refused.code.as_str(), refused.message.as_str()), ("EINVAL", "hello refused"));
    }

    // A zero frame length is corrupt; the reader's error stays the error of the start.
    let corrupt = dir.path().join("corrupt.frame");
    std::fs::write(&corrupt, [0u8; 4]).expect("write the frame");
    let error = start_error(&daemon_exiting_before_its_answer_is_read(&corrupt.to_string_lossy())).await;
    assert_eq!(error.message, "Corrupt frame from pi-env");

    let connection = daemon_exiting_before_its_answer_is_read(&hello_frame(dir.path(), 2, ready_info()));
    connection.info().await.expect("the answer was read");
    let mut json = Json::new();
    json.insert("path".into(), "/".into());
    let outcome = connection.request("lstat", json, RequestOptions::default()).await;
    connection.close();
    assert_eq!(outcome.expect_err("the daemon exited").message, "pi-env connection lost");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reports_a_daemon_that_cannot_be_started_as_a_spawn_error() {
    let error = start_error(&Connection::new(ConnectionOptions::new(vec!["/nonexistent/pi-env".into()]))).await;
    assert_eq!(error.code, "spawn_error");
    assert!(is_connection_lost(&error));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fails_pending_requests_as_soon_as_a_ready_daemon_exits_even_while_its_pipes_stay_open() {
    let dir = tempfile::Builder::new().prefix("pi-env-hello-").tempdir().unwrap();
    let connection = fake_daemon(&hello_frame(dir.path(), 2, ready_info()));
    connection.info().await.expect("ready");
    let started = Instant::now();
    let mut json = Json::new();
    json.insert("path".into(), "/".into());
    let session = Arc::new(Mutex::new(None));
    let started_on = session.clone();
    let options = RequestOptions {
        on_start: Some(Box::new(move |_, id| *started_on.lock().unwrap() = Some(id))),
        ..RequestOptions::default()
    };
    let outcome = connection.request("lstat", json, options).await;
    connection.close();
    assert_eq!(*session.lock().unwrap(), Some(1), "the request went to the session that answered hello");
    let error = outcome.expect_err("the daemon exited");
    assert!(is_connection_lost(&error));
    assert_eq!(error.message, "pi-env connection lost");
    // The process the daemon started holds its pipes for 3 s; the request must not wait for them.
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
}

fn ready_info() -> serde_json::Value {
    serde_json::json!({
        "protocol": 1, "version": "test", "os": "linux", "arch": "x86_64", "home": "/", "tmpdir": "/tmp",
        "separator": "/", "cwd": "/", "driveCwds": {}, "pid": 1,
    })
}
