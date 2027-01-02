//! Natives for `node:net` (and the transport under `node:tls`): TCP sockets, Unix sockets or
//! Windows named pipes on tokio. Events reach a JavaScript callback.

use std::io::ErrorKind;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use rquickjs::{Ctx, Function, Object, Persistent, TypedArray, Value};
use serde_json::json;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::watch;

use super::set_fn;
use super::tls::{Exporter, Tls};
use crate::error::{JsError, io_code};
use crate::runtime::convert::{bytes_of, bytes_to_js, error_value, from_json, throw, to_json};
use crate::runtime::scope::spawn_op;
use crate::runtime::state::{Message, Task, state};
use crate::runtime::{UncaughtKind, report_error};

pub(crate) trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}
pub(crate) type BoxIo = Box<dyn Io>;
type Writer = Arc<tokio::sync::Mutex<Option<WriteHalf<BoxIo>>>>;
pub(super) type Sender = std::sync::mpsc::Sender<Message>;

/// An open connection before it is attached to a JavaScript socket.
pub(super) struct Conn {
    io: BoxIo,
    /// A copy of the TCP or Unix socket under `io`, which close uses to end and drain it.
    socket: Option<socket2::Socket>,
    tcp: bool,
    info: serde_json::Value,
    exporter: Option<Exporter>,
}

pub(super) enum Kind {
    Stream {
        pending: Option<ReadHalf<BoxIo>>,
        reader: Option<tokio::task::AbortHandle>,
        writer: Writer,
        paused: watch::Sender<bool>,
        socket: Option<socket2::Socket>,
        tcp: bool,
        /// Whether the socket was sent to another process, which may still read it.
        exported: bool,
        /// Set for a TLS socket.
        exporter: Option<Exporter>,
    },
    TcpListener(super::net_server::TcpServer),
    PipeListener(String),
}

pub(super) struct Entry {
    referenced: bool,
    pub(super) task: Option<tokio::task::AbortHandle>,
    kind: Kind,
}

impl Entry {
    /// The keying material exporter of a TLS socket.
    pub(super) fn exporter(&self) -> Option<Exporter> {
        match &self.kind {
            Kind::Stream { exporter, .. } => exporter.clone(),
            Kind::TcpListener(_) | Kind::PipeListener(_) => None,
        }
    }
}

pub(super) enum Event {
    Connect(Conn),
    Connection(Conn),
    Data(Vec<u8>),
    End,
    Error(JsError),
    ClientError(JsError),
    Attempt(SocketAddr),
    AttemptFailed(SocketAddr, JsError),
    AttemptTimeout(SocketAddr, JsError),
    /// No address of an autoSelectFamily connect could be reached.
    Exhausted,
    /// A TLS session handle for the client socket.
    Session(Vec<u8>),
    /// Ciphertext to send on, and the end of, a JavaScript stream under TLS.
    Wire(Vec<u8>),
    WireEnd,
}

/// Node's network error: `connect ECONNREFUSED 127.0.0.1:80`, with `address` and `port`.
pub(crate) fn net_error(error: &std::io::Error, syscall: &str, address: Option<&str>, port: Option<u16>) -> JsError {
    let (code, description) = io_code(error);
    let mut message = if syscall == "listen" || syscall == "bind" {
        format!("{syscall} {code}: {description}")
    } else {
        format!("{syscall} {code}")
    };
    match (address, port) {
        (Some(address), Some(port)) => message.push_str(&format!(" {address}:{port}")),
        (Some(address), None) => message.push_str(&format!(" {address}")),
        _ => {}
    }
    let errno = error.raw_os_error().map_or(0, |errno| -errno);
    let mut result = JsError::new(message).with_code(code).with_data("errno", errno).with_data("syscall", syscall);
    if let Some(address) = address {
        result = result.with_data("address", address);
    }
    if let Some(port) = port {
        result = result.with_data("port", port);
    }
    result
}

