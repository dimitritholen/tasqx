//! A clock time typed with no offset of its own is UTC, whatever zone the
//! machine is in (D132), and a day is the machine's own (D377).
//!
//! This is its own test binary because it sets `TZ` for the whole process: the
//! zone is process state, and the only honest way to prove what is read in it is
//! to run under a zone that is not UTC. `JST-9` is a POSIX
//! zone string (UTC+9), so it needs no tz database on any CI platform. Every
//! test here sets the same value before touching a date, so parallel tests in
//! this binary cannot disagree about it.

use tasqx_scratch as _;

use jiff::Timestamp;
use serde_json::json;
use tasqx_core::datetime::parse_when;
use tasqx_core::test_support::{parse_remind, Remind, ReminderScheduler};
use tasqx_core::Engine;

fn in_tokyo() {
    // SAFETY (`set_var` is `unsafe` from edition 2024): every test in this
    // binary writes this same value, and jiff reads `TZ` through `std::env`,
    // which takes the same lock, so no reader can see a torn or other value.
    unsafe { std::env::set_var("TZ", "JST-9") };
}

/// Wednesday, 2026-07-15T12:00:00Z — 21:00 in the zone above.
fn now() -> Timestamp {
    "2026-07-15T12:00:00Z".parse().unwrap()
}

/// Every spelling that carries a clock and no offset reads that clock as UTC.
/// Before D132 each of these came back nine hours early under this zone
/// (`2026-07-20T08:00:00Z` for `2026-07-20T17:00`).
#[test]
fn a_clock_time_with_no_offset_is_utc_under_a_non_utc_zone() {
    in_tokyo();
    for (typed, want) in [
        ("2026-07-20T17:00", "2026-07-20T17:00:00Z"),
        ("2026-07-20 17:00", "2026-07-20T17:00:00Z"),
        ("2026-07-20T17:00:30", "2026-07-20T17:00:30Z"),
        ("monday 17:00", "2026-07-20T17:00:00Z"),
        ("tomorrow 9am", "2026-07-16T09:00:00Z"),
        ("today 23:00", "2026-07-15T23:00:00Z"),
        // A bare time is today's UTC day, and rolls on UTC's clock: 13:00 UTC
        // is still ahead of 12:00 UTC, though 13:00 in Tokyo has passed.
        ("13:00", "2026-07-15T13:00:00Z"),
        ("at 11am", "2026-07-16T11:00:00Z"),
    ] {
        assert_eq!(
            parse_when(typed, now()).unwrap(),
            want,
            "{typed:?} was read in the machine's zone"
        );
    }
}

/// An explicit offset keeps its meaning, and a bare date and `now` are
/// unaffected — the ruling moves only the naive clock.
#[test]
fn an_explicit_offset_a_bare_date_and_now_keep_their_meaning() {
    in_tokyo();
    assert_eq!(
        parse_when("2026-07-20T17:00:00+02:00", now()).unwrap(),
        "2026-07-20T15:00:00Z"
    );
    assert_eq!(
        parse_when("2026-07-20T17:00:00Z", now()).unwrap(),
        "2026-07-20T17:00:00Z"
    );
    assert_eq!(
        parse_when("2026-07-20", now()).unwrap(),
        "2026-07-20T00:00:00Z"
    );
    assert_eq!(parse_when("now", now()).unwrap(), now().to_string());
}

/// `remind:` is a second entry point into the same grammar.
#[test]
fn an_absolute_reminder_clock_is_utc_under_a_non_utc_zone() {
    in_tokyo();
    assert_eq!(
        parse_remind("2026-07-20T17:00", now()).unwrap(),
        Remind::At("2026-07-20T17:00:00Z".into())
    );
    assert_eq!(
        parse_remind("friday 9am", now()).unwrap(),
        Remind::At("2026-07-17T09:00:00Z".into())
    );
}

