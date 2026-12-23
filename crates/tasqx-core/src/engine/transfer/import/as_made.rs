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
pub(super) fn is_as_made(
    tx: &rusqlite::Transaction,
    id: &str,
    from: &str,
) -> Result<bool, ApiError> {
    let (Some(o), Some(r)) = (task(tx, id)?, task(tx, from)?) else {
        return Ok(false);
    };
    if !same_fields(&o, &r) || task_tags(tx, id)? != task_tags(tx, from)? {
        return Ok(false);
    }
    for (copied, held) in COPIED {
        if rows(tx, copied, from, &o.created)? != rows(tx, held, id, &o.created)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn same_fields(o: &Task, r: &Task) -> bool {
    let (Some(rule), Some(made)) = (r.recurrence.as_deref(), parse_ts(&o.created)) else {
        return false;
    };
    // A rule that no longer gives a date is an edit as well.
    let Ok(dates) = NextDates::of(r, rule, made) else {
        return false;
    };
    let copied = |t: &Task| {
        let texts = [&t.project, &t.estimate, &t.recurrence].map(Clone::clone);
        (t.title.clone(), t.priority, texts, t.budget_tokens)
    };
    copied(o) == copied(r)
        && (&o.due, &o.scheduled) == (&dates.due, &dates.scheduled)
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