pub(crate) fn address_json(address: Option<SocketAddr>) -> serde_json::Value {
    match address {
        Some(address) => json!({
            "address": address.ip().to_string(),
            "port": address.port(),
            "family": if address.is_ipv4() { "IPv4" } else { "IPv6" },
        }),
        None => serde_json::Value::Null,
    }
}

pub(super) fn tcp_conn(stream: tokio::net::TcpStream) -> std::io::Result<Conn> {
    // std's `accept` leaves the socket inheritable, so a child spawned later would hold the connection open.
    #[cfg(windows)]
    socket2::SockRef::from(&stream).set_no_inherit(true)?;
    let tcp = private_copy(&socket2::SockRef::from(&stream))?;
    let info =
        json!({ "local": address_json(stream.local_addr().ok()), "remote": address_json(stream.peer_addr().ok()) });
    Ok(Conn { io: Box::new(stream), socket: Some(tcp), tcp: true, info, exporter: None })
}

/// A copy of `socket` that child processes do not inherit. In Windows CI a WinSock duplicate stayed inheritable.
pub(super) fn private_copy(socket: &socket2::Socket) -> std::io::Result<socket2::Socket> {
    let copy = socket.try_clone()?;
    #[cfg(windows)]
    copy.set_no_inherit(true)?;
    Ok(copy)
}

impl Conn {
    /// Another copy of the socket, which keeps the connection open after `io` is dropped.
    pub(super) fn socket_copy(&self) -> Option<socket2::Socket> {
        self.socket.as_ref().and_then(|socket| private_copy(socket).ok())
    }
}

pub(super) fn pipe_conn(io: BoxIo, path: &str) -> Conn {
    Conn { io, socket: None, tcp: false, info: json!({ "path": path }), exporter: None }
}

/// A Unix socket connection, with a copy of the socket so close drains it like TCP.
#[cfg(unix)]
pub(super) fn unix_conn(stream: tokio::net::UnixStream, path: &str) -> Conn {
    let socket = socket2::SockRef::from(&stream).try_clone().ok();
    Conn { io: Box::new(stream), socket, tcp: false, info: json!({ "path": path }), exporter: None }
}

/// A connection with no address of its own, such as TLS over a JavaScript stream.
pub(super) fn plain_conn(io: BoxIo) -> Conn {
    Conn { io, socket: None, tcp: false, info: json!({}), exporter: None }
}

pub(super) async fn secure(
    conn: Result<Conn, JsError>,
    tls: Option<Tls>,
    sender: &Sender,
    id: u64,
) -> Result<Conn, JsError> {
    let conn = conn?;
    let Some(tls) = tls else { return Ok(conn) };
    let (io, extra, exporter) = tls.handshake(conn.io, sender, id).await?;
    let mut info = conn.info;
    info["tls"] = extra;
    Ok(Conn { io, info, exporter: Some(exporter), ..conn })
}

pub(super) fn post(sender: &Sender, id: u64, event: Event) {
    let task: Task = Box::new(move |ctx| deliver(ctx, id, event));
    let _ = sender.send(Message::Task(task));
}

pub(super) fn insert<'js>(ctx: &Ctx<'js>, kind: Kind, callback: Option<Function<'js>>) -> u64 {
    insert_with(ctx, callback, |_| kind)
}

pub(super) fn insert_with<'js>(ctx: &Ctx<'js>, callback: Option<Function<'js>>, make: impl FnOnce(u64) -> Kind) -> u64 {
    let state = state();
    let id = state.next_id();
    let kind = make(id);
    state.add_busy();
    state.resources.borrow_mut().insert(id, Box::new(Entry { referenced: true, task: None, kind }));
    if let Some(callback) = callback {
        state.callbacks.borrow_mut().insert(id, Persistent::save(ctx, callback));
    }
    id
}

fn attempt_json(target: SocketAddr) -> serde_json::Value {
    json!({ "address": target.ip().to_string(), "port": target.port(), "family": if target.is_ipv4() { 4 } else { 6 } })
}

