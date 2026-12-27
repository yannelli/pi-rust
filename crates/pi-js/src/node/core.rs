//! Natives for output, `pi:host`, timers, and `process`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rquickjs::function::{Opt, Rest};
use rquickjs::{Ctx, Function, Object, Persistent, Value};

use super::set_fn;
use crate::error::JsError;
use crate::runtime::OutputStream;
use crate::runtime::convert::{latin1_to_bytes, throw};
use crate::runtime::scope::call_host;
use crate::runtime::state::state;

/// The Node version extensions see in `process.version`.
pub(crate) const NODE_VERSION: &str = "22.12.0";

fn started() -> Instant {
    crate::runtime::state::clock_start()
}

fn stream(name: &str) -> OutputStream {
    if name == "stderr" { OutputStream::Stderr } else { OutputStream::Stdout }
}

pub(crate) fn platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    }
}

pub(crate) fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "ia32",
        "powerpc64" => "ppc64",
        other => other,
    }
}

pub(crate) fn install<'js>(ctx: &Ctx<'js>, native: &Object<'js>) -> rquickjs::Result<()> {
    started();
    let io = Object::new(ctx.clone())?;
    set_fn(&io, "writeText", |name: String, text: String| state().shared.output.write(stream(&name), text.as_bytes()))?;
    set_fn(&io, "writeBytes", |name: String, bytes: String| {
        state().shared.output.write(stream(&name), &latin1_to_bytes(&bytes));
    })?;
    set_fn(&io, "isTTY", |name: String| state().shared.output.is_tty(stream(&name)))?;
    set_fn(&io, "size", || state().shared.output.terminal_size().map(|(columns, rows)| vec![columns, rows]))?;
    set_fn(&io, "stringWidth", |text: String| super::tty_width::string_width(&text))?;
    set_fn(&io, "displayPosition", |ctx: Ctx<'js>, text: String, columns: f64, tab_size: f64| {
        let (cols, rows) = super::tty_width::display_position(&text, columns, tab_size);
        let position = Object::new(ctx)?;
        position.set("cols", cols)?;
        position.set("rows", rows)?;
        Ok::<_, rquickjs::Error>(position)
    })?;
    native.set("io", io)?;

    let host = Object::new(ctx.clone())?;
    set_fn(&host, "call", |ctx: Ctx<'js>, name: String, args: Rest<Value<'js>>| {
        let function =
            state().shared.host_functions.read().unwrap_or_else(|poison| poison.into_inner()).get(&name).cloned();
        let function = function.ok_or_else(|| {
            throw(&ctx, &JsError::new(format!("Unknown host function: {name}")).with_code("ERR_PI_HOST_FUNCTION"))
        })?;
        call_host(&ctx, &function, args.0)
    })?;
    set_fn(&host, "has", |name: String| {
        state().shared.host_functions.read().unwrap_or_else(|poison| poison.into_inner()).get(&name).is_some()
    })?;
    set_fn(&host, "names", || {
        state().shared.host_functions.read().unwrap_or_else(|poison| poison.into_inner()).names()
    })?;
    native.set("host", host)?;

    let util = Object::new(ctx.clone())?;
    set_fn(&util, "promiseState", |ctx: Ctx<'js>, promise: rquickjs::Promise<'js>| {
        let state = Object::new(ctx.clone())?;
        match promise.state() {
            rquickjs::promise::PromiseState::Pending => state.set("state", "pending")?,
            rquickjs::promise::PromiseState::Resolved => {
                state.set("state", "fulfilled")?;
                state.set("value", promise.result::<Value>().transpose()?)?;
            }
            rquickjs::promise::PromiseState::Rejected => {
                state.set("state", "rejected")?;
                let reason = match promise.result::<Value>() {
                    Some(Err(rquickjs::Error::Exception)) => ctx.catch(),
                    _ => Value::new_undefined(ctx.clone()),
                };
                state.set("value", reason)?;
            }
        }
        Ok::<_, rquickjs::Error>(state)
    })?;
    set_fn(&util, "isProxy", |value: Value<'js>| value.is_proxy())?;
    set_fn(&util, "proxyTarget", |proxy: rquickjs::Proxy<'js>| proxy.target())?;
    native.set("util", util)?;
    native.set("timers", timers(ctx)?)?;
    native.set("process", process(ctx)?)?;
    Ok(())
}

fn timers<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Object<'js>> {
    let timers = Object::new(ctx.clone())?;
    set_fn(&timers, "start", |ctx: Ctx<'js>, callback: Function<'js>, delay: f64, repeat: bool| {
        let state = state();
        let id = state.next_id();
        let delay = Duration::from_secs_f64(if delay.is_finite() && delay > 0.0 { delay / 1000.0 } else { 0.0 });
        state.timers.borrow_mut().insert(id, Persistent::save(&ctx, callback), delay, repeat);
        id
    })?;
    set_fn(&timers, "clear", |id: u64| state().timers.borrow_mut().remove(id))?;
    set_fn(&timers, "ref", |id: u64, referenced: bool| state().timers.borrow_mut().set_referenced(id, referenced))?;
    set_fn(&timers, "hasRef", |id: u64| state().timers.borrow().is_referenced(id))?;
    set_fn(&timers, "refresh", |id: u64| state().timers.borrow_mut().refresh(id))?;
    set_fn(&timers, "immediate", |ctx: Ctx<'js>, callback: Function<'js>| {
        let state = state();
        let id = state.next_id();
        state.immediates.borrow_mut().insert(id, Persistent::save(&ctx, callback));
        id
    })?;
    set_fn(&timers, "clearImmediate", |id: u64| state().immediates.borrow_mut().remove(id))?;
    set_fn(&timers, "refImmediate", |id: u64, referenced: bool| {
        state().immediates.borrow_mut().set_referenced(id, referenced)
    })?;
    set_fn(&timers, "hasRefImmediate", |id: u64| state().immediates.borrow().is_referenced(id))?;
    Ok(timers)
}

