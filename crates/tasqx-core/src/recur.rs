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
//! collapse to a single catch-up** — [`days_to_next`] advances at least once and
//! then skips every slot at or before `now`, so a machine that was off for a
//! week yields exactly one future instance, never a backfill storm.
//!
//! Parsing takes an explicit reference only where it needs one (it does not);
//! [`days_to_next`] takes both the current anchor instant and `now` explicitly, so
//! it is deterministic and unit-testable.
//!
//! **Month-end semantics differ by rule kind, by design:**
//!  * `monthly on day D` re-clamps against the stored target day `D` every step,
//!    so a day-31 rule recovers the 31st in long months (Jan31 → Feb28 → Mar31).
//!  * interval `every N months` advances from the *previous* (possibly clamped)
//!    date via calendar arithmetic, so it drifts once clamped and stays there
//!    (Jan31 → Feb28 → Mar28 → …). This matches "every month, same slot" interval
//!    semantics; pick `monthly on day 31` when you want the month-end to stick.

use jiff::civil::Weekday;
use jiff::Span;

use crate::datetime::{weekday, weekday_abbr, weekday_name};
use crate::error::ApiError;

mod step;

pub(crate) use step::{days_to_next, moved};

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