fn report_attempt<'js>(
    ctx: &Ctx<'js>,
    function: &Function<'js>,
    name: &str,
    target: SocketAddr,
    error: &JsError,
) -> rquickjs::Result<()> {
    function.call((name, from_json(ctx, &attempt_json(target))?, error_value(ctx, error)?))
}

pub(super) fn stream_kind(conn: Option<Conn>) -> (Kind, serde_json::Value) {
    let (pending, writer, socket, tcp, info, exporter) = match conn {
        Some(conn) => {
            let (read, write) = tokio::io::split(conn.io);
            (Some(read), Some(write), conn.socket, conn.tcp, conn.info, conn.exporter)
        }
        None => (None, None, None, false, serde_json::Value::Null, None),
    };
    let writer = Arc::new(tokio::sync::Mutex::new(writer));
    let paused = watch::Sender::new(false);
    (Kind::Stream { pending, reader: None, writer, paused, socket, tcp, exported: false, exporter }, info)
}

fn deliver(ctx: &Ctx<'_>, id: u64, event: Event) {
    let state = state();
    let callback = state.callbacks.borrow().get(&id).cloned();
    let Some(function) = callback.and_then(|callback| callback.restore(ctx).ok()) else { return };
    let result = match event {
        Event::Connect(conn) => {
            let (kind, info) = stream_kind(Some(conn));
            if state.with_resource(id, |entry: &mut Entry| entry.kind = kind).is_err() {
                return;
            }
            start(id);
            from_json(ctx, &info).and_then(|info| function.call::<_, ()>(("connect", info)))
        }
        Event::Connection(conn) => {
            let (kind, info) = stream_kind(Some(conn));
            let child = insert(ctx, kind, None);
            from_json(ctx, &info).and_then(|info| function.call::<_, ()>(("connection", info, child)))
        }
        Event::Data(bytes) => bytes_to_js(ctx, bytes).and_then(|bytes| function.call::<_, ()>(("data", bytes))),
        Event::End => function.call::<_, ()>(("end",)),
        Event::Error(error) => error_value(ctx, &error).and_then(|error| function.call::<_, ()>(("error", error))),
        Event::ClientError(error) => {
            error_value(ctx, &error).and_then(|error| function.call::<_, ()>(("clientError", error)))
        }
        Event::Attempt(target) => {
            from_json(ctx, &attempt_json(target)).and_then(|target| function.call::<_, ()>(("attempt", target)))
        }
        Event::AttemptFailed(target, error) => report_attempt(ctx, &function, "attemptFailed", target, &error),
        Event::AttemptTimeout(target, error) => report_attempt(ctx, &function, "attemptTimeout", target, &error),
        Event::Exhausted => function.call::<_, ()>(("exhausted",)),
        Event::Session(bytes) => bytes_to_js(ctx, bytes).and_then(|bytes| function.call::<_, ()>(("session", bytes))),
        Event::Wire(bytes) => bytes_to_js(ctx, bytes).and_then(|bytes| function.call::<_, ()>(("wire", bytes))),
        Event::WireEnd => function.call::<_, ()>(("wireEnd",)),
    };
    if let Err(error) = result {
        report_error(ctx, UncaughtKind::Exception, error);
    }
}

/// A copy of the socket behind a TCP stream or listener, for handle passing. With `mark_exported`, a stream whose
/// copy succeeded is marked shared, so its close leaves the FIN and unread bytes to the other owner.
pub(super) fn socket_of(id: u64, mark_exported: bool) -> Option<std::io::Result<socket2::Socket>> {
    copy_socket(id, mark_exported, true)
}

/// A copy of the socket behind a TCP or Unix stream, or a TCP listener, for a child's stdio. The stream is marked
/// shared once the copy succeeds. IPC stays on `socket_of`, because the receiving side adopts TCP only.
#[cfg(unix)]
pub(super) fn stdio_socket_of(id: u64) -> Option<std::io::Result<socket2::Socket>> {
    copy_socket(id, true, false)
}

