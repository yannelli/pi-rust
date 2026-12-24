//! `ConnectionsList` of `internalBinding('http_parser')`: the parsers of a server's connections,
//! ordered as Node's `std::set` with `ParserComparator` (idle ones first, then by the time their
//! current message began), for `closeIdleConnections` and the headers and request timeouts.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::sync::OnceLock;
use std::time::Instant;

use rquickjs::{Ctx, Object, Persistent};

use super::http_parser::HttpParser;

/// Nanoseconds on a monotonic clock, never 0 (0 marks an idle parser).
pub(super) fn hrtime() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as u64 + 1
}

struct Entry {
    object: Persistent<Object<'static>>,
    parser: Weak<HttpParser>,
}

type Set = BTreeMap<(u64, u64), Entry>;

#[derive(Default)]
pub(super) struct Connections {
    all: RefCell<Set>,
    active: RefCell<Set>,
}

impl Connections {
    /// Insert the parser under its current start time; `active` also adds it to the active set.
    pub(super) fn add<'js>(&self, ctx: &Ctx<'js>, object: &Object<'js>, parser: &Rc<HttpParser>, active: bool) {
        let entry = || Entry { object: Persistent::save(ctx, object.clone()), parser: Rc::downgrade(parser) };
        self.all.borrow_mut().insert(parser.key(), entry());
        if active {
            self.active.borrow_mut().insert(parser.key(), entry());
        }
    }

    /// Remove the parser from both sets, under its current start time.
    pub(super) fn remove(&self, parser: &HttpParser) {
        let key = parser.key();
        let removed = (self.all.borrow_mut().remove(&key), self.active.borrow_mut().remove(&key));
        drop(removed);
    }

    fn objects<'js>(ctx: &Ctx<'js>, set: &Set, keep: impl Fn(&(u64, u64)) -> bool) -> Vec<Object<'js>> {
        set.iter()
            .filter(|(key, _)| keep(key))
            .filter_map(|(_, entry)| entry.object.clone().restore(ctx).ok())
            .collect()
    }

    pub(super) fn all<'js>(&self, ctx: &Ctx<'js>) -> Vec<Object<'js>> {
        Self::objects(ctx, &self.all.borrow(), |_| true)
    }

    pub(super) fn idle<'js>(&self, ctx: &Ctx<'js>) -> Vec<Object<'js>> {
        Self::objects(ctx, &self.all.borrow(), |(start, _)| *start == 0)
    }

    pub(super) fn active<'js>(&self, ctx: &Ctx<'js>) -> Vec<Object<'js>> {
        Self::objects(ctx, &self.active.borrow(), |_| true)
    }

    /// Active parsers whose headers or whole request took too long, which leave the active set.
    pub(super) fn expired<'js>(&self, ctx: &Ctx<'js>, headers_timeout: u32, request_timeout: u32) -> Vec<Object<'js>> {
        let mut headers_timeout = u64::from(headers_timeout) * 1_000_000;
        let mut request_timeout = u64::from(request_timeout) * 1_000_000;
        if headers_timeout == 0 && request_timeout == 0 {
            return Vec::new();
        } else if request_timeout > 0 && headers_timeout > request_timeout {
            std::mem::swap(&mut headers_timeout, &mut request_timeout);
        }
        let now = hrtime();
        let deadline = |timeout: u64| if timeout > 0 && now > timeout { now - timeout } else { 0 };
        let (headers_deadline, request_deadline) = (deadline(headers_timeout), deadline(request_timeout));
        if headers_deadline == 0 && request_deadline == 0 {
            return Vec::new();
        }
        let mut active = self.active.borrow_mut();
        let expired: Vec<(u64, u64)> = active
            .iter()
            .filter(|((start, _), entry)| {
                let headers_done = entry.parser.upgrade().is_some_and(|parser| parser.headers_completed.get());
                (!headers_done && headers_deadline > 0 && *start < headers_deadline)
                    || (request_deadline > 0 && *start < request_deadline)
            })
            .map(|(key, _)| *key)
            .collect();
        expired.iter().filter_map(|key| active.remove(key)).filter_map(|entry| entry.object.restore(ctx).ok()).collect()
    }
}
