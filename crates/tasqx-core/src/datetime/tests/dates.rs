//! The days an expression names, and the ones it refuses.

use super::*;

/// `--due -1d` has to mean "yesterday", not "unparseable". The short-offset
/// token was digits-only, so a signed offset fell through to the ISO-date
/// branch and errored — while `remind` happily took `-1h`.
#[test]
fn signed_short_offsets() {
    assert_eq!(p("-1d"), "2026-07-14T00:00:00Z");
    assert_eq!(p("+3d"), "2026-07-18T00:00:00Z");
    assert_eq!(p("3d"), "2026-07-18T00:00:00Z");
    assert_eq!(p("-2w"), "2026-07-01T00:00:00Z");
    assert_eq!(p("-1mo"), "2026-06-15T00:00:00Z");
    // A trailing clock still applies to a signed offset.
    assert_eq!(p("-1d 9am"), "2026-07-14T09:00:00Z");
    // A bare sign is still a bad request, not a panic.
    assert!(parse_when("-", now()).is_err());
    assert!(parse_when("-d", now()).is_err());
}

/// A date past the end of the representable range was refused with `jiff`'s
/// own words: "converting datetime with time zone offset `+00` to timestamp
/// overflowed: parameter 'Unix timestamp seconds' is not in the required
/// range of -377705023201..=253402207200". That names neither the value the
/// user typed nor anything they could type instead — it is a library's
/// internals reaching a terminal, and every other rejection in this tool
/// names the offending value and the way out.
///
/// All three absolute branches are checked because all three reach `finish`
/// by different routes — a bare ISO date, a naive datetime with `T`, and the
/// space-separated spelling of the same — so a fix wired into one of them
/// leaves the other two leaking.
#[test]
fn a_date_past_the_representable_range_is_refused_in_this_tools_words() {
    for raw in [
        "9999-12-31",
        "9999-12-31T23:59",
        "9999-12-31 23:00",
        "9999-12-31T22:00:01",
    ] {
        let err = parse_when(raw, now()).expect_err("must be refused");
        let msg = err.message;
        assert!(msg.contains(raw), "the offending value is not named: {msg}");
        for leak in [
            "Unix timestamp",
            "parameter",
            "overflowed",
            "time zone offset",
            "-377705023201",
        ] {
            assert!(
                !msg.contains(leak),
                "jiff internals leaked ({leak:?}): {msg}"
            );
        }
        // The way out: a bound the user can aim below, in the same spelling
        // they typed. `9999` alone would be ambiguous, so the assertion is on
        // the full instant.
        assert!(
            msg.contains("9999-12-30"),
            "the last usable instant is not named: {msg}"
        );
    }
    // The near side of the same boundary still WORKS — a guard that only
    // proved the refusal would be satisfied by refusing every date.
    assert_eq!(p("9999-12-30"), "9999-12-30T00:00:00Z");
    assert_eq!(p("9999-12-30 22:00"), "9999-12-30T22:00:00Z");
}

#[test]
fn absolute_forms() {
    assert_eq!(p("2026-07-20"), "2026-07-20T00:00:00Z");
    assert_eq!(p("2026-07-20T17:00"), "2026-07-20T17:00:00Z");
    assert_eq!(p("2026-07-20 17:00"), "2026-07-20T17:00:00Z");
    assert_eq!(p("2026-07-20T17:00:00"), "2026-07-20T17:00:00Z");
    // Full RFC3339 with offset is normalized to the same instant in UTC.
    assert_eq!(p("2026-07-20T19:00:00+02:00"), "2026-07-20T17:00:00Z");
}

#[test]
fn relative_words() {
    // `today` is a period-end keyword (see below): it resolves to the last
    // second of the day, not its first. `tomorrow`/`yesterday` are literal
    // day references and keep midnight.
    assert_eq!(p("today"), "2026-07-15T23:59:59Z");
    assert_eq!(p("tomorrow"), "2026-07-16T00:00:00Z");
    assert_eq!(p("yesterday"), "2026-07-14T00:00:00Z");
    assert_eq!(p("TOMORROW"), "2026-07-16T00:00:00Z"); // case-insensitive
}