fn copy_socket(id: u64, mark_exported: bool, tcp_only: bool) -> Option<std::io::Result<socket2::Socket>> {
    let result = state().with_resource(id, |entry: &mut Entry| match &mut entry.kind {
        Kind::Stream { socket: Some(socket), tcp, exported, .. } if *tcp || !tcp_only => {
            let copy = private_copy(socket);
            if mark_exported && copy.is_ok() {
                *exported = true;
            }
            Some(copy)
        }
        Kind::TcpListener(server) => server.socket_copy(),
        _ => None,
    });
    result.ok().flatten()
}

/// Mark a TCP stream as shared with another process, as `socket_of` does; false for anything else.
pub(super) fn mark_exported(id: u64) -> bool {
    let result = state().with_resource(id, |entry: &mut Entry| match &mut entry.kind {
        Kind::Stream { socket: Some(_), tcp: true, exported, .. } => {
            *exported = true;
            true
        }
        _ => false,
    });
    result.unwrap_or(false)
}

/// Register an open connection that no listener produced; reading starts when JavaScript attaches.
pub(super) fn adopt(ctx: &Ctx<'_>, conn: Conn) -> (u64, serde_json::Value) {
    let (kind, info) = stream_kind(Some(conn));
    (insert(ctx, kind, None), info)
}

/// Begin reading a stream whose callback is set; reads wait while it is paused.
fn start(id: u64) {
    let state = state();
    let sender = state.sender.clone();
    let tokio = state.shared.tokio.clone();
    let _ = state.with_resource(id, |entry: &mut Entry| {
        let Kind::Stream { pending, reader, paused, .. } = &mut entry.kind else { return };
        let Some(mut read) = pending.take() else { return };
        let mut paused = paused.subscribe();
        let task = tokio.spawn(async move {
            let mut buffer = vec![0; 64 * 1024];
            loop {
                while *paused.borrow_and_update() {
                    if paused.changed().await.is_err() {
                        return;
                    }
                }
                // A pause also cancels a pending read, so a socket handed to a child is left to it.
                let result = tokio::select! {
                    biased;
                    changed = paused.changed() => match changed {
                        Ok(()) => continue,
                        Err(_) => return,
                    },
                    result = read.read(&mut buffer) => result,
                };
                match result {
                    Ok(0) => break,
                    // libuv reports a broken named pipe as EOF.
                    Err(error) if matches!(error.kind(), ErrorKind::UnexpectedEof | ErrorKind::BrokenPipe) => break,
                    Ok(count) => post(&sender, id, Event::Data(buffer[..count].to_vec())),
                    Err(error) => {
                        return post(&sender, id, Event::Error(net_error(&read_error(error), "read", None, None)));
                    }
                }
            }
            post(&sender, id, Event::End);
        });
        *reader = Some(task.abort_handle());
    });
}

/// libuv reports a read that Windows aborted (WSAECONNABORTED, 10053) as a reset (WSAECONNRESET,
/// 10054), as Unix reports a peer reset.
fn read_error(error: std::io::Error) -> std::io::Error {
    if cfg!(windows) && error.raw_os_error() == Some(10053) { std::io::Error::from_raw_os_error(10054) } else { error }
}

/// Drop bytes the peer sent that nobody read. libuv reads them as they arrive, so Node closes with an
/// empty queue and the peer sees an orderly end; closing over unread bytes makes the kernel reset.
fn discard_unread(socket: &socket2::Socket) {
    let mut buffer = [std::mem::MaybeUninit::<u8>::uninit(); 64 * 1024];
    if socket.set_nonblocking(true).is_err() {
        return;
    }
    for _ in 0..64 {
        if !socket.recv(&mut buffer).is_ok_and(|count| count > 0) {
            break;
        }
    }
}

pub(super) fn set_ref(id: u64, referenced: bool) {
    let state = state();
    let changed = state.with_resource(id, |entry: &mut Entry| std::mem::replace(&mut entry.referenced, referenced));
    match changed {
        Ok(previous) if previous != referenced && referenced => state.add_busy(),
        Ok(previous) if previous != referenced => state.remove_busy(),
        _ => {}
    }
}

