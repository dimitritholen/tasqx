use super::*;
use jiff::Timestamp;

use crate::error::ErrorCode;

/// The next occurrence itself.
fn next_after(rule: &Recur, anchor: Timestamp, now: Timestamp) -> Result<Timestamp, ApiError> {
    moved(anchor, days_to_next(rule, anchor, now)?)
}

fn ts(s: &str) -> Timestamp {
    s.parse().unwrap()
}

#[test]
fn parses_every_forms() {
    assert_eq!(parse_rule("every 3 days").unwrap(), Recur::EveryDays(3));
    assert_eq!(parse_rule("every 2 weeks").unwrap(), Recur::EveryWeeks(2));
    assert_eq!(parse_rule("every 1 months").unwrap(), Recur::EveryMonths(1));
    assert_eq!(parse_rule("every day").unwrap(), Recur::EveryDays(1));
    assert_eq!(parse_rule("every week").unwrap(), Recur::EveryWeeks(1));
    assert_eq!(parse_rule("EVERY 3 DAYS").unwrap(), Recur::EveryDays(3));
    assert_eq!(parse_rule("every 3d").unwrap(), Recur::EveryDays(3));
}

/// The MCP schema's own first example (`tasqx_add_task.recurrence`'s
/// description leads with `"daily"`) must be a value this parser actually
/// accepts (audit #225.1): before this, `parse_rule("daily")` refused with
/// a message naming a *different* vocabulary than the one the schema had
/// just advertised.
#[test]
fn bare_adjectival_spellings_are_every_one_of_the_unit() {
    assert_eq!(parse_rule("daily").unwrap(), Recur::EveryDays(1));
    assert_eq!(parse_rule("weekly").unwrap(), Recur::EveryWeeks(1));
    assert_eq!(parse_rule("monthly").unwrap(), Recur::EveryMonths(1));
    assert_eq!(parse_rule("DAILY").unwrap(), Recur::EveryDays(1));
}

#[test]
fn parses_weekly_and_monthly() {
    assert_eq!(
        parse_rule("weekly on mon,wed,fri").unwrap(),
        Recur::WeeklyOn(vec![Weekday::Monday, Weekday::Wednesday, Weekday::Friday])
    );
    assert_eq!(
        parse_rule("monthly on day 15").unwrap(),
        Recur::MonthlyOnDay(15)
    );
    assert_eq!(
        parse_rule("monthly on the 2nd tuesday").unwrap(),
        Recur::MonthlyNthWeekday(2, Weekday::Tuesday)
    );
    assert_eq!(
        parse_rule("monthly on the last friday").unwrap(),
        Recur::MonthlyNthWeekday(-1, Weekday::Friday)
    );
}

/// `every <weekday>` is `weekly on <weekday>` in other words (D346): the same
/// rule, so it is stored and shown in the one canonical spelling.
#[test]
fn every_weekday_is_weekly_on_that_weekday() {
    for (every, weekly) in [
        ("every monday", "weekly on mon"),
        ("every Mon", "weekly on mon"),
        ("every thurs", "weekly on thu"),
        ("every fri,mon,wednesday", "weekly on mon,wed,fri"),
        ("every mon, wed, mon", "weekly on mon,wed"),
    ] {
        let rule = parse_rule(every).unwrap();
        assert_eq!(rule, parse_rule(weekly).unwrap(), "{every}");
        assert_eq!(rule_to_string(&rule), weekly, "{every}");
    }
    // `mo` stays the month it has always been.
    assert_eq!(parse_rule("every mo").unwrap(), Recur::EveryMonths(1));
}

#[test]
fn rejects_what_every_weekday_does_not_say() {
    for rule in [
        "every",
        "every ,",
        "every blursday",
        "every 2 mondays",
        "every 2 monday",
        "every mondays",
        "every mon,day",
        "every mon wed",
        "every 2nd tuesday",
    ] {
        assert!(parse_rule(rule).is_err(), "{rule}");
    }
}

#[test]
fn rejects_bad_rules() {
    assert!(parse_rule("").is_err());
    assert!(parse_rule("every 0 days").is_err());
    assert!(parse_rule("every 3 fortnights").is_err());
    assert!(parse_rule("weekly on blursday").is_err());
    assert!(parse_rule("monthly on day 40").is_err());
    assert!(parse_rule("hourly").is_err());
}

#[test]
fn every_n_days_advances_one_step_on_time() {
    // anchor Jul 1, now Jul 1 (on-time completion) -> Jul 4.
    let r = Recur::EveryDays(3);
    let next = next_after(&r, ts("2026-07-01T09:00:00Z"), ts("2026-07-01T09:00:00Z")).unwrap();
    assert_eq!(next.to_string(), "2026-07-04T09:00:00Z");
}

#[test]
fn missed_occurrences_collapse_to_one() {
    // anchor Jul 1, now Jul 20 (machine was off). Sequence 1,4,7,10,13,16,19,22
    // -> first slot strictly after Jul 20 is Jul 22. Exactly one instance.
    let r = Recur::EveryDays(3);
    let next = next_after(&r, ts("2026-07-01T09:00:00Z"), ts("2026-07-20T12:00:00Z")).unwrap();
    assert_eq!(next.to_string(), "2026-07-22T09:00:00Z");
}

