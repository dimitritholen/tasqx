//! Recurrence rules (DESIGN.md §3, §10, §12-D2).
//!
//! The v1 subset (D2) — *not* full RRULE:
//!  * `every N days|weeks|months` (and the singular `every day`/`every week`/…);
//!  * `weekly on <days>` — e.g. `weekly on mon,wed,fri`;
//!  * `every <days>` — the same rule in other words, e.g. `every monday` (D346);
//!  * `monthly on day <D>` — e.g. `monthly on day 15`;
//!  * `monthly on the <Nth> <weekday>` — e.g. `monthly on the 2nd tuesday`,
//!    `monthly on the last friday`.
//!
//! A recurring task is a **template**: completing an instance spawns the next
//! instance with its date advanced by the rule. Per D2, **missed occurrences
//! collapse to a single catch-up** — [`next_after`] advances at least once and
//! then skips every slot at or before `now`, so a machine that was off for a
//! week yields exactly one future instance, never a backfill storm.
//!
//! Parsing takes an explicit reference only where it needs one (it does not);
//! [`next_after`] takes both the current anchor instant and `now` explicitly, so
//! it is deterministic and unit-testable.
//!
//! **Month-end semantics differ by rule kind, by design:**
//!  * `monthly on day D` re-clamps against the stored target day `D` every step,
//!    so a day-31 rule recovers the 31st in long months (Jan31 → Feb28 → Mar31).
//!  * interval `every N months` advances from the *previous* (possibly clamped)
//!    date via calendar arithmetic, so it drifts once clamped and stays there
//!    (Jan31 → Feb28 → Mar28 → …). This matches "every month, same slot" interval
//!    semantics; pick `monthly on day 31` when you want the month-end to stick.

use jiff::civil::{Date, DateTime, Time, Weekday};
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};

use crate::datetime::{weekday, weekday_abbr, weekday_name};
use crate::error::ApiError;

/// A parsed recurrence rule (the D2 subset).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Recur {
    /// `every N days` (N ≥ 1).
    EveryDays(i64),
    /// `every N weeks`.
    EveryWeeks(i64),
    /// `every N months`.
    EveryMonths(i64),
    /// `weekly on mon,wed,fri` — one or more weekdays, sorted & de-duplicated.
    WeeklyOn(Vec<Weekday>),
    /// `monthly on day D` (1..=31, clamped to the month's length when applied).
    MonthlyOnDay(i8),
    /// `monthly on the Nth weekday` — nth is 1..=5, or -1 for "last".
    MonthlyNthWeekday(i8, Weekday),
}

/// Parse a rule string. Case-insensitive; extra whitespace tolerated. Returns a
/// `bad_request` with a helpful message on anything outside the D2 subset.
pub(crate) fn parse_rule(input: &str) -> Result<Recur, ApiError> {
    let s = input.trim().to_ascii_lowercase();
    if s.is_empty() {
        return Err(ApiError::bad_request("empty recurrence rule"));
    }
    let tokens: Vec<&str> = s.split_whitespace().collect();
    let err = || unrecognized(input);

    match tokens.as_slice() {
        // `daily`/`weekly`/`monthly` — bare adjectival spellings of `every
        // day`/`every week`/`every month`. Added because the MCP schema's own
        // FIRST example was `"daily"`, which this parser refused. Every unit
        // these resolve to was already representable, so this is new INPUT the
        // parser accepts, not new recurrence behaviour.
        ["daily"] => Ok(Recur::EveryDays(1)),
        ["weekly"] => Ok(Recur::EveryWeeks(1)),
        ["monthly"] => Ok(Recur::EveryMonths(1)),
        // `every mon,wed` is another spelling of `weekly on mon,wed` (D346).
        ["every", rest @ ..] => match weekdays(rest) {
            Some(days) => Ok(Recur::WeeklyOn(days)),
            None => parse_interval(rest, err),
        },
        ["weekly", "on", days @ ..] => weekdays(days).map(Recur::WeeklyOn).ok_or_else(err),
        ["monthly", "on", "day", d] => {
            let d: i8 = d.parse().map_err(|_| err())?;
            if !(1..=31).contains(&d) {
                return Err(ApiError::bad_request("monthly day must be 1..=31"));
            }
            Ok(Recur::MonthlyOnDay(d))
        }
        ["monthly", "on", "the", nth, wd] => {
            let n = parse_nth(nth).ok_or_else(err)?;
            let w = weekday(wd).ok_or_else(err)?;
            Ok(Recur::MonthlyNthWeekday(n, w))
        }
        _ => Err(err()),
    }
}