pub(super) fn close(id: u64) {
    set_ref(id, false);
    let state = state();
    state.callbacks.borrow_mut().remove(&id);
    let Some(resource) = state.resources.borrow_mut().remove(&id) else { return };
    let Ok(entry) = resource.downcast::<Entry>() else { return };
    let Entry { task, kind, .. } = *entry;
    if let Some(task) = task {
        task.abort();
        // The pipe accept task still owns its OS handle.
        if matches!(kind, Kind::PipeListener(_)) {
            let deadline = std::time::Instant::now() + Duration::from_secs(1);
            while !task.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_micros(200));
            }
        }
    }
    match kind {
        Kind::Stream { reader, writer, socket, tcp, exported, .. } => {
            if let Some(reader) = &reader {
                reader.abort();
            }
            state.shared.tokio.spawn(async move {
                drop(writer.lock().await.take());
                let Some(socket) = socket.filter(|_| !exported) else { return };
                // Node's close sends the FIN at once. Send it before the discard: bytes that arrive later
                // then reset a connection the peer already saw end, and the peer's read gets EOF.
                let _ = socket.shutdown(std::net::Shutdown::Write);
                while reader.as_ref().is_some_and(|reader| !reader.is_finished()) {
                    tokio::task::yield_now().await;
                }
                // A Unix socket resets its peer when it closes over unread bytes, even after its FIN.
                // Shutting its read side stops the peer from sending more, so the discard empties it.
                if !tcp {
                    let _ = socket.shutdown(std::net::Shutdown::Read);
                }
                discard_unread(&socket);
            });
        }
        Kind::PipeListener(path) if cfg!(unix) => {
            let _ = std::fs::remove_file(path);
        }
        Kind::TcpListener(_) | Kind::PipeListener(_) => {}
    }
}

pub(super) fn parse_options<'js, T: serde::de::DeserializeOwned>(
    ctx: &Ctx<'js>,
    options: Value<'js>,
) -> rquickjs::Result<T> {
    let json = to_json(ctx, options).map_err(|error| throw(ctx, &error))?;
    serde_json::from_value(json).map_err(|error| throw(ctx, &JsError::type_error(error.to_string())))
}

pub(super) fn parse_ip(ctx: &Ctx<'_>, address: &str, port: u16) -> rquickjs::Result<SocketAddr> {
    let ip = address.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>();
    let ip = ip.map_err(|_| throw(ctx, &JsError::type_error(format!("Invalid IP address: {address}"))))?;
    Ok(SocketAddr::new(ip, port))
}

fn writer(ctx: &Ctx<'_>, id: u64) -> rquickjs::Result<Writer> {
    let found = state().with_resource(id, |entry: &mut Entry| match &entry.kind {
        Kind::Stream { writer, .. } => Some(writer.clone()),
        Kind::TcpListener(_) | Kind::PipeListener(_) => None,
    });
    found.ok().flatten().ok_or_else(|| throw(ctx, &JsError::new("This socket is closed").with_code("EPIPE")))
}

fn is_pipe(id: u64) -> bool {
    let found = state().with_resource(id, |entry: &mut Entry| matches!(entry.kind, Kind::Stream { tcp: false, .. }));
    found.unwrap_or(false)
}

/// Close a named pipe whose write side was shut down, and report EOF unless the reader already ended.
fn end_pipe(ctx: &Ctx<'_>, id: u64) {
    let state = state();
    let ended = state.with_resource(id, |entry: &mut Entry| {
        let Kind::Stream { pending, reader, writer, .. } = &mut entry.kind else { return false };
        if reader.as_ref().is_some_and(|task| task.is_finished()) {
            return false;
        }
        if let Some(task) = reader.take() {
            task.abort();
        }
        pending.take();
        let writer = writer.clone();
        state.shared.tokio.spawn(async move { drop(writer.lock().await.take()) });
        true
    });
    if ended.unwrap_or(false) {
        deliver(ctx, id, Event::End);
    }
}