#[test]
fn weekly_on_days_picks_right_next_day() {
    // anchor is Mon 2026-07-13 (weekly on mon,wed,fri), on-time -> Wed 15th.
    let r = parse_rule("weekly on mon,wed,fri").unwrap();
    let next = next_after(&r, ts("2026-07-13T08:00:00Z"), ts("2026-07-13T08:00:00Z")).unwrap();
    assert_eq!(next.to_string(), "2026-07-15T08:00:00Z");
    // From Fri 17th -> Mon 20th.
    let next = next_after(&r, ts("2026-07-17T08:00:00Z"), ts("2026-07-17T08:00:00Z")).unwrap();
    assert_eq!(next.to_string(), "2026-07-20T08:00:00Z");
}

#[test]
fn monthly_on_day_advances() {
    let r = Recur::MonthlyOnDay(15);
    let next = next_after(&r, ts("2026-07-15T09:00:00Z"), ts("2026-07-15T09:00:00Z")).unwrap();
    assert_eq!(next.to_string(), "2026-08-15T09:00:00Z");
    // Day clamps to month length: Jan 31 monthly-on-day-31 -> Feb 28.
    let r = Recur::MonthlyOnDay(31);
    let next = next_after(&r, ts("2026-01-31T09:00:00Z"), ts("2026-01-31T09:00:00Z")).unwrap();
    assert_eq!(next.to_string(), "2026-02-28T09:00:00Z");
}

#[test]
fn monthly_nth_weekday_advances() {
    // 2nd Tuesday. Anchor 2026-07-14 (2nd Tue of Jul) -> 2026-08-11.
    let r = Recur::MonthlyNthWeekday(2, Weekday::Tuesday);
    let next = next_after(&r, ts("2026-07-14T09:00:00Z"), ts("2026-07-14T09:00:00Z")).unwrap();
    assert_eq!(next.to_string(), "2026-08-11T09:00:00Z");
}

#[test]
fn monthly_5th_weekday_skips_months_without_one() {
    // "monthly on the 5th friday". Anchor is the 5th Friday of Jan 2027
    // (2027-01-29). Feb and Mar 2027 have only four Fridays and are stepped
    // over; Apr 2027 has five (2, 9, 16, 23, 30), so this lands on
    // 2027-04-30. It must NOT error: "no 5th Friday this month" is a month
    // to skip, not a broken rule.
    let r = Recur::MonthlyNthWeekday(5, Weekday::Friday);
    let next = next_after(&r, ts("2027-01-29T09:00:00Z"), ts("2027-01-29T09:00:00Z")).unwrap();
    assert_eq!(next.to_string(), "2027-04-30T09:00:00Z");
    // And it is genuinely a Friday.
    let wd = next.to_zoned(jiff::tz::TimeZone::UTC).date().weekday();
    assert_eq!(wd, Weekday::Friday);
}

#[test]
fn every_months_drifts_after_short_month_clamp() {
    // Pinned decision: interval `every month` drifts to the 28th once clamped
    // and does not recover (contrast monthly_on_day_advances' day-31 case).
    let r = Recur::EveryMonths(1);
    // Jan 31 -> Feb 28 (clamped).
    let feb = next_after(&r, ts("2027-01-31T09:00:00Z"), ts("2027-01-31T09:00:00Z")).unwrap();
    assert_eq!(feb.to_string(), "2027-02-28T09:00:00Z");
    // Feb 28 -> Mar 28 (stays on the 28th; does NOT jump back to the 31st).
    let mar = next_after(&r, feb, feb).unwrap();
    assert_eq!(mar.to_string(), "2027-03-28T09:00:00Z");
}

#[test]
fn out_of_range_interval_errors_instead_of_panicking() {
    // The load-bearing half of the fix. jiff's *plain* `days`/`weeks`/
    // `months` span builders panic above ±7,304,484 / ±1,043,497 / ±239,976
    // (0.2.32), and the panic fires at completion time — long after the rule
    // was durably stored — so every later `tasqx done` aborted the process.
    // `store.import` and older builds can still hand us such a rule, so this
    // must hold independently of any parse-time bound.
    for r in [
        Recur::EveryDays(100_000_000),
        Recur::EveryWeeks(2_000_000),
        Recur::EveryMonths(500_000),
    ] {
        let e = next_after(&r, ts("2026-07-01T09:00:00Z"), ts("2026-07-01T09:00:00Z"))
            .expect_err("an unapplicable interval must be an error, not a panic");
        assert_eq!(e.code, ErrorCode::BadRequest, "{r:?} -> {}", e.message);
    }
}