fn process<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Object<'js>> {
    let process = Object::new(ctx.clone())?;
    set_fn(&process, "cwd", || state().cwd().display().to_string())?;
    set_fn(&process, "chdir", |ctx: Ctx<'js>, dir: String| {
        let state = state();
        let target = state.cwd().join(&dir);
        if !target.is_dir() {
            let error = std::io::Error::from(std::io::ErrorKind::NotFound);
            return Err(throw(&ctx, &JsError::from_io(&error, "chdir", Some(&dir))));
        }
        *state.shared.modules.cwd.write().unwrap_or_else(|poison| poison.into_inner()) =
            crate::resolve::canonical(&target);
        Ok(())
    })?;
    set_fn(&process, "hrtime", || {
        let elapsed = started().elapsed();
        vec![elapsed.as_secs() as f64, elapsed.subsec_nanos() as f64]
    })?;
    set_fn(&process, "uptime", || started().elapsed().as_secs_f64())?;
    set_fn(&process, "scheduleTicks", || state().ticks_pending.set(true))?;
    set_fn(&process, "scheduleIdle", || state().idle_hooks.set(true))?;
    set_fn(&process, "exit", |ctx: Ctx<'js>, code: Opt<i32>| -> rquickjs::Result<()> {
        Err(super::process_exit::really_exit(&ctx, code.0.unwrap_or(0)))
    })?;
    set_fn(&process, "kill", |ctx: Ctx<'js>, pid: i64, signal: Opt<String>| {
        kill(pid, signal.0.as_deref().unwrap_or("SIGTERM")).map_err(|error| throw(&ctx, &error))
    })?;
    set_fn(&process, "rss", resident_memory)?;
    set_fn(&process, "abort", abort)?;
    set_fn(&process, "loopTimes", || state().shared.loop_times.millis().to_vec())?;
    set_fn(&process, "uid", |name: String| user_id(&name))?;
    super::process_fatal::install(&process)?;
    Ok(process)
}

/// `process.abort`: end the process at once, as Node's abort() does.
fn abort() {
    std::process::abort()
}

pub(crate) fn kill(pid: i64, signal: &str) -> Result<bool, JsError> {
    let signal = signal.strip_prefix("SIG").unwrap_or(signal);
    let pid = i32::try_from(pid).map_err(|_| kill_error("ESRCH"))?;
    super::sys::kill(pid, signal).map(|()| true).map_err(kill_error)
}

fn kill_error(code: &str) -> JsError {
    JsError::new(format!("kill {code}")).with_code(code).with_data("syscall", "kill")
}

/// Resident set size in bytes where the platform reports it cheaply, else 0.
fn resident_memory() -> f64 {
    let Ok(status) = std::fs::read_to_string("/proc/self/status") else { return 0.0 };
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .and_then(|value| value.trim().trim_end_matches("kB").trim().parse::<f64>().ok())
        .map_or(0.0, |kb| kb * 1024.0)
}

/// `id -u` style lookups for `process.getuid()` and friends; `None` where unavailable.
fn user_id(kind: &str) -> Option<u32> {
    if !cfg!(unix) {
        return None;
    }
    let flag = match kind {
        "uid" => "-u",
        "gid" => "-g",
        "euid" => "-u",
        "egid" => "-g",
        _ => return None,
    };
    let output = std::process::Command::new("id").arg(flag).output().ok()?;
    String::from_utf8_lossy(&output.stdout).trim().parse().ok()
}

/// Startup values for `process` and `os`.
pub(crate) fn config<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Object<'js>> {
    let state = state();
    let config = &state.shared.config;
    let object = Object::new(ctx.clone())?;
    object.set("cwd", config.cwd.display().to_string())?;
    object.set("argv", config.argv.clone())?;
    let env = Object::new(ctx.clone())?;
    for (key, value) in &config.env {
        env.set(key.as_str(), value.as_str())?;
    }
    object.set("env", env)?;
    let exec_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("pi"));
    object.set("execPath", exec_path.display().to_string())?;
    object.set("platform", platform())?;
    object.set("arch", arch())?;
    object.set("processStdio", state.shared.output.is_process_stdio())?;
    object.set("pid", std::process::id())?;
    #[cfg(unix)]
    object.set("ppid", std::os::unix::process::parent_id())?;
    #[cfg(not(unix))]
    object.set("ppid", 0)?;
    object.set("nodeVersion", NODE_VERSION)?;
    object.set("piJsVersion", env!("CARGO_PKG_VERSION"))?;
    Ok(object)
}
