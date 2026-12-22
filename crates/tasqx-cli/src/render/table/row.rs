//! One task's row: the rail, the marks and the urgency gauge.

use jiff::Timestamp;
use serde_json::Value;
use tasqx_core::filter::overdue_at;
use tasqx_core::markdown::silent_short;

use crate::render::table::cells::{cell, join_cells};
use crate::render::table::cols::{TaskCols, TaskRow};
use crate::render::table::dates::{due_cell, field_ts};
use crate::render::table::stalled::stalled_glyph;
use crate::render::{pad, rpad, s, san, status_is_open, status_is_unrecognized};
use crate::theme::Ctx;

/// One table line: each `(role, text)` cell fitted to its column width, the
/// dropped columns (width 0) left out, through [`join_cells`] like every other
/// line of the table.
pub(crate) fn row_cells<S: AsRef<str>>(
    ctx: &Ctx,
    widths: &[usize],
    cells: &[(Option<&str>, S)],
) -> String {
    join_cells(
        cells
            .iter()
            .zip(widths)
            .filter(|(_, w)| **w > 0)
            .map(|((role, text), w)| cell(ctx, *role, text.as_ref(), *w))
            .collect(),
    )
}

/// The header line for a fitted table. `when_label` must be the same string the
/// widths were fitted with — see [`TaskCols::fit`].
pub(crate) fn header_line(c: &TaskCols, when_label: &str) -> String {
    // The rail has no label — a two-cell column cannot hold one, and the two
    // glyphs it draws are the kind a reader learns once. It is prefixed to the
    // id cell rather than joined as a column of its own, so `join_cells` does
    // not put a GAP between the glyph and the number it belongs to.
    let mut head = vec![
        format!("{}{}", " ".repeat(c.rail), rpad("ID", c.id)),
        rpad("URG", c.urg),
        pad("TASK", c.title),
    ];
    for (w, label) in [
        (c.marker, "STATUS"),
        (c.project, "PROJECT"),
        (c.due, when_label),
        (c.tags, "TAGS"),
    ] {
        if w > 0 {
            head.push(pad(label, w));
        }
    }
    join_cells(head)
}

/// One painted row of a fitted table.
pub(crate) fn row_line(ctx: &Ctx, c: &TaskCols, r: &TaskRow) -> String {
    let prio_role = match r.prio.as_str() {
        "H" => "priority.H",
        "M" => "priority.M",
        "L" => "priority.L",
        _ => "muted",
    };
    // The number is padded to whatever the cell has left once the priority
    // letter, the gauge and their spaces are taken out, so `H ▄▄▄▄ 17.9` and
    // `L ▁▁▁▁  1.8` end on the same cell and the column reads as one number.
    let meter_w = if ctx.caps.unicode { TaskCols::METER } else { 0 };
    let gauge = if ctx.caps.unicode {
        let (bar, track) = urgency_meter(r.ramp);
        format!(
            "{}{} ",
            ctx.theme.ramp_style(r.ramp).paint(&bar, &ctx.caps),
            ctx.paint("muted", &track)
        )
    } else {
        String::new()
    };
    let urg_plain = rpad(&r.urg, c.urg.saturating_sub(TaskCols::PRIO + meter_w));
    let urg = format!(
        "{} {gauge}{}",
        cell(ctx, Some(prio_role), &r.prio, 1),
        ctx.theme.ramp_style(r.ramp).paint(&urg_plain, &ctx.caps)
    );
    let rail = match (c.rail, r.rail) {
        (0, _) => String::new(),
        (w, Some((role, glyph))) => cell(ctx, Some(role), glyph, w),
        (w, None) => " ".repeat(w),
    };
    let (sid, title) = (rpad(&r.sid, c.id), cell(ctx, None, &r.title, c.title));
    let mut line = vec![format!("{rail}{sid}"), urg, title];
    if c.marker > 0 {
        let (role, text) = r
            .marker
            .as_ref()
            .map_or((None, ""), |(role, text)| (Some(*role), text.as_str()));
        line.push(cell(ctx, role, text, c.marker));
    }
    if c.project > 0 {
        line.push(cell(ctx, Some("project"), &r.project, c.project));
    }
    if c.due > 0 {
        // Painted or bare, the cell went through the SAME fit, so the
        // overdue branch cannot drift out of width from the ordinary one.
        let role = if r.overdue { Some("overdue") } else { None };
        line.push(cell(ctx, role, &r.due, c.due));
    }
    if c.tags > 0 {
        line.push(cell(ctx, Some("tag"), &r.tags, c.tags));
    }
    join_cells(line)
}