/// The refusal of a rule outside the grammar. Each quoted form is a rule the
/// parser takes, so a reader can copy one (D346).
fn unrecognized(input: &str) -> ApiError {
    ApiError::bad_request(format!(
        "unrecognized recurrence rule: {input:?} (supported: \"daily\", \"weekly\", \
         \"monthly\", \"every 3 days\" (or weeks, months), \"every monday\", \
         \"weekly on mon,wed,fri\", \"monthly on day 15\", \
         \"monthly on the 2nd tuesday\", \"monthly on the last friday\")"
    ))
}

/// The days of `mon,wed,fri`, Monday first and each once. `None` when a part is
/// not a weekday, or when there is none.
fn weekdays(tokens: &[&str]) -> Option<Vec<Weekday>> {
    let mut days = tokens
        .join("")
        .split(',')
        .filter(|part| !part.is_empty())
        .map(weekday)
        .collect::<Option<Vec<_>>>()?;
    days.sort_by_key(|w| w.to_monday_one_offset());
    days.dedup();
    (!days.is_empty()).then_some(days)
}

/// What follows `every` when it counts: `N <unit>`, `<unit>`, or a glued `3d`.
fn parse_interval(rest: &[&str], err: impl Fn() -> ApiError) -> Result<Recur, ApiError> {
    let (n, unit) = match rest {
        // A single token, which may be a glued short form like `every 3d` —
        // that one is taken apart a few lines down.
        [unit] => (1i64, *unit),
        [n, unit] => (n.parse::<i64>().map_err(|_| err())?, *unit),
        _ => return Err(err()),
    };
    // `every 3d` glues the unit onto the count in a single token, and that
    // token carries its **own** count — so resolve the glued form *before* the
    // range check, and run one shared check afterwards. While the check sat
    // above this point the glued branch skipped it entirely: `every 0d` stored
    // a zero interval and `every 100000000d` stored a rule that panicked jiff at
    // completion time (D17).
    let (n, build) = match every_unit(unit) {
        Some(build) => (n, build),
        None => {
            let (gn, gu) = split_glued(unit).ok_or_else(&err)?;
            (gn, every_unit(gu).ok_or_else(&err)?)
        }
    };
    let rule = build(n);
    check_interval(&rule)?;
    Ok(rule)
}

/// Which `every N <unit>` variant a unit token names, or `None` if the token is
/// not a unit at all (it may still be a glued `3d`, which the caller splits).
fn every_unit(unit: &str) -> Option<fn(i64) -> Recur> {
    Some(match unit {
        "d" | "day" | "days" => Recur::EveryDays,
        "w" | "wk" | "week" | "weeks" => Recur::EveryWeeks,
        "mo" | "month" | "months" => Recur::EveryMonths,
        _ => return None,
    })
}

/// Reject an interval count that [`advance_once`] could never apply.
///
/// The lower bound is obvious; the upper bound is the D17 one. jiff's span
/// builders cap each unit at a *different* magnitude (0.2.32: ±7,304,484 days,
/// ±1,043,497 weeks, ±239,976 months) and those caps are free to move on a
/// dependency bump — so the ceiling is **derived** by attempting the very same
/// fallible constructor `advance_once` uses, and the `bad_request` quotes jiff's
/// own message. A literal copied into this file would be a second source of
/// truth that silently rots. Without this, `every 100000000 days` parsed, was
/// durably stored, and then aborted the process on every later `tasqx done`.
fn check_interval(rule: &Recur) -> Result<(), ApiError> {
    let (n, span) = match rule {
        Recur::EveryDays(n) => (*n, Span::new().try_days(*n)),
        Recur::EveryWeeks(n) => (*n, Span::new().try_weeks(*n)),
        Recur::EveryMonths(n) => (*n, Span::new().try_months(*n)),
        // The calendar-search rules carry no free-form count; their own fields
        // are already range-checked where they are parsed.
        _ => return Ok(()),
    };
    if n < 1 {
        return Err(ApiError::bad_request("recurrence interval must be >= 1"));
    }
    span.map_err(|e| ApiError::bad_request(format!("recurrence interval out of range: {e}")))?;
    Ok(())
}

