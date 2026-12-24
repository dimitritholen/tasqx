//! When a deadline has been missed.

use super::*;
use crate::datetime::local_day::{local_date, whole_day};

/// Whether a deadline at `due` has been missed at `now` — the ONE definition of
/// "overdue" every surface reads (D131): `report.summary`, `project.archive`'s
/// count, `list`, `agenda`, `show`, `why`, the write echoes, the HTML report
/// and the dashboard.
///
/// A deadline with a time is missed once that instant passes. A deadline typed
/// without one is stored as the first or the last second of its date in UTC (D53,
/// D104) and means "by the end of that day", so it is missed only once that day
/// has ended here (D377). The
/// instant rule alone called a task due today overdue one second past midnight,
/// which the dashboard refused and bucketed by date instead; the date rule alone
/// kept a task due at 09:00 out of "overdue" until the next day, which `list`
/// refused. The two screens then disagreed about the same row. This rule is
/// what each of them was protecting.
///
/// `due.before:now` is a filter over a literal instant and is deliberately NOT
/// this: it still matches a date-only deadline from local midnight. #148 aligned the
/// report with it for timed deadlines, where the two still agree.
pub fn overdue_at(due: Timestamp, now: Timestamp) -> bool {
    match whole_day(due) {
        Some(day) => day < local_date(now),
        None => due < now,
    }
}

/// Whether an OPEN task with this `due` is overdue at `now`, by [`overdue_at`].
pub fn is_overdue(status_is_open: bool, due: Option<&str>, now: Timestamp) -> bool {
    status_is_open && due.and_then(parse_ts).is_some_and(|d| overdue_at(d, now))
}
