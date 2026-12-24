//! What day it is here: the one place that reads the machine's time zone (D377).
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

/// The zone of this machine, or UTC when it cannot be read.
fn zone() -> TimeZone {
    #[cfg(test)]
    if let Some(tz) = pinned::zone() {
        return tz;
    }
    TimeZone::try_system().unwrap_or(TimeZone::UTC)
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

/// The date a deadline was typed as, which is its date in UTC (D53): a whole day
/// is that day in every zone, and a typed clock is a UTC clock on the day it was
/// typed with (D132).
#[must_use]
pub fn typed_date(at: Timestamp) -> Date {
    at.to_zoned(TimeZone::UTC).date()
}

/// The date a deadline is shown on at `now`: the one it was typed as. A UTC
/// clock can fall on the other side of the local midnight than its own date, so
/// one that has passed is never shown on a day to come, nor one to come on a day
/// that is over.
#[must_use]
pub fn deadline_date(at: Timestamp, now: Timestamp) -> Date {
    deadline_date_on(at, now, local_date(now))
}

fn deadline_date_on(at: Timestamp, now: Timestamp, today: Date) -> Date {
    let day = typed_date(at);
    match edge_of_day(at) {
        Some(_) => day,
        None if at < now => day.min(today),
        None => day.max(today),
    }
}

/// `day` as the store spells a date without a time: midnight UTC (D53).
#[must_use]
pub fn date_marker(day: Date) -> Timestamp {
    midnight_in(day, &TimeZone::UTC)
}

/// The date `at` stands for, when it is a whole day.
#[must_use]
pub fn whole_day(at: Timestamp) -> Option<Date> {
    edge_of_day(at).map(|_| typed_date(at))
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
        Some(_) => end_in(typed_date(at), &zone()),
        None => at,
    }
}

/// The last second of a day is the one before the next day begins. Its clock
/// reading is no way to find it: where the clock goes back at midnight, 23:59:59
/// comes twice.
fn clock_instant_in(at: Timestamp, tz: &TimeZone) -> Timestamp {
    match edge_of_day(at) {
        Some(Edge::First) => midnight_in(typed_date(at), tz),
        Some(Edge::Last) => {
            let end = end_in(typed_date(at), tz);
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
mod tests {
    use super::*;

    fn at(s: &str) -> Timestamp {
        s.parse().expect("an instant")
    }

    fn zone(name: &str) -> TimeZone {
        TimeZone::posix(name).expect("a POSIX zone, which needs no database")
    }

    /// Where the 21st of December begins and ends in four zones.
    #[test]
    fn a_whole_day_begins_and_ends_with_the_local_day() {
        for (tz, first, last) in [
            ("UTC0", "2026-12-21T00:00:00Z", "2026-12-21T23:59:59Z"),
            ("CET-1", "2026-12-20T23:00:00Z", "2026-12-21T22:59:59Z"),
            ("EST5", "2026-12-21T05:00:00Z", "2026-12-22T04:59:59Z"),
            ("IST-5:30", "2026-12-20T18:30:00Z", "2026-12-21T18:29:59Z"),
        ] {
            let tz = zone(tz);
            let here = |s: &str| clock_instant_in(at(s), &tz);
            assert_eq!(here("2026-12-21T00:00:00Z"), at(first), "{tz:?}");
            assert_eq!(here("2026-12-21T23:59:59Z"), at(last), "{tz:?}");
        }
    }

    /// The day in March that has 23 hours and the one in October that has 25.
    #[test]
    fn a_day_the_clock_changes_on_is_as_long_as_it_is() {
        let tz = zone("CET-1CEST,M3.5.0,M10.5.0/3");
        let hours = |day: &str| {
            let first = clock_instant_in(at(&format!("{day}T00:00:00Z")), &tz);
            let last = clock_instant_in(at(&format!("{day}T23:59:59Z")), &tz);
            (last.as_second() + 1 - first.as_second()) / 3600
        };
        assert_eq!(hours("2026-03-29"), 23);
        assert_eq!(hours("2026-10-25"), 25);
        assert_eq!(hours("2026-10-26"), 24);
    }

    /// Chile goes back an hour at midnight, so the 4th of April has 23:59:59
    /// twice. The day ends after the second, however it is stored.
    #[test]
    fn a_day_whose_last_hour_comes_twice_ends_after_the_second() {
        let tz = zone("<-04>4<-03>,M9.1.6/24,M4.1.6/24");
        let last = clock_instant_in(at("2026-04-04T23:59:59Z"), &tz);
        assert_eq!(last, at("2026-04-05T03:59:59Z"));
        let end = end_in(jiff::civil::date(2026, 4, 4), &tz);
        assert_eq!(end, at("2026-04-05T04:00:00Z"));
    }

    /// The clock skips midnight on this day, so it begins at one.
    #[test]
    fn a_day_without_a_midnight_begins_at_its_first_instant() {
        let tz = zone("<-04>4<-03>,M9.1.6/24,M4.1.6/24");
        assert_eq!(
            clock_instant_in(at("2026-09-06T00:00:00Z"), &tz),
            at("2026-09-06T04:00:00Z")
        );
    }

    #[test]
    fn a_moment_is_the_same_instant_in_every_zone() {
        for s in [
            "2026-12-21T17:30:00Z",
            "2026-12-21T23:59:58Z",
            "2026-12-21T00:00:00.5Z",
        ] {
            assert_eq!(clock_instant_in(at(s), &zone("EST5")), at(s));
            assert_eq!(whole_day(at(s)), None);
        }
        assert_eq!(
            whole_day(at("2026-12-21T23:59:59Z")),
            Some(jiff::civil::date(2026, 12, 21))
        );
    }

    /// A typed UTC clock between the two midnights is on the right side of now.
    #[test]
    fn a_deadline_is_not_shown_on_a_day_its_own_clock_contradicts() {
        let (d20, d21) = (
            jiff::civil::date(2026, 12, 20),
            jiff::civil::date(2026, 12, 21),
        );
        // UTC+1, half past midnight on the 21st: 23:45Z is still to come today.
        let now = at("2026-12-20T23:30:00Z");
        assert_eq!(deadline_date_on(at("2026-12-20T23:45:00Z"), now, d21), d21);
        assert_eq!(deadline_date_on(at("2026-12-20T17:00:00Z"), now, d21), d20);
        // UTC-5, eight in the evening of the 20th: 00:30Z has passed today.
        let now = at("2026-12-21T01:00:00Z");
        assert_eq!(deadline_date_on(at("2026-12-21T00:30:00Z"), now, d20), d20);
        assert_eq!(deadline_date_on(at("2026-12-21T09:00:00Z"), now, d20), d21);
        // A whole day is never moved.
        assert_eq!(deadline_date_on(at("2026-12-21T00:00:00Z"), now, d20), d21);
    }

    /// The edges of what an instant can hold do not panic.
    #[test]
    fn the_first_and_the_last_day_have_a_midnight() {
        for tz in ["CET-1", "EST5"] {
            let tz = zone(tz);
            let _ = midnight_in(Date::MIN, &tz);
            assert_eq!(midnight_in(Date::MAX, &tz), Timestamp::MAX);
        }
    }
}