/// Split a glued offset token such as `3d` / `2wk` / `1mo` into (count, unit).
fn split_glued(tok: &str) -> Option<(i64, &str)> {
    let split = tok.find(|c: char| !c.is_ascii_digit())?;
    if split == 0 {
        return None;
    }
    let (num, unit) = tok.split_at(split);
    Some((num.parse().ok()?, unit))
}

/// Canonical, normalized string form (what gets stored & displayed).
pub(crate) fn rule_to_string(r: &Recur) -> String {
    match r {
        Recur::EveryDays(1) => "every day".to_string(),
        Recur::EveryWeeks(1) => "every week".to_string(),
        Recur::EveryMonths(1) => "every month".to_string(),
        Recur::EveryDays(n) => format!("every {n} days"),
        Recur::EveryWeeks(n) => format!("every {n} weeks"),
        Recur::EveryMonths(n) => format!("every {n} months"),
        Recur::WeeklyOn(days) => {
            let names: Vec<&str> = days.iter().map(|w| weekday_abbr(*w)).collect();
            format!("weekly on {}", names.join(","))
        }
        Recur::MonthlyOnDay(d) => format!("monthly on day {d}"),
        Recur::MonthlyNthWeekday(n, w) => {
            let nth = if *n == -1 {
                "last".to_string()
            } else {
                nth_label(*n)
            };
            format!("monthly on the {nth} {}", weekday_name(*w))
        }
    }
}

/// The next occurrence strictly after the current anchor, collapsing any missed
/// slots at or before `now` (D2). `anchor` is the current instance's date; `now`
/// is the reference instant. Time-of-day of the anchor is preserved.
pub(crate) fn next_after(
    rule: &Recur,
    anchor: Timestamp,
    now: Timestamp,
) -> Result<Timestamp, ApiError> {
    let z = anchor.to_zoned(TimeZone::UTC);
    let time = z.time();
    let mut date = z.date();

    // Advance at least once past the current anchor.
    date = advance_once(rule, date)?;
    let mut ts = to_ts(date, time)?;

    // Collapse missed occurrences: skip any slot at or before `now`, a whole day by its start here (D377).
    let mut guard = 0;
    while crate::datetime::local_day::clock_instant(ts) <= now {
        date = advance_once(rule, date)?;
        ts = to_ts(date, time)?;
        guard += 1;
        if guard > 100_000 {
            return Err(ApiError::internal("recurrence advance did not converge"));
        }
    }
    Ok(ts)
}

/// One step of the rule: the next date strictly after `date`.
///
/// The **fallible** `try_days`/`try_weeks`/`try_months` builders are load-bearing
/// here for the same reason they are in `datetime::add_units`: the plain
/// `days`/`weeks`/`months` builders PANIC on an out-of-range count, and this
/// function runs at *completion* time, so an absurd interval aborted the process
/// on `tasqx done` — repeatedly, since the rule was already stored. `parse_rule`
/// now bounds the count, but that is not enough on its own: `store.import`
/// replays rules written by an older or foreign producer, and D17 is explicit
/// that an absurd count is a `bad_request`, never a crash.
fn advance_once(rule: &Recur, date: Date) -> Result<Date, ApiError> {
    let next = match rule {
        Recur::EveryDays(n) => Span::new().try_days(*n).and_then(|s| date.checked_add(s)),
        Recur::EveryWeeks(n) => Span::new().try_weeks(*n).and_then(|s| date.checked_add(s)),
        Recur::EveryMonths(n) => Span::new().try_months(*n).and_then(|s| date.checked_add(s)),
        Recur::WeeklyOn(days) => Ok(next_in_weekdays(date, days)),
        Recur::MonthlyOnDay(d) => Ok(next_month_day(date, *d)),
        Recur::MonthlyNthWeekday(n, w) => next_month_nth_weekday(date, *n, *w),
    };
    next.map_err(|e| ApiError::bad_request(format!("recurrence date overflow: {e}")))
}

