//! Clock times and instants: what they anchor to and when they roll over.

use super::*;

#[test]
fn bare_time_rolls_to_tomorrow_when_past() {
    // now is 12:00Z. 09:00 already passed -> tomorrow.
    assert_eq!(p("9am"), "2026-07-16T09:00:00Z");
    // 17:00 is still ahead -> today.
    assert_eq!(p("17:00"), "2026-07-15T17:00:00Z");
}

/// #144: `now` is a full INSTANT, not a calendar day — unlike every other
/// keyword in this grammar, which all answer in day-or-better granularity.
/// It used to alias `today` (midnight), so `due.before:now` — the filter
/// DSL's only overdue query — could never see a task due earlier the same
/// day, and a task due at exactly midnight fell outside both halves of a
/// before/after partition on it.
#[test]
fn now_resolves_to_the_exact_instant() {
    assert_eq!(p("now"), now().to_string());
    assert_eq!(p("NOW"), now().to_string()); // case-insensitive
                                             // A sub-second anchor round-trips exactly — proof this is the real
                                             // instant, not a truncated or reconstructed one.
    let precise: Timestamp = "2026-07-15T10:42:57.123456789Z".parse().unwrap();
    assert_eq!(parse_when("now", precise).unwrap(), precise.to_string());
    // `today` keeps meaning midnight — the two are not the same keyword
    // wearing two names.
    assert_ne!(p("now"), p("today"));
}

/// D132: a bare time anchors on UTC's day and rolls on UTC's clock. At
/// 23:00 UTC a 17:00 has passed, so it is 17:00 UTC tomorrow — the answer
/// on every machine, including one already into the next day locally.
#[test]
fn bare_time_anchors_and_rolls_on_utc() {
    let anchor: Timestamp = "2026-07-15T23:00:00Z".parse().unwrap();
    assert_eq!(parse_when("17:00", anchor).unwrap(), "2026-07-16T17:00:00Z");
}

/// A day that opens a window of stamps is where it begins, `today` too; what was typed with a
/// clock, or is an instant, is taken as it stands.
#[test]
fn a_bound_on_a_stamp_reads_a_day_from_the_calendar_and_a_clock_as_typed() {
    for (typed, want) in [
        ("yesterday", "2026-07-14T00:00:00Z"),
        ("today", "2026-07-15T00:00:00Z"),
        ("tomorrow 9am", "2026-07-16T09:00:00Z"),
        ("2026-07-16T00:00:00+02:00", "2026-07-15T22:00:00Z"),
        ("now", "2026-07-15T12:00:00Z"),
    ] {
        assert_eq!(
            parse_moment(typed, now(), Side::Start).unwrap().to_string(),
            want,
            "{typed}"
        );
    }
    assert!(parse_moment("fridya", now(), Side::Start).is_err());
}

/// 12am is midnight and 12pm is noon; collapsing the 12-hour arms to
/// `if pm { h += 12 }` makes 12am noon and 12pm unparseable (#75).
#[test]
fn twelve_hour_clock_boundaries() {
    assert_eq!(p("tomorrow 12am"), "2026-07-16T00:00:00Z");
    assert_eq!(p("tomorrow 12pm"), "2026-07-16T12:00:00Z");
    assert_eq!(p("tomorrow 12:30am"), "2026-07-16T00:30:00Z");
    assert_eq!(p("tomorrow 12:30pm"), "2026-07-16T12:30:00Z");
    assert_eq!(p("tomorrow 1am"), "2026-07-16T01:00:00Z");
    assert_eq!(p("tomorrow 11pm"), "2026-07-16T23:00:00Z");
    assert_eq!(p("tomorrow 9:30am"), "2026-07-16T09:30:00Z");
    // Outside 1..=12 an am/pm suffix is no clock at all.
    assert!(parse_when("tomorrow 13pm", now()).is_err());
    assert!(parse_when("tomorrow 0am", now()).is_err());
}

/// A bare time typed at exactly `now` is not in the future, so it rolls to
/// tomorrow; one second later it is still today. `<=` to `<` flips the first.
#[test]
fn bare_time_at_exactly_now_rolls_to_tomorrow() {
    assert_eq!(p("12:00"), "2026-07-16T12:00:00Z");
    assert_eq!(p("12:00:01"), "2026-07-15T12:00:01Z");
    assert_eq!(p("11:59:59"), "2026-07-16T11:59:59Z");
}
