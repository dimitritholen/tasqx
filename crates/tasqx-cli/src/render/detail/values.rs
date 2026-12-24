//! An instant, a duration, and the number of a check or a note, as a detail view
//! spells them.

use jiff::Timestamp;
use serde_json::Value;
use tasqx_core::datetime::local_day::{clock_instant, deadline_date, local_date};

use crate::render::detail::rows::{DetailField, DetailRow};
use crate::render::{day_ago, due_ago, due_cell, stamp_cell};
use crate::theme::Ctx;

/// What an instant in a task says, which decides the day it is shown on (D377).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstantKind {
    /// A date someone set: due, scheduled, wait, remind.
    Deadline,
    /// When something happened, or a lease runs out.
    Stamp,
}

impl InstantKind {
    /// The day `at` is on, and the clock where the day is near.
    fn cell(self, at: Timestamp, now: Timestamp) -> String {
        match self {
            InstantKind::Deadline => due_cell(at, now),
            InstantKind::Stamp => stamp_cell(at, now),
        }
    }

    /// The same for a day that is over, without a clock.
    fn past(self, at: Timestamp, now: Timestamp) -> String {
        match self {
            InstantKind::Deadline => due_ago(at, now),
            InstantKind::Stamp => day_ago(at, now),
        }
    }

    /// When `at` is on the clock here.
    fn clock(self, at: Timestamp) -> Timestamp {
        match self {
            InstantKind::Deadline => clock_instant(at),
            InstantKind::Stamp => at,
        }
    }

    fn date(self, at: Timestamp, now: Timestamp) -> jiff::civil::Date {
        match self {
            InstantKind::Deadline => deadline_date(at, now),
            InstantKind::Stamp => local_date(at),
        }
    }
}

/// An instant as a detail view spells it (D122): the stored text under
/// `detail.time_format = iso`, and otherwise the calendar day `list` would
/// print (`Wed 16 Sep`, `today 17:00`, `3d ago`), followed by the elapsed
/// words where they add something (`Wed 16 Sep (in 5 days)`).
///
/// It used to be `fmt_instant`'s spelling: the raw instant, nanoseconds
/// included (`2026-09-11T09:36:45.809321632Z (just now)`), under the default
/// `both`. That is rule 3 broken on the one screen that exists to read a
/// task's dates, and the width it cost is what made `show` wrap at 60
/// columns. The MCP text view keeps core's spelling; this is the terminal's.
pub(crate) fn instant_value(ctx: &Ctx, kind: InstantKind, v: &str, now: Timestamp) -> String {
    use tasqx_core::markdown::{fmt_instant, fmt_stamp, DetailOpts, TimeFormat};
    let Ok(at) = v.parse::<Timestamp>() else {
        return v.to_string();
    };
    if ctx.time_format == TimeFormat::Iso {
        return v.to_string();
    }
    let clock = kind.clock(at);
    let day = if clock >= now || kind.date(at, now) == local_date(now) {
        kind.cell(at, now)
    } else {
        kind.past(at, now)
    };
    if ctx.time_format == TimeFormat::Relative {
        return day;
    }
    // `both`: the elapsed words, unless the day already is elapsed words
    // (`yesterday`, `3d ago`), where they would say it twice.
    let days = (clock.as_second() - now.as_second()).abs() / 86_400;
    if clock < now && days < 7 && !day.starts_with("today") {
        return day;
    }
    let words = match kind {
        InstantKind::Deadline => fmt_instant,
        InstantKind::Stamp => fmt_stamp,
    };
    let rel = words(
        v,
        &DetailOpts {
            time: TimeFormat::Relative,
            now,
        },
    );
    format!("{day} ({rel})")
}

/// A duration as a detail view spells it (D122): `PT3H41M` under `iso`,
/// `3h41` otherwise. `both` used to print `PT5H (5h)`, the same duration twice.
pub(crate) fn duration_value(ctx: &Ctx, v: &str, now: Timestamp) -> String {
    use tasqx_core::markdown::{fmt_duration, DetailOpts, TimeFormat};
    let time = if ctx.time_format == TimeFormat::Iso {
        TimeFormat::Iso
    } else {
        TimeFormat::Relative
    };
    fmt_duration(v, &DetailOpts { time, now })
}

/// #1124: a check is named by its 1-based position in `check set <ref> <n>`, so
/// `show` prints that position ahead of the marker (`2 [ ] body`), padded to the
/// widest so the markers line up; its evidence line is indented past the same
/// column.
pub(super) struct CheckNumbers(pub(super) usize);

impl CheckNumbers {
    pub(super) fn new(rows: &[DetailRow]) -> Self {
        let total = rows
            .iter()
            .filter(|r| matches!(r.field, DetailField::Check) && !r.label.trim().is_empty())
            .count();
        CheckNumbers(total.to_string().len())
    }

    /// The text ahead of a check row's marker: its number, or blanks under it
    /// for an evidence line. `at` counts the numbered rows so far.
    pub(super) fn lead(&self, label: &str, at: &mut usize) -> String {
        if label.trim().is_empty() {
            return " ".repeat(self.0 + 1);
        }
        *at += 1;
        format!("{:>w$} ", at, w = self.0)
    }
}

/// How many notes lie before the first one `result` carries (D211): the notes
/// are numbered 1-based, oldest first, and `task.get` hands back the newest
/// page, so a paged answer must not renumber its first row as 1. The number
/// is what `annotate --edit`, `unannotate` and `annotate --move` take.
pub(super) fn annotation_base(result: &Value) -> usize {
    let n = |k: &str| result.get(k).and_then(Value::as_u64).unwrap_or(0) as usize;
    let on_page = result
        .get("annotations")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    n("annotations_total").saturating_sub(n("annotations_offset") + on_page)
}
