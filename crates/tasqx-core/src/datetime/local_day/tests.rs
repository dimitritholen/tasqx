//! Where a day begins and ends, and which day something is on.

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

/// A time is on the day it is here, and a whole day is its own date everywhere.
#[test]
fn a_deadline_is_on_the_day_its_clock_says_here() {
    let (d20, d21) = (
        jiff::civil::date(2026, 12, 20),
        jiff::civil::date(2026, 12, 21),
    );
    pinned::set("CET-1");
    assert_eq!(deadline_date(at("2026-12-20T23:45:00Z")), d21);
    assert_eq!(deadline_date(at("2026-12-20T17:00:00Z")), d20);
    pinned::set("EST5");
    assert_eq!(deadline_date(at("2026-12-21T00:30:00Z")), d20);
    assert_eq!(deadline_date(at("2026-12-21T00:00:00.001Z")), d20);
    assert_eq!(deadline_date(at("2026-12-21T09:00:00Z")), d21);
    assert_eq!(deadline_date(at("2026-12-21T00:00:00Z")), d21);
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
