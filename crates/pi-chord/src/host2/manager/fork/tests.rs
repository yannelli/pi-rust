use super::{Arc, ControlListeners, ControlMessage, Mutex, lock};
use crate::host2::manager::StatusReport;

fn status(viewers: u64) -> ControlMessage {
    ControlMessage::Status(StatusReport { viewers: Some(viewers), ..StatusReport::default() })
}

fn fatal() -> ControlMessage {
    ControlMessage::Fatal { message: "refused".into(), reason: Some("locked".into()) }
}

#[test]
fn early_controls_keep_the_first_outcome_and_latest_status_in_order() {
    for (first, second) in [(fatal(), ControlMessage::Ready), (ControlMessage::Ready, fatal())] {
        let controls = ControlListeners::default();
        controls.deliver(status(1));
        controls.deliver(first.clone());
        controls.deliver(status(2));
        controls.deliver(second);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        controls.listen(Arc::new(move |message| lock(&sink).push(message.clone())));
        assert_eq!(*lock(&seen), [first, status(2)]);
    }
}

#[test]
fn live_controls_cannot_overtake_replay_or_reach_late_listeners() {
    let controls = Arc::new(ControlListeners::default());
    controls.deliver(status(1));
    controls.deliver(ControlMessage::Ready);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let weak = Arc::downgrade(&controls);
    controls.listen(Arc::new(move |message| {
        lock(&sink).push((1, message.clone()));
        if message == &status(1) {
            let controls = weak.upgrade().unwrap();
            controls.deliver(fatal());
            let later = sink.clone();
            controls.listen(Arc::new(move |message| lock(&later).push((2, message.clone()))));
            controls.deliver(status(2));
        }
    }));
    controls.deliver(status(3));
    assert_eq!(
        *lock(&seen),
        [
            (1, status(1)),
            (1, ControlMessage::Ready),
            (1, fatal()),
            (1, status(2)),
            (2, status(2)),
            (1, status(3)),
            (2, status(3)),
        ]
    );
}
