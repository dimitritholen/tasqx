//! From one occurrence of a rule to the next, over the calendar.

use jiff::civil::{Date, Weekday};
use jiff::{Span, Timestamp, Unit};

use super::Recur;
use crate::datetime::local_day::{clock::OnCalendar, clock_instant};
use crate::error::ApiError;

/// How many days on the calendar the next occurrence is from the current one, any
/// missed ones at or before `now` skipped (D2). `anchor` is the current instance's
/// date: a whole day goes from date to date, and a time stays the same time on the
/// clock here (D382).
pub(crate) fn days_to_next(
    rule: &Recur,
    anchor: Timestamp,
    now: Timestamp,
) -> Result<i32, ApiError> {
    let slot = OnCalendar::of(anchor);
    // Advance at least once past the current anchor.
    let mut date = advance_once(rule, slot.date)?;
    // Skip any slot at or before `now`, a whole day by its start here (D377).
    let mut guard = 0;
    while clock_instant(on(&slot, date)?) <= now {
        date = advance_once(rule, date)?;
        guard += 1;
        if guard > 100_000 {
            return Err(ApiError::internal("recurrence advance did not converge"));
        }
    }
    let moved = slot.date.until((Unit::Day, date));
    Ok(moved.map_err(|e| overflow(&e))?.get_days())
}

/// `at` moved over the calendar by `days`.
pub(crate) fn moved(at: Timestamp, days: i32) -> Result<Timestamp, ApiError> {
    let slot = OnCalendar::of(at);
    let span = Span::new().try_days(days).map_err(|e| overflow(&e))?;
    on(
        &slot,
        slot.date.checked_add(span).map_err(|e| overflow(&e))?,
    )
}

fn on(slot: &OnCalendar, date: Date) -> Result<Timestamp, ApiError> {
    slot.on(date)
        .ok_or_else(|| ApiError::bad_request(format!("recurrence date out of range: {date}")))
}

fn overflow(e: &jiff::Error) -> ApiError {
    ApiError::bad_request(format!("recurrence date overflow: {e}"))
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
    next.map_err(|e| overflow(&e))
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
