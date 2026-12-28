//! How far off a deadline is, or how late: the one rule for every surface (D387).
//! The desktop app has it in TypeScript (`state/due.ts`), and both run the cases of
//! `tests/fixtures/deadline-distance.json`.

use jiff::civil::Date;
use jiff::Timestamp;

use super::{deadline_date, local_date, whole_day};

/// What is ahead is positive, and what is past negative.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Distance {
    /// On another date than today. Counted on the calendar, also when it is only
    /// minutes away: a task for tomorrow never reads as one for today.
    Days(i64),
    /// Today, without a time.
    Today,
    /// Today, at a time.
    Seconds(i64),
}

/// How far the deadline `at` is from `now`.
#[must_use]
pub fn distance(at: Timestamp, now: Timestamp) -> Distance {
    match days_between(local_date(now), deadline_date(at)) {
        0 if whole_day(at).is_some() => Distance::Today,
        0 => Distance::Seconds(at.as_second() - now.as_second()),
        days => Distance::Days(days),
    }
}

/// The calendar days from `a` to `b`, negative when `b` is the earlier one.
#[must_use]
pub fn days_between(a: Date, b: Date) -> i64 {
    b.since(a).map_or(0, |span| i64::from(span.get_days()))
}