/// `due:today` typed at noon must not already be overdue (audit #231.1):
/// the old start-of-day anchor made the most-typed form of the most-typed
/// field wrong for up to 24 hours. Same for `eod`/`eow`/`eom`/`eoy` — a
/// deadline names the whole period, not the instant it begins. An explicit
/// trailing time still wins over the period-end default.
#[test]
fn period_end_keywords_resolve_to_end_of_period() {
    // now is Wed 2026-07-15T12:00:00Z.
    assert_eq!(p("today"), "2026-07-15T23:59:59Z");
    assert_eq!(p("eod"), "2026-07-15T23:59:59Z");
    assert_eq!(p("end of day"), "2026-07-15T23:59:59Z");
    assert_eq!(p("eow"), "2026-07-19T23:59:59Z");
    assert_eq!(p("end of week"), "2026-07-19T23:59:59Z");
    assert_eq!(p("eom"), "2026-07-31T23:59:59Z");
    assert_eq!(p("end of month"), "2026-07-31T23:59:59Z");
    assert_eq!(p("eoy"), "2026-12-31T23:59:59Z");
    assert_eq!(p("end of year"), "2026-12-31T23:59:59Z");
    assert_eq!(p("EOM"), "2026-07-31T23:59:59Z"); // case-insensitive
                                                  // An explicit trailing time overrides the period-end default.
    assert_eq!(p("today 9am"), "2026-07-15T09:00:00Z");
    assert_eq!(p("eom 17:00"), "2026-07-31T17:00:00Z");
}

#[test]
fn weekdays_pick_next_occurrence() {
    // now is Wednesday 2026-07-15.
    assert_eq!(p("friday"), "2026-07-17T00:00:00Z"); // +2
    assert_eq!(p("monday"), "2026-07-20T00:00:00Z"); // +5
    assert_eq!(p("wed"), "2026-07-22T00:00:00Z"); // same weekday -> +7
    assert_eq!(p("friday 17:00"), "2026-07-17T17:00:00Z");
}

/// D214 (supersedes the #137 refusal): `next <weekday>` is that weekday in the
/// following ISO week, so it is never the bare weekday (#137's silent
/// alias); `this`/`last` stay refused. `now()` is Wednesday 2026-07-15.
#[test]
fn next_weekday_is_the_following_calendar_week() {
    assert_eq!(p("next monday"), "2026-07-20T00:00:00Z");
    assert_eq!(p("next friday"), "2026-07-24T00:00:00Z");
    assert_eq!(p("next wed"), "2026-07-22T00:00:00Z");
    assert_eq!(p("next sunday"), "2026-07-26T00:00:00Z");
    assert_eq!(p("next week"), "2026-07-20T00:00:00Z");
    assert_eq!(p("next friday 17:00"), "2026-07-24T17:00:00Z");
    for bad in ["this friday", "last friday", "next banana"] {
        assert!(parse_when(bad, now()).is_err(), "{bad:?} must be refused");
    }
}

#[test]
fn offsets() {
    assert_eq!(p("in 3 days"), "2026-07-18T00:00:00Z"); // date offset, default midnight
    assert_eq!(p("3d"), "2026-07-18T00:00:00Z");
    assert_eq!(p("2w"), "2026-07-29T00:00:00Z");
    assert_eq!(p("1mo"), "2026-08-15T00:00:00Z");
    assert_eq!(p("in 2 weeks"), "2026-07-29T00:00:00Z");
    assert_eq!(p("in 1 month"), "2026-08-15T00:00:00Z");
}

#[test]
fn end_of_month_and_week() {
    // These land on the calendar day covered by `period_end_keywords_…`
    // above (which pins the 23:59:59 time); this test just re-confirms the
    // *date* math (correct day of month / correct Sunday).
    assert_eq!(p("eom")[..10], *"2026-07-31");
    assert_eq!(p("end of month")[..10], *"2026-07-31");
    // 2026-07-15 is Wed; ISO end of week (Sunday) is 2026-07-19.
    assert_eq!(p("eow")[..10], *"2026-07-19");
}

#[test]
fn bad_input_is_an_error() {
    assert!(parse_when("not a date", now()).is_err());
    assert!(parse_when("", now()).is_err());
    assert!(parse_when("bluesday", now()).is_err());
}