#[test]
fn rejects_out_of_range_intervals_at_parse_time() {
    // Parse-don't-validate: the count is bounded where the rule is built, so
    // an absurd interval can never reach the store in the first place.
    assert!(parse_rule("every 100000000 days").is_err());
    assert!(parse_rule("every 2000000 weeks").is_err());
    assert!(parse_rule("every 500000 months").is_err());
    // ...and the bound is jiff's, not a tighter invented one: 7,000,000 days
    // is a silly rule but jiff can hold it, so parsing still accepts it.
    assert_eq!(
        parse_rule("every 7000000 days").unwrap(),
        Recur::EveryDays(7_000_000)
    );
}

#[test]
fn glued_short_form_shares_the_interval_bounds() {
    // `every 3d` is parsed by a second branch that binds its *own* count
    // from `split_glued`. It used to sit below the `n < 1` guard, so it was
    // the one way to store both a zero interval and a panic-inducing one.
    assert!(parse_rule("every 0d").is_err());
    assert!(parse_rule("every 100000000d").is_err());
    assert!(parse_rule("every 2000000w").is_err());
    assert!(parse_rule("every 500000mo").is_err());
    // The sane glued forms keep working.
    assert_eq!(parse_rule("every 3d").unwrap(), Recur::EveryDays(3));
    assert_eq!(parse_rule("every 2wk").unwrap(), Recur::EveryWeeks(2));
    assert_eq!(parse_rule("every 6mo").unwrap(), Recur::EveryMonths(6));
}

#[test]
fn round_trips_through_string() {
    for s in [
        "every 3 days",
        "every week",
        "weekly on mon,wed,fri",
        "monthly on day 15",
        "monthly on the 2nd tuesday",
        "monthly on the last friday",
    ] {
        let r = parse_rule(s).unwrap();
        let round = parse_rule(&rule_to_string(&r)).unwrap();
        assert_eq!(r, round, "round-trip failed for {s}");
    }
}

/// Unsorted and repeated days come out Monday-first and unique; the sort
/// and dedup in `parse_rule` are the only thing that makes it so.
#[test]
fn weekly_on_sorts_and_dedups_days() {
    assert_eq!(
        parse_rule("weekly on fri,mon,mon").unwrap(),
        Recur::WeeklyOn(vec![Weekday::Monday, Weekday::Friday])
    );
    // The long weekday spellings collapse onto one day too.
    assert_eq!(
        parse_rule("weekly on thurs,tues,thur,thu").unwrap(),
        Recur::WeeklyOn(vec![Weekday::Tuesday, Weekday::Thursday])
    );
}

#[test]
fn bare_numeral_ordinals() {
    for n in 1..=5i8 {
        assert_eq!(
            parse_rule(&format!("monthly on the {n} tuesday")).unwrap(),
            Recur::MonthlyNthWeekday(n, Weekday::Tuesday)
        );
    }
}

#[test]
fn monthly_last_weekday_advances() {
    let r = Recur::MonthlyNthWeekday(-1, Weekday::Friday);
    // Last Fri of Jul 2026 (31st) -> last Fri of Aug 2026 (28th; the 31st is a Monday).
    let next = next_after(&r, ts("2026-07-31T09:00:00Z"), ts("2026-07-31T09:00:00Z")).unwrap();
    assert_eq!(next.to_string(), "2026-08-28T09:00:00Z");
    // Into leap February: 29 Feb 2028 is a Tuesday, so the last Friday is the 25th.
    let next = next_after(&r, ts("2028-01-28T09:00:00Z"), ts("2028-01-28T09:00:00Z")).unwrap();
    assert_eq!(next.to_string(), "2028-02-25T09:00:00Z");
}

#[test]
fn leap_day_clamps_and_recovers() {
    // Day 29 lands on the 29th in a leap February, the 28th otherwise.
    let r = Recur::MonthlyOnDay(29);
    let leap = next_after(&r, ts("2028-01-29T09:00:00Z"), ts("2028-01-29T09:00:00Z")).unwrap();
    assert_eq!(leap.to_string(), "2028-02-29T09:00:00Z");
    let plain = next_after(&r, ts("2027-01-29T09:00:00Z"), ts("2027-01-29T09:00:00Z")).unwrap();
    assert_eq!(plain.to_string(), "2027-02-28T09:00:00Z");
    // A year on from a leap day is the 28th of the next February.
    let r = Recur::EveryMonths(12);
    let next = next_after(&r, ts("2028-02-29T09:00:00Z"), ts("2028-02-29T09:00:00Z")).unwrap();
    assert_eq!(next.to_string(), "2029-02-28T09:00:00Z");
}

#[test]
fn monthly_on_day_31_recovers_after_short_month() {
    // Unlike `every month`, day-31 clamps to Feb 28 and then returns to the 31st.
    let r = Recur::MonthlyOnDay(31);
    let feb = next_after(&r, ts("2027-01-31T09:00:00Z"), ts("2027-01-31T09:00:00Z")).unwrap();
    assert_eq!(feb.to_string(), "2027-02-28T09:00:00Z");
    let mar = next_after(&r, feb, feb).unwrap();
    assert_eq!(mar.to_string(), "2027-03-31T09:00:00Z");
}
