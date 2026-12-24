//! A typed clock in a zone that is not UTC, and on the days the clock changes (D382).

use super::*;
use crate::datetime::local_day::pinned;

/// The Netherlands: an hour forward on the 29th of March 2026 at 02:00, an hour
/// back on the 25th of October at 03:00.
const AMSTERDAM: &str = "CET-1CEST,M3.5.0,M10.5.0/3";

fn at(typed: &str, now: &str) -> String {
    parse_when(typed, now.parse().unwrap()).unwrap()
}

#[test]
fn a_typed_clock_is_the_clock_here_in_four_zones() {
    for (tz, nine, half_past_midnight) in [
        ("UTC0", "2026-12-22T09:00:00Z", "2026-12-22T00:30:00Z"),
        ("CET-1", "2026-12-22T08:00:00Z", "2026-12-21T23:30:00Z"),
        ("EST5", "2026-12-22T14:00:00Z", "2026-12-22T05:30:00Z"),
        ("IST-5:30", "2026-12-22T03:30:00Z", "2026-12-21T19:00:00Z"),
    ] {
        pinned::set(tz);
        // Noon at UTC is the 21st in all four.
        let now = "2026-12-21T12:00:00Z";
        for typed in ["tomorrow 09:00", "2026-12-22 09:00", "2026-12-22T09:00"] {
            assert_eq!(at(typed, now), nine, "{typed} in {tz}");
        }
        assert_eq!(at("tomorrow 12:30am", now), half_past_midnight, "{tz}");
        assert_eq!(at("2026-12-22T09:00:00Z", now), "2026-12-22T09:00:00Z");
        assert_eq!(at("2026-12-22T09:00+02:00", now), "2026-12-22T07:00:00Z");
    }
}

/// Midnight and the last second here are times when somebody types them, and the
/// time that falls on midnight UTC is one as well: 01:00 at UTC+1, 19:00 in New York.
#[test]
fn a_typed_time_is_never_a_whole_day() {
    use crate::datetime::local_day::whole_day;
    for tz in ["UTC0", "CET-1", "EST5", "IST-5:30"] {
        pinned::set(tz);
        for time in ["00:00", "23:59:59", "01:00", "19:00", "18:59:59", "05:30"] {
            for typed in [format!("tomorrow {time}"), format!("2026-12-22T{time}")] {
                let when = at(&typed, "2026-12-21T12:00:00Z").parse().unwrap();
                assert_eq!(whole_day(when), None, "{typed} in {tz}");
            }
        }
        for typed in ["tomorrow", "2026-12-22", "today", "eom"] {
            let when = at(typed, "2026-12-21T12:00:00Z").parse().unwrap();
            assert!(whole_day(when).is_some(), "{typed} in {tz}");
        }
    }
}

/// Such a time bounds a report at the instant itself, without the mark.
#[test]
fn a_bound_on_a_stamp_is_the_instant_typed() {
    pinned::set("EST5");
    let now = "2026-12-21T12:00:00Z".parse().unwrap();
    for side in [Side::Start, Side::End] {
        let bound = parse_moment("2026-12-20 19:00", now, side).unwrap();
        assert_eq!(bound.to_string(), "2026-12-21T00:00:00Z");
    }
}

#[test]
fn a_bare_time_is_the_next_one_on_the_clock_here() {
    pinned::set("CET-1");
    // Half past nine in the evening of the 21st here.
    let now = "2026-12-21T20:30:00Z";
    assert_eq!(at("22:00", now), "2026-12-21T21:00:00Z");
    assert_eq!(at("21:00", now), "2026-12-22T20:00:00Z");
    assert_eq!(at("21:30", now), "2026-12-22T20:30:00Z");
    // Half past midnight of the 22nd here, still the 21st in UTC.
    assert_eq!(at("09:00", "2026-12-21T23:30:00Z"), "2026-12-22T08:00:00Z");
    pinned::set("EST5");
    // Eight in the evening of the 21st here, the 22nd in UTC.
    assert_eq!(at("21:00", "2026-12-22T01:00:00Z"), "2026-12-22T02:00:00Z");
}

/// 02:30 is not on the clock on the 29th of March: it is read as half an hour
/// after the change, which is where a clock that nobody moved would be.
#[test]
fn a_time_the_clock_skips_is_as_long_after_the_change() {
    pinned::set(AMSTERDAM);
    let day_before = "2026-03-28T12:00:00Z";
    assert_eq!(at("2026-03-29 02:30", day_before), "2026-03-29T01:30:00Z");
    assert_eq!(at("2026-03-29 03:30", day_before), "2026-03-29T01:30:00Z");
    // Just before the change, 02:30 is still to come today.
    assert_eq!(at("02:30", "2026-03-29T00:59:00Z"), "2026-03-29T01:30:00Z");
    // At 03:10 it has been passed over, so it is tomorrow's.
    assert_eq!(at("02:30", "2026-03-29T01:10:00Z"), "2026-03-30T00:30:00Z");
    assert_eq!(at("09:00", day_before), "2026-03-29T07:00:00Z");
}

/// 02:30 comes twice on the 25th of October. A day and a time is the first, and a
/// bare time is the next one there is.
#[test]
fn a_time_that_comes_twice_is_the_first_still_to_come() {
    pinned::set(AMSTERDAM);
    let first = "2026-10-25T00:30:00Z";
    let second = "2026-10-25T01:30:00Z";
    assert_eq!(at("2026-10-25 02:30", "2026-10-24T12:00:00Z"), first);
    assert_eq!(at("02:30", "2026-10-24T23:00:00Z"), first);
    assert_eq!(at("02:30", "2026-10-25T00:40:00Z"), second);
    // 02:10 for the second time.
    assert_eq!(at("02:30", "2026-10-25T01:10:00Z"), second);
    assert_eq!(at("02:30", "2026-10-25T01:40:00Z"), "2026-10-26T01:30:00Z");
}