/// The LEFT-RAIL glyph for one row: the two states that stop the reader or
/// occupy them, put in the one column the eye crosses before any other.
///
/// Split out of [`status_marker`], which used to carry these two alongside the
/// word statuses in a `STATUS` column drawn to the RIGHT of the title. Audit
/// finding #147 is what that cost: the running task — the single piece of
/// state a work block depends on — sat past a 72-cell title where nothing
/// draws the eye, and on a narrow terminal [`TaskCols::fit`] would drop the
/// column holding it outright. A rail cannot be dropped and cannot be scrolled
/// past.
///
/// Blocked outranks `active`, the same priority `rail_role` gives the `show`
/// card's rail (D78): it is the fact that stops the reader working, and a task
/// can be blocked while its own timer runs.
///
/// A running task without progress keeps the running mark's shape and loses its
/// fill (D359): it is still running, and nothing says anybody is at it.
///
/// The glyphs differ from each other in SHAPE, not only in role. `NO_COLOR`
/// (§8's degradation table) keeps emphasis and drops every hue, so a rail that
/// said "red bar or green bar" would say nothing at all to the reader who most
/// needs the terminal to behave.
pub(crate) fn rail_marker(t: &Value, unicode: bool) -> Option<(&'static str, &'static str)> {
    if t.get("blocked").and_then(Value::as_bool).unwrap_or(false) {
        return Some(("danger", if unicode { "⊘" } else { "B" }));
    }
    if is_stalled(t) {
        return Some(("warn", stalled_glyph(unicode)));
    }
    if s(t, "status") == "active" {
        // `*`, not `>`. Without Unicode `>` is the CURSOR — `pick` and the
        // dashboard both reserve it for the row the reader is on — and a state
        // marker that draws as the cursor is two meanings on one glyph, on the
        // exact terminal that has no colour left to tell them apart.
        return Some(("timer.active", if unicode { "▶" } else { "*" }));
    }
    None
}

/// The STATUS marker for one row of the shared list/agenda table: the statuses
/// D51's fixed column set never gave a cell to — `done`, `cancelled`,
/// `backlog`, or text this build could not parse — and how long an active task
/// has been without progress (D359).
///
/// `tasqx list project:x` and `tasqx agenda` both send whatever the caller's
/// filter matched — literally, D27/D28's contract for a read — so a closed or
/// unrecognized-status row reaches this renderer indistinguishable from open
/// work unless it carries its own cell. What it holds is a WORD, which is why
/// `blocked` and `active` left for [`rail_marker`]: a column sized to
/// `cancelled` is the wrong shape for a one-cell state glyph, and the two
/// facts are read at different moments. `None` is the ordinary row and is what
/// makes the column droppable exactly like an empty `DUE` (D51):
/// [`TaskCols::fit`] sizes it to zero when every row answers `None`.
pub(crate) fn status_marker(t: &Value, now: Timestamp) -> Option<(&'static str, String)> {
    if status_is_unrecognized(t) {
        // `status` already carries the raw text here (`Task::status_text`),
        // so there is nothing to look up — just show what the store holds.
        return Some(("warn", s(t, "status")));
    }
    let status = s(t, "status");
    if !status_is_open(&status) {
        return Some(("muted", status));
    }
    silent_short(t, now).map(|silent| ("warn", format!("stalled {silent}")))
}

/// Whether the row is an active task without progress (D359).
pub(crate) fn is_stalled(t: &Value) -> bool {
    !t["stalled_since"].is_null()
}

