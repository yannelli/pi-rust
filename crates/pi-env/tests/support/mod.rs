//! The daemon the tests run (upstream `test/daemon.ts`): `PI_ENV_DAEMON`, else `pi-env` as built by `cargo build`.
#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use pi_chord::{BACKGROUND_CONTEXT, Context};
use pi_durable::env::{FileSystem, SharedEnv};
use pi_env::{Connection, ConnectionOptions, RemoteExecutionEnv, RemoteExecutionEnvOptions};

pub fn ctx() -> Context {
    BACKGROUND_CONTEXT.clone()
}

/// The daemon binary; built once per test binary with `cargo build -p pi-env-daemon` when not given.
pub fn daemon() -> String {
    static DAEMON: OnceLock<String> = OnceLock::new();
    DAEMON
        .get_or_init(|| {
            if let Ok(path) = std::env::var("PI_ENV_DAEMON") {
                return path;
            }
            let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
            // Cargo's artifact message names the binary; its directory depends on the Cargo version.
            let output = std::process::Command::new(cargo)
                .args(["build", "-q", "-p", "pi-env-daemon", "--bin", "pi-env", "--message-format=json"])
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .stderr(std::process::Stdio::inherit())
                .output()
                .expect("run cargo build for the daemon");
            assert!(output.status.success(), "Build the daemon first: cargo build -p pi-env-daemon");
            let path = daemon_executable(&String::from_utf8_lossy(&output.stdout))
                .expect("cargo reported no pi-env executable");
            assert!(path.exists(), "missing daemon {}", path.display());
            path.to_string_lossy().into_owned()
        })
        .clone()
}

/// The `pi-env` executable in `cargo build --message-format=json` output.
fn daemon_executable(messages: &str) -> Option<PathBuf> {
    messages
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| message["reason"] == "compiler-artifact" && message["target"]["name"] == "pi-env")
        .find_map(|message| message["executable"].as_str().map(PathBuf::from))
}

pub fn connection() -> Connection {
    Connection::new(ConnectionOptions::new(vec![daemon()]))
}

/// A remote env in a fresh directory, with the directory and the connection kept by the guard.
pub struct Guard {
    pub dir: tempfile::TempDir,
    pub connection: Connection,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.connection.close();
    }
}

pub fn environment() -> (Arc<RemoteExecutionEnv>, Guard) {
    let dir = tempfile::Builder::new().prefix("pi-env-remote-").tempdir().expect("temp dir");
    let connection = connection();
    let cwd = dir.path().to_string_lossy().into_owned();
    let env = Arc::new(RemoteExecutionEnv::new(RemoteExecutionEnvOptions::new(connection.clone(), "pi-env:test", cwd)));
    (env, Guard { dir, connection })
}

pub fn shared(env: Arc<RemoteExecutionEnv>) -> SharedEnv {
    env
}

pub async fn write(env: &dyn FileSystem, path: &str, content: &[u8]) {
    env.write_file(path, content, &ctx()).await.expect("write");
}