/// The hint on a refused date used to read as a general "in N <unit>"
/// grammar ("try e.g. ... \"in 3 days\" ...") while only day-scale units
/// actually parse — `"in 1 hour"` and `"this week"` are refused by the same
/// grammar `"in 3 days"` is offered as an example of, which reads as a bug
/// rather than a documented boundary (audit #231.3). The hint must say so.
#[test]
fn unparseable_hint_names_the_unit_boundary() {
    for bad in ["in 1 hour", "in 2 hours", "this week"] {
        let err = parse_when(bad, now()).expect_err("must be refused");
        assert!(
            err.message.contains("day/week/month/year"),
            "hint does not name the unit boundary: {}",
            err.message
        );
    }
}

/// `--due "at 6pm"` is what a human types, and it errored with "could not
/// parse date" while the *time* had been understood perfectly — the leading
/// preposition was the only thing left over, and no `resolve_date` arm
/// matches a bare `["at"]`. "Forgiving by default" (§5) has to cover the
/// filler words that carry no meaning: they are noise, not input.
#[test]
fn leading_filler_words_are_ignored() {
    // now is Wed 2026-07-15T12:00Z; 18:00 is still ahead -> today.
    assert_eq!(p("at 6pm"), "2026-07-15T18:00:00Z");
    assert_eq!(p("@ 6pm"), "2026-07-15T18:00:00Z");
    assert_eq!(p("on friday"), "2026-07-17T00:00:00Z");
    assert_eq!(p("by monday 5pm"), "2026-07-20T17:00:00Z");
    assert_eq!(p("on 2026-07-20"), "2026-07-20T00:00:00Z");
    // Stacked fillers still reduce to the same date.
    assert_eq!(p("by on friday"), "2026-07-17T00:00:00Z");
    // The bare-time roll-forward still applies behind a filler.
    assert_eq!(p("at 9am"), "2026-07-16T09:00:00Z");
}

/// The forgiveness is deliberately LEADING-only. A filler in the middle, a
/// filler with junk after it, or a filler alone must stay a clean error —
/// otherwise `at fridya` (a typo) silently becomes a date the user never
/// meant, and a wrong due date you don't see beats an error you do.
#[test]
fn filler_stripping_does_not_swallow_junk() {
    for bad in [
        "at",
        "on",
        "by",
        "@",
        "at fridya",
        "on someday",
        "friday at bogus",
    ] {
        assert!(
            parse_when(bad, now()).is_err(),
            "{bad:?} must stay an error"
        );
    }
}

/// An absurd unit count is a `bad_request`, NOT a panic. jiff's `Span::days`
/// (and friends) abort on an out-of-range count, so these inputs used to take
/// the whole process down — `tasqx add "x" due:99999999d` exited 101 with a
/// jiff backtrace. Every reachable spelling is covered: the glued short form
/// and the `in N <unit>` form, across all four calendar units.
#[test]
fn an_absurd_unit_count_is_rejected_rather_than_panicking() {
    for bad in [
        "99999999d",
        "999999999w",
        "99999999mo",
        "99999999y",
        "in 99999999 days",
        "in 999999999999 weeks",
        "in 99999999 months",
        "in 99999999 years",
    ] {
        assert!(
            parse_when(bad, now()).is_err(),
            "{bad:?} must be a clean error"
        );
    }
}

/// The boundary still parses: the guard rejects out-of-range counts without
/// narrowing the range of inputs that legitimately worked before.
#[test]
fn a_large_but_in_range_offset_still_parses() {
    assert_eq!(parse_when("3650d", now()).unwrap(), "2036-07-12T00:00:00Z");
}

/// On a Sunday `eow` is today (as `eom`/`eoy` are on their last day), not
/// the Sunday a week on.
#[test]
fn eow_on_a_sunday_is_today() {
    let sunday: Timestamp = "2026-07-19T09:00:00Z".parse().unwrap();
    assert_eq!(parse_when("eow", sunday).unwrap(), "2026-07-19T23:59:59Z");
    let monday: Timestamp = "2026-07-20T09:00:00Z".parse().unwrap();
    assert_eq!(parse_when("eow", monday).unwrap(), "2026-07-26T23:59:59Z");
}
