//! The day a date expression names, counted from today.

use jiff::civil::{Date, Weekday};
use jiff::{Span, Timestamp};

use super::local_day::clock::OnCalendar;
use super::names::weekday;

/// Which way a bare weekday is looked for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Weekdays {
    /// A date somebody sets: `due:friday`.
    Ahead,
    /// A bound on what has happened: `completed.after:monday` (D387).
    Back,
}

/// Resolve the date portion (no time) from the keyword tokens.
///
/// `now` is deliberately absent: it is a full instant, not a `Date`, and is
/// handled by its own early return in `parse_when` before this
/// function is ever called (#144). `next <weekday>` and `next week` name the
/// following ISO week (D214); `this`/`last` stay refused (#137).
pub(super) fn resolve_date(tokens: &[&str], today: Date, weekdays: Weekdays) -> Option<Date> {
    match tokens {
        ["today"] => Some(today),
        ["tomorrow"] | ["tmr"] => today.tomorrow().ok(),
        ["yesterday"] => today.yesterday().ok(),
        ["eod"] => Some(today),
        ["end", "of", "day"] => Some(today),
        ["eom"] => Some(today.last_of_month()),
        ["end", "of", "month"] => Some(today.last_of_month()),
        ["eow"] => Some(end_of_week(today)),
        ["end", "of", "week"] => Some(end_of_week(today)),
        ["eoy"] => Some(today.last_of_year()),
        ["end", "of", "year"] => Some(today.last_of_year()),
        ["next", "week"] => Some(next_week_day(today, Weekday::Monday)),
        ["next", w] => weekday(w).map(|w| next_week_day(today, w)),
        // `in N <unit>`
        ["in", n, unit] => {
            let n: i64 = n.parse().ok()?;
            add_units(today, n, unit)
        }
        // A single token: a weekday, a short offset (`3d`), or an ISO date.
        [one] => {
            if let Some(w) = weekday(one) {
                return Some(match weekdays {
                    Weekdays::Ahead => next_weekday(today, w),
                    Weekdays::Back => last_weekday(today, w),
                });
            }
            if let Some(d) = short_offset(one, today) {
                return Some(d);
            }
            one.parse::<Date>().ok()
        }
        _ => None,
    }
}

/// Add `n` of a calendar `unit` to `date` (days/weeks/months/years, sing/plur).
///
/// The **fallible** `try_*` span builders are load-bearing: the plain `days`/
/// `weeks`/`months`/`years` builders PANIC on an out-of-range count, so
/// `1e8 days` would abort the process instead of reaching `checked_add`. A
/// parser that is "forgiving by default" must return `None` here (which
/// `resolve_date` turns into a clean `bad_request`) for every input a user can
/// type — an absurd count is a bad request, not a crash.
fn add_units(date: Date, n: i64, unit: &str) -> Option<Date> {
    let span = match unit {
        "d" | "day" | "days" => Span::new().try_days(n).ok()?,
        "w" | "wk" | "week" | "weeks" => Span::new().try_weeks(n).ok()?,
        "mo" | "mon" | "month" | "months" => Span::new().try_months(n).ok()?,
        "y" | "yr" | "year" | "years" => Span::new().try_years(n).ok()?,
        _ => return None,
    };
    date.checked_add(span).ok()
}

/// A single glued offset token like `3d`, `2w`, `1mo`, `1y`, with an optional
/// sign: `+3d` is the same as `3d`, and `-1d` reaches **into the past**.
///
/// The negative branch is not decoration. `tasqx modify 42 --due -1d` ("this was
/// actually due yesterday") is a real capture move, and `remind` already accepts
/// a leading `-`; a date grammar that rejected `-1d` while the reminder grammar
/// took `-1h` would be an arbitrary split down the middle of one mental model.
fn short_offset(tok: &str, today: Date) -> Option<Date> {
    let (sign, rest) = match tok.strip_prefix('-') {
        Some(r) => (-1i64, r),
        None => (1i64, tok.strip_prefix('+').unwrap_or(tok)),
    };
    let split = rest.find(|c: char| !c.is_ascii_digit())?;
    if split == 0 {
        return None;
    }
    let (num, unit) = rest.split_at(split);
    let n: i64 = num.parse().ok()?;
    add_units(today, sign.checked_mul(n)?, unit)
}

/// `at` moved over the calendar by an offset as `1w` or `-2d`: a whole day stays
/// one, and a time stays the same time on the clock here, as in a repeating task.
pub(crate) fn moved_by(at: Timestamp, offset: &str) -> Option<Timestamp> {
    let slot = OnCalendar::of(at);
    slot.on(short_offset(
        &offset.trim().to_ascii_lowercase(),
        slot.date,
    )?)
}

/// The ISO end-of-week (Sunday) on or after `today`.
fn end_of_week(today: Date) -> Date {
    // Monday=1..Sunday=7; days to Sunday.
    let delta = 7 - today.weekday().to_monday_one_offset() as i64;
    today.checked_add(Span::new().days(delta)).unwrap_or(today)
}

/// The next date whose weekday is `target`, strictly after `today` (so a request
/// for today's own weekday resolves to +7 — the *next* such day, per §5).
fn next_weekday(today: Date, target: Weekday) -> Date {
    let cur = today.weekday().to_monday_one_offset() as i64;
    let tgt = target.to_monday_one_offset() as i64;
    let mut delta = (tgt - cur).rem_euclid(7);
    if delta == 0 {
        delta = 7;
    }
    today.checked_add(Span::new().days(delta)).unwrap_or(today)
}

/// The mirror of [`next_weekday`]: strictly before `today`, so its own weekday is
/// seven days ago. `today` is there to say today.
fn last_weekday(today: Date, target: Weekday) -> Date {
    let cur = today.weekday().to_monday_one_offset() as i64;
    let tgt = target.to_monday_one_offset() as i64;
    let back = (cur - tgt - 1).rem_euclid(7) + 1;
    today.checked_sub(Span::new().days(back)).unwrap_or(today)
}

/// `target` in the ISO week (Monday to Sunday) after the one `today` is in.
fn next_week_day(today: Date, target: Weekday) -> Date {
    let cur = today.weekday().to_monday_one_offset() as i64;
    let tgt = target.to_monday_one_offset() as i64;
    today
        .checked_add(Span::new().days(7 - cur + tgt))
        .unwrap_or(today)
}
