//! A `tasks` row as a [`Task`].

use jiff::Timestamp;
use rusqlite::Row;

use crate::types::{effective_status, Priority, Status, Task};

/// Column list shared by every task SELECT, kept in sync with `map_task_row`.
/// New columns are **appended**, never inserted: the order here is the positional
/// contract `map_task_row` reads by index, so appending leaves every existing
/// index untouched.
pub(crate) const TASK_COLS: &str = "id, short_id, title, status, priority, project, due, \
    scheduled, wait, estimate, recurrence, urgency, active_since, tracked_seconds, \
    rev, created, modified, completed, remind, budget_tokens, delivered_annotation_id, \
    tracked_adjustment_seconds";

/// Map a `SELECT {TASK_COLS}` row into a `Task`, at the caller's clock.
///
/// A SINGLE-row read may use the `map_task_row` wrapper; a bulk reader must
/// pass one `now` for the whole statement, or two rows straddling a
/// wait/schedule boundary within one `task.list` are classified against
/// different clocks — the exact skew `Filter::parse` forbids for `tomorrow`
/// ("resolve now ONCE, when the filter is built").
pub fn map_task_row_at(row: &Row, now: Timestamp) -> rusqlite::Result<Task> {
    let status: String = row.get(3)?;
    let priority: Option<String> = row.get(4)?;
    // Tolerant, and loud about it. Every *writer* now validates (`store.import`
    // was the last hole), so an unrecognized status can only come from a store
    // written before that — which is exactly the store this must not brick.
    // Failing the read here made `list`, `show` AND `export` exit 1 on a store
    // whose only fault was having hit the earlier bug, and `export` is the sole
    // way to get the data back out, so the "safe" error was a one-way door.
    //
    // The two rejected alternatives, for the record. Repair-on-open (D23) works
    // when the correct value is *knowable* — a `default_project` naming no live
    // row can only be deleted — but nothing here knows whether `"Done"` meant
    // `done`; guessing would overwrite the user's bytes with no undo. Silently
    // coercing to `pending` is the original bug: open work invented from a row
    // we could not read, `completed` still set, nothing saying so.
    //
    // So: `status` gets a placeholder purely so the row keeps moving through
    // filters and sorts, and `status_raw` carries the fact. `Pending` is the
    // placeholder because it is the one value that keeps the row inside the
    // default `@working` view — an anomaly the user cannot see is the failure
    // shape this project keeps repeating, so the row must land where they are
    // already looking, wearing a label.
    let (status, status_raw) = match Status::parse(&status) {
        Some(s) => (s, None),
        None => (Status::Pending, Some(status)),
    };

    // `backlog --> pending: wait/schedule reached` is applied here, on the way
    // out of the store, and nowhere else. It is the one transition with no user
    // action behind it — a clock trips it — so there is no verb to hang it on,
    // and tasqx must work with no daemon running, which rules out a sweep being
    // the only mechanism. Deriving it at load makes the release unconditional
    // and instant: *every* task read in this codebase comes through here, so
    // `task.list`, `task.get`, the filters, reports, export, the scheduler and
    // the lifecycle guards all see one answer, and none of them can drift.
    //
    // The rejected alternative was writing the new status back during a read.
    // That buys a `status` column that is always current, at the price of a read
    // path that mutates: `list` would need a write transaction, would fail on a
    // read-only store or a read-only filesystem, and would contend with any
    // concurrent reader — a steep bill for a value we can recompute for free.
    // It also has to happen on read *anyway* to be correct between writes.
    //
    // The cost, stated plainly: for a released task the stored `status` still
    // reads `backlog` until some verb next writes the row. That column is
    // therefore a cache, not the truth, for backlog rows specifically — the same
    // bargain `urgency` already makes (persisted at write, recomputed on every
    // read because its inputs move on their own). Only raw SQL that filters on
    // the `status` text can be fooled by it, and all five such filters are immune
    // by construction rather than by luck: `task.start`'s auto-stop sweep selects
    // `active`, which this rule never produces, and the other four — the reminder
    // rebuild, `compute_unblocked`, the remaining-blocker count, and the blocked
    // predicate `unmet_blocker_source` that `is_blocked`, `unmet_blockers` and
    // the snapshot loader's blocked set all read — take a WHOLE open or terminal
    // set from `Status::sql_in_list`, and both sides of this edge are open while
    // neither is terminal, so no set can hold one and not the other. The query
    // that would break the bargain is a new one naming `backlog` or `pending`
    // on its own.
    let scheduled: Option<String> = row.get(7)?;
    let wait: Option<String> = row.get(8)?;
    let status = effective_status(status, wait.as_deref(), scheduled.as_deref(), now);

    Ok(Task {
        id: row.get(0)?,
        short_id: row.get(1)?,
        title: row.get(2)?,
        status,
        status_raw,
        priority: priority.as_deref().and_then(Priority::parse),
        project: row.get(5)?,
        due: row.get(6)?,
        scheduled,
        wait,
        estimate: row.get(9)?,
        recurrence: row.get(10)?,
        urgency: row.get(11)?,
        active_since: row.get(12)?,
        tracked_seconds: row.get(13)?,
        rev: row.get(14)?,
        created: row.get(15)?,
        modified: row.get(16)?,
        completed: row.get(17)?,
        remind: row.get(18)?,
        budget_tokens: row.get(19)?,
        delivered_annotation_id: row.get(20)?,
        tracked_adjustment_seconds: row.get(21)?,
    })
}

/// [`map_task_row_at`] at the current clock — for SINGLE-row reads only,
/// where "one now per statement" is one call by construction.
pub(crate) fn map_task_row(row: &Row) -> rusqlite::Result<Task> {
    map_task_row_at(row, crate::clock::now())
}