/// The JSON API path — what MCP and every client send — resolves the same way.
#[test]
fn the_json_api_stores_a_naive_clock_as_utc_under_a_non_utc_zone() {
    in_tokyo();
    let e = Engine::open_in_memory().expect("open in-memory store");
    let added = e
        .task_add(&json!({
            "title": "C",
            "due": "2026-09-13T09:00",
            "scheduled": "2026-09-12 08:30",
            "wait": "2026-09-11T07:00",
            "remind": "2026-09-13T08:00",
        }))
        .unwrap();
    let got = e
        .task_get(&json!({ "ref": added["short_id"].clone() }))
        .unwrap();
    assert_eq!(got["due"], "2026-09-13T09:00:00Z", "{got}");
    assert_eq!(got["scheduled"], "2026-09-12T08:30:00Z", "{got}");
    assert_eq!(got["wait"], "2026-09-11T07:00:00Z", "{got}");
    assert_eq!(got["remind"], "2026-09-13T08:00:00Z", "{got}");

    let modified = e
        .task_modify(
            &json!({ "ref": added["short_id"].clone(), "set": { "due": "2026-09-14T10:15" } }),
        )
        .unwrap();
    let got = e
        .task_get(&json!({ "ref": added["short_id"].clone() }))
        .unwrap();
    assert_eq!(got["due"], "2026-09-14T10:15:00Z", "{modified}");
}

/// 00:30 on the 16th in Tokyo, while UTC still has the 15th.
#[test]
fn a_day_word_counts_from_the_local_date() {
    in_tokyo();
    let now: Timestamp = "2026-07-15T15:30:00Z".parse().unwrap();
    for (typed, want) in [
        ("today", "2026-07-16T23:59:59Z"),
        ("tomorrow", "2026-07-17T00:00:00Z"),
        ("thursday", "2026-07-23T00:00:00Z"),
        ("in 3 days", "2026-07-19T00:00:00Z"),
        ("tomorrow 09:00", "2026-07-17T09:00:00Z"),
        ("09:00", "2026-07-16T09:00:00Z"),
    ] {
        assert_eq!(parse_when(typed, now).unwrap(), want, "{typed:?}");
    }
}

/// A reminder on a day goes off with the local day, and is remembered by the
/// instant in the store: a computer that moves to another zone, or an upgrade
/// from the UTC day, does not send it again.
#[test]
fn a_reminder_on_a_day_ripens_locally_and_keeps_its_key() {
    in_tokyo();
    let e = Engine::open_in_memory().expect("open in-memory store");
    let next = |e: &Engine| ReminderScheduler::rebuild(e).unwrap().peek_at();
    let at = |s: &str| Some(s.parse::<Timestamp>().unwrap());
    for (due, remind, ripe, key) in [
        (
            "2099-09-13",
            "-1h",
            "2099-09-12T14:00:00Z",
            "2099-09-12T23:00:00Z",
        ),
        (
            "2099-09-13T09:00",
            "-1h",
            "2099-09-13T08:00:00Z",
            "2099-09-13T08:00:00Z",
        ),
        (
            "2099-09-20",
            "2099-09-14",
            "2099-09-13T15:00:00Z",
            "2099-09-14T00:00:00Z",
        ),
    ] {
        let task = e
            .task_add(&json!({ "title": "R", "due": due, "remind": remind }))
            .unwrap();
        assert_eq!(next(&e), at(ripe), "{due} {remind}");
        let fire = json!({ "ref": task["short_id"].clone(), "at": key });
        let fired = tasqx_core::dispatch(&e, "reminder.fire", &fire).unwrap();
        assert_eq!(fired["fired"], true, "{fired}");
        assert_eq!(next(&e), None, "{due} {remind} goes off once");
    }
}

/// `since`, `until` and `from` are compared with stamps, so a day begins at the
/// local midnight, and an instant stays the instant. As an end, a word for the
/// last of a period holds that day whole.
#[test]
fn a_bound_on_stamps_begins_at_the_local_midnight() {
    use tasqx_core::datetime::{parse_moment, Side};
    in_tokyo();
    let midnight = "2026-07-14T15:00:00Z";
    for (typed, start, end) in [
        ("2026-07-15", midnight, midnight),
        ("today", midnight, "2026-07-15T15:00:00Z"),
        ("On Today", midnight, "2026-07-15T15:00:00Z"),
        ("eom", "2026-07-31T14:59:59Z", "2026-07-31T15:00:00Z"),
        (
            "2026-07-15T00:00:00Z",
            "2026-07-15T00:00:00Z",
            "2026-07-15T00:00:00Z",
        ),
        (
            "2026-07-15T17:00",
            "2026-07-15T17:00:00Z",
            "2026-07-15T17:00:00Z",
        ),
    ] {
        let got = [Side::Start, Side::End].map(|side| parse_moment(typed, now(), side));
        let got = got.map(|at| at.unwrap().to_string());
        assert_eq!(got, [start, end], "{typed:?}");
    }
}