fn with_tcp(ctx: &Ctx<'_>, id: u64, f: impl FnOnce(&socket2::Socket) -> std::io::Result<()>) -> rquickjs::Result<()> {
    let result = state().with_resource(id, |entry: &mut Entry| match &entry.kind {
        Kind::Stream { socket: Some(tcp), tcp: true, .. } => f(tcp),
        _ => Ok(()),
    });
    match result {
        Ok(Err(error)) => Err(throw(ctx, &net_error(&error, "setsockopt", None, None))),
        _ => Ok(()),
    }
}

fn set_paused(id: u64, value: bool) {
    let _ = state().with_resource(id, |entry: &mut Entry| {
        if let Kind::Stream { paused, .. } = &entry.kind {
            paused.send_replace(value);
        }
    });
}

async fn write_all(writer: Writer, bytes: Vec<u8>) -> Result<(), JsError> {
    let mut guard = writer.lock().await;
    let broken = || net_error(&std::io::ErrorKind::BrokenPipe.into(), "write", None, None);
    let stream = guard.as_mut().ok_or_else(broken)?;
    stream.write_all(&bytes).await.map_err(|error| net_error(&error, "write", None, None))?;
    stream.flush().await.map_err(|error| net_error(&error, "write", None, None))
}

pub(crate) fn natives<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    set_fn(&object, "connect", super::net_connect::connect)?;
    set_fn(&object, "listen", super::net_server::listen)?;
    super::handles::natives(&object)?;
    set_fn(&object, "start", |ctx: Ctx<'js>, id: u64, callback: Function<'js>| {
        state().callbacks.borrow_mut().insert(id, Persistent::save(&ctx, callback));
        start(id);
    })?;
    set_fn(&object, "write", |ctx: Ctx<'js>, id: u64, data: TypedArray<'js, u8>| {
        let work = write_all(writer(&ctx, id)?, bytes_of(&data));
        spawn_op(&ctx, work, |ctx, ()| Ok(Value::new_undefined(ctx.clone())))
    })?;
    set_fn(&object, "shutdown", |ctx: Ctx<'js>, id: u64| {
        let writer = writer(&ctx, id)?;
        let pipe = cfg!(windows).then(|| state().sender.clone()).filter(|_| is_pipe(id));
        let work = async move {
            if let Some(stream) = writer.lock().await.as_mut() {
                stream.shutdown().await.map_err(|error| net_error(&error, "shutdown", None, None))?;
                // A named pipe cannot be half-closed. Like libuv, close it 50 ms after the shutdown and report
                // EOF, so the peer sees the end of the stream.
                if let Some(sender) = pipe {
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        let task: Task = Box::new(move |ctx| end_pipe(ctx, id));
                        let _ = sender.send(Message::Task(task));
                    });
                }
            }
            Ok(())
        };
        spawn_op(&ctx, work, |ctx, ()| Ok(Value::new_undefined(ctx.clone())))
    })?;
    set_fn(&object, "close", close)?;
    set_fn(&object, "ref", set_ref)?;
    set_fn(&object, "pause", |id: u64| set_paused(id, true))?;
    set_fn(&object, "resume", |id: u64| set_paused(id, false))?;
    set_fn(&object, "setNoDelay", |ctx: Ctx<'js>, id: u64, enable: bool| {
        with_tcp(&ctx, id, |tcp| tcp.set_tcp_nodelay(enable))
    })?;
    set_fn(&object, "setKeepAlive", |ctx: Ctx<'js>, id: u64, enable: bool, delay: u64| {
        with_tcp(&ctx, id, |tcp| {
            tcp.set_keepalive(enable)?;
            if enable && delay > 0 {
                tcp.set_tcp_keepalive(&socket2::TcpKeepalive::new().with_time(Duration::from_secs(delay)))?;
            }
            Ok(())
        })
    })?;
    Ok(object)
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn an_aborted_read_is_a_reset() {
        let error = super::read_error(std::io::Error::from_raw_os_error(10053));
        assert_eq!(super::net_error(&error, "read", None, None).code.as_deref(), Some("ECONNRESET"));
    }
}
