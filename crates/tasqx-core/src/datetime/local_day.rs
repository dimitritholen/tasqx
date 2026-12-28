//! What day it is here, and what the clock says ([`clock`]): the one place that
//! reads the machine's time zone (D377, D382).
//!
//! The store holds two kinds of value in a date field, and both are instants in
//! UTC. A **whole day** is a date typed without a time: its first second, or its
//! last for a period end like `today` (D53, D104). It names a date, the same one
//! on every machine, and that date begins and ends with the day of whoever reads
//! it. Anything else is a **moment**, which is the same instant everywhere.
//!
//! Nothing here is cached: `jiff` keeps the system zone for a few minutes and
//! reads it again after that, so a daemon that runs for weeks follows a change of
//! zone, and summer time is a rule of the zone itself.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::Timestamp;

pub mod clock;
pub mod distance;

/// The zone of this machine, or UTC when it cannot be read.
fn zone() -> TimeZone {
    known_zone().unwrap_or(TimeZone::UTC)
}

fn known_zone() -> Option<TimeZone> {
    // A unit test pins its zone or is in UTC, whatever `TZ` the shell has.
    #[cfg(test)]
    return Some(pinned::zone().unwrap_or(TimeZone::UTC));
    #[cfg(not(test))]
    TimeZone::try_system().ok().filter(|tz| !tz.is_unknown())
}

/// The zone the days here are counted in, for a caller that keeps instants it
/// worked out and has to know when they no longer hold.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Zone(TimeZone);

impl Zone {
    pub(crate) fn here() -> Zone {
        Zone(zone())
    }
}

/// The calendar date here at `at`: "today" when `at` is now, and the day
/// something happened on when it is a stamp.
#[must_use]
pub fn local_date(at: Timestamp) -> Date {
    at.to_zoned(zone()).date()
}

/// The instant `day` begins here. On a day whose midnight the clock skips, the
/// first instant there is.
#[must_use]
pub fn local_midnight(day: Date) -> Timestamp {
    midnight_in(day, &zone())
}

/// The date a deadline is shown on: a whole day is its own date in every zone,
/// and a time is on the day it is here.
#[must_use]
pub fn deadline_date(at: Timestamp) -> Date {
    whole_day(at).unwrap_or_else(|| local_date(at))
}

/// `day` as the store spells a date without a time: midnight UTC (D53).
#[must_use]
pub fn date_marker(day: Date) -> Timestamp {
    midnight_in(day, &TimeZone::UTC)
}

/// The date that a whole day is stored as (D53, D104).
fn marked_date(at: Timestamp) -> Date {
    at.to_zoned(TimeZone::UTC).date()
}

/// The date `at` stands for, when it is a whole day.
#[must_use]
pub fn whole_day(at: Timestamp) -> Option<Date> {
    edge_of_day(at).map(|_| marked_date(at))
}

/// The same whole day, spelled as its first second; a moment is itself.
pub(crate) fn day_begins(at: Timestamp) -> Timestamp {
    whole_day(at).map_or(at, date_marker)
}

/// When `at` is on the clock here: a whole day begins, or ends, with the local
/// day, and a moment is itself. Every comparison of a stored date with the clock
/// goes through this.
#[must_use]
pub fn clock_instant(at: Timestamp) -> Timestamp {
    match edge_of_day(at) {
        Some(_) => clock_instant_in(at, &zone()),
        None => at,
    }
}

/// When `at` is over here: a whole day as the next local day begins, whichever
/// way it is stored, and a moment at itself. A deadline is late from then on.
#[must_use]
pub fn ends_at(at: Timestamp) -> Timestamp {
    match edge_of_day(at) {
        Some(_) => end_in(marked_date(at), &zone()),
        None => at,
    }
}

/// The last second of a day is the one before the next day begins. Its clock
/// reading is no way to find it: where the clock goes back at midnight, 23:59:59
/// comes twice.
fn clock_instant_in(at: Timestamp, tz: &TimeZone) -> Timestamp {
    match edge_of_day(at) {
        Some(Edge::First) => midnight_in(marked_date(at), tz),
        Some(Edge::Last) => {
            let end = end_in(marked_date(at), tz);
            Timestamp::from_second(end.as_second() - 1).unwrap_or(end)
        }
        None => at,
    }
}

/// Where the day after `day` begins.
fn end_in(day: Date, tz: &TimeZone) -> Timestamp {
    day.tomorrow()
        .map_or(Timestamp::MAX, |next| midnight_in(next, tz))
}

fn midnight_in(day: Date, tz: &TimeZone) -> Timestamp {
    match day.to_zoned(tz.clone()) {
        Ok(z) => z.timestamp(),
        Err(_) if day.year() < 0 => Timestamp::MIN,
        Err(_) => Timestamp::MAX,
    }
}

/// Which second of its day a whole day is stored as: `00:00:00` or `23:59:59`.
#[derive(Clone, Copy)]
enum Edge {
    First,
    Last,
}

/// The edge a whole day is stored as, or `None` for a moment.
/// Arithmetic rather than a calendar: this runs for every row of a list.
fn edge_of_day(at: Timestamp) -> Option<Edge> {
    if at.subsec_nanosecond() != 0 {
        return None;
    }
    match at.as_second().rem_euclid(86_400) {
        0 => Some(Edge::First),
        86_399 => Some(Edge::Last),
        _ => None,
    }
}

/// The zone a test runs in. `jiff` keeps the system's for minutes, so a test
/// that changes `TZ` halfway is not heard.
#[cfg(test)]
pub(crate) mod pinned {
    use std::cell::RefCell;

    use jiff::tz::TimeZone;

    thread_local!(static ZONE: RefCell<Option<TimeZone>> = const { RefCell::new(None) });

    pub(super) fn zone() -> Option<TimeZone> {
        ZONE.with_borrow(Clone::clone)
    }

    /// Pin this thread, which is this test, to a POSIX zone.
    pub(crate) fn set(posix: &str) {
        let tz = TimeZone::posix(posix).expect("a POSIX zone");
        ZONE.set(Some(tz));
    }
}

#[cfg(test)]
mod tests;
