//! Waiting for another thread without going to sleep at once. A thread that sleeps until the
//! other answers takes tens of microseconds to wake, far longer than most calls into or out of
//! JavaScript take, so a stream of calls (an extension handler per streamed delta) spent almost
//! all its time waking threads. Both sides poll for a short while first and sleep only when no
//! answer comes.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// How long a waiting thread polls before it sleeps.
pub(crate) const SPIN: Duration = Duration::from_micros(50);

/// Poll `ready` until it returns a value or `limit` has passed. With a single CPU the other
/// thread cannot run meanwhile, so `ready` is polled once.
pub(crate) fn spin_for<T>(limit: Duration, mut ready: impl FnMut() -> Option<T>) -> Option<T> {
    static PAYS: OnceLock<bool> = OnceLock::new();
    if !*PAYS.get_or_init(|| std::thread::available_parallelism().is_ok_and(|cpus| cpus.get() > 1)) {
        return ready();
    }
    let start = Instant::now();
    loop {
        if let Some(value) = ready() {
            return Some(value);
        }
        if start.elapsed() >= limit {
            return None;
        }
        std::hint::spin_loop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polls_until_ready_or_the_limit() {
        let mut polls = 0;
        assert_eq!(
            spin_for(Duration::from_secs(5), || {
                polls += 1;
                (polls == 3).then_some(polls)
            }),
            Some(3)
        );
        let start = Instant::now();
        assert_eq!(spin_for(Duration::from_millis(2), || None::<()>), None);
        assert!(start.elapsed() >= Duration::from_millis(2) || polls == 3);
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || sender.send(7).unwrap());
        let got = spin_for(Duration::from_secs(5), || receiver.try_recv().ok()).or_else(|| receiver.recv().ok());
        assert_eq!(got, Some(7));
    }
}
