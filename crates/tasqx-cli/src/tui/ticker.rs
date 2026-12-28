//! When a screen that stays open reads the store again: the dashboard, `pick`.

use std::time::{Duration, Instant};

use serde_json::json;
use tasqx_core::ApiError;

use crate::backend::Backend;

/// How often an open screen checks the store: five seconds after the last
/// check, however many keys were pressed in between (#33). A check reads
/// [`data_mark`] alone and re-reads the screen only when the mark moved.
///
/// Five seconds rather than a configurable interval: a refresh of the dashboard
/// is four reads, one of which (`report.summary`) aggregates token measurements across the
/// store, so a knob here is an invitation to set a number that makes the
/// screen slow and blame the screen. There `r` is always available, and `R`
/// turns the tick off entirely.
const REFRESH_TICK: Duration = Duration::from_secs(5);

/// The longest a screen goes without a full read while it ticks, even
/// when nothing was written (D286). What it draws also moves with the clock:
/// a running task's elapsed time (which the read carries), a deadline that
/// turns overdue, "2d ago". At minute resolution, a minute is how late any
/// of them may be.
const STALE_AFTER: Duration = Duration::from_secs(60);

/// The store's write watermark: the newest event in append order, or `None`
/// on a store with none. Every write logs an event (a token measurement and an
/// attribution included), so an unchanged mark means nothing a screen
/// draws was written (#33, D286). One indexed row, against the four reads
/// a refresh of the dashboard makes.
pub(crate) fn data_mark(be: &mut Backend) -> Result<Option<String>, ApiError> {
    let page = be.call("event.list", &json!({ "limit": 1, "order": "append" }))?;
    Ok(page["events"][0]["id"].as_str().map(str::to_string))
}

/// What a screen was last read at: the mark, and when, on its input's clock.
pub(crate) struct Ticker {
    seen: Option<String>,
    read_at: Instant,
    /// The end of the last tick, whatever came of it.
    checked: Instant,
}

/// A read that is due, and the mark it will be at: read before the rows, so a
/// write in between is read at the next tick.
pub(crate) struct Due(Option<String>);

impl Ticker {
    pub(crate) fn new(seen: Option<String>, now: Instant) -> Self {
        Ticker {
            seen,
            read_at: now,
            checked: now,
        }
    }

    /// What is LEFT of the tick since the last check, not a fresh five seconds
    /// per event (#33): every key, resize and (on Windows) key release used to
    /// restart it, so steady navigation never refreshed at all.
    pub(crate) fn left(&self, now: Instant) -> Duration {
        REFRESH_TICK.saturating_sub(now - self.checked)
    }

    /// The tick: one small read, which says whether the big ones are due,
    /// because the store moved or the clock-driven text is a minute old (D286).
    pub(crate) fn due(&self, be: &mut Backend, now: Instant) -> Result<Option<Due>, ApiError> {
        let mark = data_mark(be)?;
        let due = mark != self.seen || now - self.read_at >= STALE_AFTER;
        Ok(due.then_some(Due(mark)))
    }

    /// The tick ended at `now`, also when the store did not answer. Counted
    /// from its start, one that took five seconds would be followed by the
    /// next at once, and no key would be read again.
    pub(crate) fn ended(&mut self, now: Instant) {
        self.checked = now;
    }

    /// What was `due` is read, as of `now`.
    pub(crate) fn caught_up(&mut self, due: Due, now: Instant) {
        self.read(due.0, now);
    }

    /// The screen was read at `now`, `seen` being the mark read before it.
    pub(crate) fn read(&mut self, seen: Option<String>, now: Instant) {
        *self = Ticker::new(seen, now);
    }
}