/// The soonest date strictly after `date` whose weekday is in `days`.
fn next_in_weekdays(date: Date, days: &[Weekday]) -> Date {
    let cur = date.weekday().to_monday_one_offset() as i64;
    let mut best = 8i64;
    for w in days {
        let tgt = w.to_monday_one_offset() as i64;
        let mut delta = (tgt - cur).rem_euclid(7);
        if delta == 0 {
            delta = 7; // strictly after
        }
        best = best.min(delta);
    }
    // `best` is 1..=7, so this could not panic — but the whole file sticks to
    // the fallible `try_*` builders so that the panicking ones are simply not
    // present to be copied onto a line where the count *is* user-supplied.
    Span::new()
        .try_days(best)
        .and_then(|s| date.checked_add(s))
        .unwrap_or(date)
}

/// Day `d` of the next month strictly after `date` (clamped to month length).
fn next_month_day(date: Date, d: i8) -> Date {
    let next_month = Span::new()
        .try_months(1)
        .and_then(|s| date.checked_add(s))
        .unwrap_or(date);
    clamp_day(next_month, d)
}

/// Set `date`'s day to `d`, clamped to the last day of its month.
fn clamp_day(date: Date, d: i8) -> Date {
    let last = date.last_of_month().day();
    let day = d.min(last).max(1);
    Date::new(date.year(), date.month(), day).unwrap_or(date)
}

/// The nth `weekday` of the first month strictly after `date` that has one.
///
/// `nth` is 1..=5, or -1 for "last". For `nth == 5` many months have no 5th
/// occurrence of a given weekday (≈8 of 12 months); rather than erroring — which
/// would abort the whole completion (D2 says advancement must always yield the
/// next future slot) — we skip forward to the next month that *does* have a 5th
/// occurrence. `nth` in 1..=4 and -1 exist in every month, so the loop returns
/// on the first iteration for them.
fn next_month_nth_weekday(date: Date, n: i8, w: Weekday) -> Result<Date, jiff::Error> {
    let mut month = date.checked_add(Span::new().try_months(1)?)?;
    // A 5th weekday recurs at least a few times a year, so a small bound covers
    // every real case; the guard only prevents an unbounded loop on a surprise.
    for _ in 0..60 {
        if let Ok(d) = month.nth_weekday_of_month(n, w) {
            return Ok(d);
        }
        month = month.checked_add(Span::new().try_months(1)?)?;
    }
    // Unreachable for valid n (checked at parse time); surface the real error.
    month.nth_weekday_of_month(n, w)
}

/// Combine a civil date and time into a UTC timestamp.
fn to_ts(date: Date, time: Time) -> Result<Timestamp, ApiError> {
    Ok(DateTime::from_parts(date, time)
        .to_zoned(TimeZone::UTC)
        .map_err(|e| ApiError::internal(format!("recurrence datetime: {e}")))?
        .timestamp())
}

/// Parse an ordinal: `1st`/`first`..`5th`/`fifth`, or `last`.
fn parse_nth(s: &str) -> Option<i8> {
    Some(match s {
        "1st" | "first" | "1" => 1,
        "2nd" | "second" | "2" => 2,
        "3rd" | "third" | "3" => 3,
        "4th" | "fourth" | "4" => 4,
        "5th" | "fifth" | "5" => 5,
        "last" => -1,
        _ => return None,
    })
}

fn nth_label(n: i8) -> String {
    match n {
        1 => "1st",
        2 => "2nd",
        3 => "3rd",
        4 => "4th",
        5 => "5th",
        _ => "1st",
    }
    .to_string()
}

#[cfg(test)]
mod tests;
