//! Dates as a table spells them.

use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use jiff::{Timestamp, Unit};
use serde_json::Value;
use tasqx_core::datetime::local_day::{deadline_date, local_date, whole_day};

/// `Sep`, `Jan` — the month as a `DUE` cell abbreviates it. Only ever fed
/// `Date::month`, whose range is 1..=12; anything else would be a jiff bug, and
/// falling back to the number keeps a date on screen either way.
pub(crate) fn month_abbrev(m: i8) -> String {
    tasqx_core::datetime::month_abbrev(m).map_or_else(|| m.to_string(), ToString::to_string)
}

/// The `DUE` cell: the deadline as a reader dates it, not as the store spells
/// it.
///
/// `task_row` used to hand `s(t, "due")` — an RFC-3339 instant — straight to
/// the cell, so a dated row spent twenty cells on `2026-09-11T00:00:00Z` while
/// `TASK`, the column the row is actually read for, truncated at eighteen
/// characters on an 80-cell terminal. The `show` card has humanized the same
/// field since D78 (`markdown::fmt_instant`, "in 4 hours"), so the table was
/// the view disagreeing with the rest of the CLI rather than the one missing a
/// capability.
///
/// CALENDAR days, not elapsed hours, and that is the difference from
/// `fmt_instant`: a deadline at 09:00 tomorrow is "tomorrow" to the person
/// reading it, and "in 14 hours" hands them the arithmetic this cell exists to
/// do. A date is spelled by [`calendar_date`], which `day_heading` shares, so
/// `list` and `agenda` name the same day the same way (D133).
///
/// Inside the next week the weekday alone identifies the day — there is
/// exactly one Sunday in any six-day window — so the date is not spelled out
/// until it stops being unambiguous. The clock is printed for today and
/// tomorrow only, the two days on which "when today" is still a live question,
/// and only when one was typed ([`typed_clock`]).
pub(crate) fn due_cell(due: Timestamp, now: Timestamp) -> String {
    day_cell(due, deadline_date(due, now), now)
}

/// [`due_cell`] for the instant something happened, or a lease runs out: the day
/// is the local one it falls on, where a deadline keeps the date it was typed as
/// (D377). The clock is UTC in both (D132).
pub(crate) fn stamp_cell(at: Timestamp, now: Timestamp) -> String {
    day_cell(at, local_date(at), now)
}

fn day_cell(at: Timestamp, day: Date, now: Timestamp) -> String {
    let today = local_date(now);
    let days = day
        .since((Unit::Day, today))
        .map_or(0, |s| s.get_days())
        .into();

    let clock = typed_clock(at).map_or_else(String::new, |t| format!(" {t}"));

    match days {
        0i64 => format!("today{clock}"),
        1 => format!("tomorrow{clock}"),
        -1 => "yesterday".to_string(),
        d if d < -1 => format!("{}d ago", -d),
        d if d < 7 => weekday_abbrev(day).to_string(),
        _ => calendar_date(day, today),
    }
}

/// The UTC clock of `at`, or `None` for a date without a time: that one ends
/// with the local day (D377), and `23:59` beside clocks that are UTC said it
/// ended with theirs.
pub(crate) fn typed_clock(at: Timestamp) -> Option<String> {
    let t = at.to_zoned(TimeZone::UTC).time();
    let none = whole_day(at).is_some() || (t.hour() == 0 && t.minute() == 0);
    (!none).then(|| format!("{:02}:{:02}", t.hour(), t.minute()))
}

/// `13 Sep`, `4 Jan 27`: the one spelling of a calendar date on the terminal
/// screens, with the two-digit year only once the date leaves the current one.
///
/// ONE function because two spellings drifted: `list` said `2d ago` and
/// `22 Sep` while `agenda`, over the same rows, printed `due 2026-09-11`,
/// `Wed 2026-09-16` and `through 2026-09-27`. [`due_cell`], [`day_ago`],
/// `day_heading`, the agenda horizon and its overdue footer all call this,
/// so the views cannot come to name one day two ways again (D133). The
/// `--json` objects stay ISO: those are a machine contract, not a screen.
pub(crate) fn calendar_date(day: Date, today: Date) -> String {
    if day.year() == today.year() {
        format!("{} {}", day.day(), month_abbrev(day.month()))
    } else {
        format!(
            "{} {} {:02}",
            day.day(),
            month_abbrev(day.month()),
            day.year().rem_euclid(100)
        )
    }
}

/// When something last happened, as a calendar day: `today`, `yesterday`,
/// `3d ago`, `17 Aug`, `4 Jan 25`. The past-facing half of [`due_cell`]'s
/// vocabulary, for a timestamp that records an event rather than a deadline.
/// It never prints a clock: "updated 14:02" answers a question nobody browsing
/// a list of notes is asking.
pub(crate) fn day_ago(at: Timestamp, now: Timestamp) -> String {
    days_ago(local_date(at), local_date(now))
}

/// [`day_ago`] for a deadline that has passed.
pub(crate) fn due_ago(due: Timestamp, now: Timestamp) -> String {
    days_ago(deadline_date(due, now), local_date(now))
}

fn days_ago(day: Date, today: Date) -> String {
    let days: i64 = today
        .since((Unit::Day, day))
        .map_or(0, |s| s.get_days())
        .into();
    match days {
        d if d <= 0 => "today".to_string(),
        1 => "yesterday".to_string(),
        d if d < 7 => format!("{d}d ago"),
        _ => calendar_date(day, today),
    }
}

/// One RFC3339 instant field of a task, or `None` when it is absent, null, or
/// text this build cannot parse. Unparseable is treated as absent deliberately:
/// the CLI may be talking to a different build of core over the socket, and a
/// stamp it cannot read is a stamp it cannot place on a day either.
pub(crate) fn field_ts(t: &Value, key: &str) -> Option<Timestamp> {
    t.get(key)
        .and_then(Value::as_str)
        .and_then(|v| v.parse::<Timestamp>().ok())
}

/// Three letters, written out rather than taken from a locale: the rest of this
/// module renders one fixed English surface, and a heading whose width changes
/// with `$LANG` would move a column the table has already been fitted to.
pub(crate) fn weekday_abbrev(d: Date) -> &'static str {
    match d.weekday() {
        Weekday::Monday => "Mon",
        Weekday::Tuesday => "Tue",
        Weekday::Wednesday => "Wed",
        Weekday::Thursday => "Thu",
        Weekday::Friday => "Fri",
        Weekday::Saturday => "Sat",
        Weekday::Sunday => "Sun",
    }
}

#[cfg(test)]
mod tests;
