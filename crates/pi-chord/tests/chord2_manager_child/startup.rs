//! Start the manager only after the real fork driver has dispatched the child's startup control.

use std::sync::Arc;

use pi_chord::host2::{
    ChordErrorCode, ControlMessage, Driver, ForkDriver, HostManager, HostManagerOptions, Instance, Status, process_lock,
};
use pi_chord::{ChordResult, json};
use tokio::sync::{Notify, oneshot};

use super::unix::{call, options};

struct Prestarted(Arc<dyn Instance>);

impl Driver for Prestarted {
    fn spawn(&self) -> ChordResult<Arc<dyn Instance>> {
        Ok(self.0.clone())
    }
}

fn manager(child: Arc<dyn Instance>) -> HostManager {
    HostManager::new(HostManagerOptions::new(Arc::new(Prestarted(child))))
}

pub(super) async fn early_fatal() {
    let name = format!("chord2-test-{}-early-fatal", std::process::id());
    let held = process_lock(&name).await.unwrap();
    let child = ForkDriver::new(options(&[], Some(&name))).spawn().unwrap();
    // The reader dispatches the fatal before it closes the link. The exit is also ready at start.
    let (closed, disconnected) = oneshot::channel();
    child.link().on_close(Box::new(move |_| {
        let _ = closed.send(());
    }));
    disconnected.await.unwrap();
    assert_eq!(child.exited().await.code, Some(1));
    held.release();

    let manager = manager(child);
    let error = manager.start().await.err().expect("locked");
    assert_eq!((error.code(), error.reason()), (Some(ChordErrorCode::Unavailable), Some("locked")), "{error}");
    assert_eq!(
        error.to_string(),
        format!("unavailable/locked: child failed: unavailable/locked: lock {name} is held by another process")
    );
    assert_eq!(manager.status(), Status::Stopped);
}

pub(super) async fn early_ready() {
    let mut options = options(&[], None);
    let ready = Arc::new(Notify::new());
    let tapped = ready.clone();
    options.on_message = Some(Arc::new(move |message| {
        if ControlMessage::unwrap(message) == Some(ControlMessage::Ready) {
            tapped.notify_one();
        }
    }));
    let child = ForkDriver::new(options).spawn().unwrap();
    ready.notified().await;
    // The tap precedes dispatch. A subsequent reply on the same reader proves dispatch finished.
    call(&child, 1, "echo", json!("before start")).await;

    let manager = manager(child.clone());
    assert!(Arc::ptr_eq(&manager.start().await.unwrap(), &child));
    assert_eq!(manager.status(), Status::Running);
    manager.stop().await;
    assert_eq!(child.exited().await.code, Some(0));
}
