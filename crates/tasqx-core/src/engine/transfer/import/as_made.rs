//! Whether an occurrence is still what `done` made of its task (D373).

use super::*;
use crate::engine::task::NextDates;
use rusqlite::types::Value as Cell;

/// What `done` copies of a task's note and checks, dated `?2`, and the same rows
/// of an occurrence as they are.
const COPIED: [(&str, &str); 2] = [
    (
        "SELECT * FROM (SELECT body, ?2, NULL FROM annotations \
         WHERE task_id = ?1 AND removed IS NULL ORDER BY id LIMIT 1)",
        "SELECT body, created, removed FROM annotations WHERE task_id = ?1 AND ?2 <> ''",
    ),
    (
        "SELECT position, body, 'open', NULL, ?2, ?2 FROM checks WHERE task_id = ?1 \
         ORDER BY position, body",
        "SELECT position, body, state, evidence, created, modified FROM checks \
         WHERE task_id = ?1 AND ?2 <> '' ORDER BY position, body",
    ),
];

/// Whether completing `from` as it is now, at the instant `id` was made, gives
/// `id` as it is now. When `from` was edited since, it does not, and nobody can
/// tell which of the two moved.
///
/// `moved` is what an `undo` put back on `from` since (D391). There the log does
/// tell: `from` moved, so a difference says nothing about `id`.
pub(super) fn is_as_made(
    tx: &rusqlite::Transaction,
    id: &str,
    from: &str,
    moved: &HashSet<&str>,
) -> Result<bool, ApiError> {
    let (Some(o), Some(r)) = (task(tx, id)?, task(tx, from)?) else {
        return Ok(false);
    };
    let same_tags = moved.contains("tags") || task_tags(tx, id)? == task_tags(tx, from)?;
    if !same_fields(&o, &r, moved) || !same_tags {
        return Ok(false);
    }
    let [note, checks] = COPIED;
    let same = |(copied, held): (&str, &str)| -> Result<bool, ApiError> {
        Ok(rows(tx, copied, from, &o.created)? == rows(tx, held, id, &o.created)?)
    };
    let same_note = match moved.contains("note") {
        true => one_note_at_most(tx, &o)?,
        false => same(note)?,
    };
    Ok(same_note && same(checks)?)
}

/// What `done` gives an occurrence, whatever the note said.
fn one_note_at_most(tx: &rusqlite::Transaction, o: &Task) -> Result<bool, ApiError> {
    let sql = "SELECT COUNT(*) <= 1 AND COUNT(*) FILTER (WHERE created <> ?2 \
               OR removed IS NOT NULL) = 0 FROM annotations WHERE task_id = ?1";
    Ok(tx.query_row(sql, params![o.id, o.created], |r| r.get(0))?)
}

fn same_fields(o: &Task, r: &Task, moved: &HashSet<&str>) -> bool {
    let same = [
        ("title", o.title == r.title),
        ("priority", o.priority == r.priority),
        ("project", o.project == r.project),
        ("estimate", o.estimate == r.estimate),
        ("recurrence", o.recurrence == r.recurrence),
        ("budget_tokens", o.budget_tokens == r.budget_tokens),
    ];
    same.iter()
        .all(|(column, same)| *same || moved.contains(column))
        && same_dates(o, r, moved)
}

/// The rule moves the dates together, so one that moved leaves none to compare.
fn same_dates(o: &Task, r: &Task, moved: &HashSet<&str>) -> bool {
    let mut from = ["recurrence", "due", "scheduled", "wait", "remind"].iter();
    if from.any(|column| moved.contains(column)) {
        return true;
    }
    let (Some(rule), Some(made)) = (r.recurrence.as_deref(), parse_ts(&o.created)) else {
        return false;
    };
    // A rule that no longer gives a date is an edit as well.
    let Ok(dates) = NextDates::of(r, rule, made) else {
        return false;
    };
    (&o.due, &o.scheduled) == (&dates.due, &dates.scheduled)
        && (&o.wait, &o.remind) == (&dates.wait, &dates.remind)
}

fn task(tx: &rusqlite::Transaction, id: &str) -> Result<Option<Task>, ApiError> {
    let sql = format!("SELECT {TASK_COLS} FROM tasks WHERE id = ?1");
    Ok(tx.query_row(&sql, params![id], map_task_row).optional()?)
}

fn rows(
    tx: &rusqlite::Transaction,
    sql: &str,
    task: &str,
    made: &str,
) -> Result<Vec<Vec<Cell>>, ApiError> {
    let mut stmt = tx.prepare_cached(sql)?;
    let columns = stmt.column_count();
    let rows = stmt.query_map(params![task, made], |r| {
        (0..columns).map(|i| r.get(i)).collect()
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