/// The urgency gauge: `r.ramp` — this row's place on [`urgency_scale`] — as a
/// bar on a track. Returns the two halves separately, because they are
/// painted differently: the bar in the theme's ramp color, the track in
/// `muted`.
///
/// Four cells, three steps inside each. A whole-cell bar was mocked first and
/// could not tell 17.9 from 15.8 — four filled cells either way — which is
/// exactly the pair the reader is ranking. The remainder is drawn as a SHORTER
/// glyph (`▂`, `▃`) rather than a taller one: height above the bar's own `▄`
/// would make a nearly-empty gauge the loudest mark in the column, which is the
/// ranking inverted. So visual mass rises monotonically with urgency, which is
/// the only thing this mark is for.
///
/// The number beside it always prints and is the precise answer; the bar is for
/// the scan down the column, not for reading a value off. Without Unicode there
/// is no glyph set that degrades honestly here, so the gauge is not drawn at
/// all — the caller checks `caps.unicode` and the cell falls back to the number.
pub(crate) fn urgency_meter(ramp: f64) -> (String, String) {
    /// The remainder glyphs, all SHORTER than the `▄` a full cell draws.
    const PART: [char; 3] = ['▂', '▃', '▄'];
    const CELLS: usize = 4;
    // Floored, not rounded (D119). A full gauge claims "as urgent as an overdue
    // task", and rounding drew 11.5 full while the ramp, which bands by
    // flooring, still painted it `warn`. The bar and its colour then disagreed
    // about the one threshold both exist to show.
    let steps = (ramp.clamp(0.0, 1.0) * (CELLS * PART.len()) as f64).floor() as usize;
    let full = (steps / PART.len()).min(CELLS);
    let rest = steps % PART.len();

    let mut bar = "▄".repeat(full);
    if full < CELLS && rest > 0 {
        bar.push(PART[rest - 1]);
    }
    // `▁` rather than a space: an empty gauge reads as a track waiting to fill,
    // and a gap in the middle of a column of bars reads as a rendering fault.
    let track = "▁".repeat(CELLS - bar.chars().count());
    (bar, track)
}

/// Measure one `task.list` row into the cells the layout will be computed from.
///
/// Shared with `agenda_text`, which then overwrites `due`/`overdue` with what
/// its own `WHEN` column holds. Everything else — the urgency ramp, the
/// sanitizing, the `-` for an unset priority — is identical by construction
/// rather than by two functions agreeing, which is how the two views cannot come
/// to disagree about the same task.
pub(crate) fn task_row(t: &Value, now: Timestamp, unicode: bool) -> TaskRow {
    let urg = t.get("urgency").and_then(Value::as_f64).unwrap_or(0.0);
    TaskRow {
        sid: format!("{}", t.get("short_id").and_then(Value::as_i64).unwrap_or(0)),
        urg: format!("{urg:.1}"),
        ramp: urgency_scale(urg),
        prio: t
            .get("priority")
            .and_then(Value::as_str)
            .unwrap_or("-")
            .to_string(),
        title: s(t, "title"),
        project: s(t, "project"),
        // Unparseable falls back to itself, the policy `field_ts` already
        // states and `markdown::fmt_instant` already follows: a stamp this
        // build cannot read is still a stamp the reader may recognize, and
        // printing nothing would hide a field the store plainly holds.
        due: match field_ts(t, "due") {
            Some(d) => due_cell(d, now),
            None => s(t, "due"),
        },
        overdue: field_ts(t, "due").is_some_and(|d| overdue_at(d, now))
            && status_is_open(&s(t, "status")),
        // #228.16: rendered bare (`cardtag`), the one filter spelling that
        // is not the tag filter (`tasqx list cardtag` matches TITLES, D210) is
        // exactly the text this table just printed. `+tag` is what `modify`'s
        // echo already renders and the only spelling `list`'s own filter
        // grammar accepts, so the table matches it rather than adding a third
        // spelling of the same tag.
        tags: t
            .get("tags")
            .and_then(Value::as_array)
            .map(|a| {
                san(&a
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|t| format!("+{t}"))
                    .collect::<Vec<_>>()
                    .join(" "))
            })
            .unwrap_or_default(),
        rail: rail_marker(t, unicode),
        marker: status_marker(t, now),
    }
}

/// Where an urgency sits on the gauge and the ramp: 0 is nothing pressing, 1
/// is as urgent as an overdue task (`urgency::DUE_WEIGHT`), and anything
/// above that is clipped to 1 (D119).
///
/// Absolute, so it is a property of the task and not of the rows beside it.
/// The denominator used to be the hottest row on screen. On a real store one
/// overdue task at 18.5 drew every H row at a third of a gauge and in the
/// ramp's cool colour, and any filtered view gave its top row a full bar in
/// `danger`, done tasks included. `list`, `agenda` and the dashboard's TASKS
/// all read this one function, so the same task is the same mark on all three.
///
/// The price, taken knowingly: rows at or past the overdue landmark all draw a
/// full bar, and the figure beside it tells them apart.
pub(crate) fn urgency_scale(urgency: f64) -> f64 {
    (urgency / tasqx_core::urgency::DUE_WEIGHT).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests;
