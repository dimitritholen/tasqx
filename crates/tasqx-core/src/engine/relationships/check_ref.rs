//! Which check a call names, and the refusal that lists the ones there are.

use super::annotation_ref::first_words;
use super::*;

/// Which check a `check.set` / `check.remove` call names (#624).
pub(in crate::engine) enum CheckRef {
    Id(String),
    /// 1-based, in the order `task.get` and the card list the checks — NOT the
    /// stored `position` column, which keeps its gaps after a removal.
    Position(i64),
}

/// Read `check_id` or `position` — exactly one — before the transaction opens.
pub(super) fn check_ref(p: &Value) -> Result<CheckRef, ApiError> {
    match (opt_str_nonempty(p, "check_id")?, opt_i64(p, "position")?) {
        (Some(id), None) => Ok(CheckRef::Id(id)),
        (None, Some(n)) if n >= 1 => Ok(CheckRef::Position(n)),
        (None, Some(n)) => Err(ApiError::bad_request(format!(
            "`position` is 1-based, as task.get lists the checks (got {n})"
        ))),
        _ => Err(ApiError::bad_request(
            "name the check by exactly one of `check_id` or `position` (1-based, in the order \
             task.get lists them)",
        )),
    }
}

/// The id of the check `named` on `task`, or a `not_found` listing the checks
/// the task really has. The `task_id` scope is the D113 shape: naming another
/// task's check answers `not_found` rather than reaching across tasks.
pub(in crate::engine) fn check_id_on(
    conn: &Connection,
    task: &Task,
    named: CheckRef,
) -> Result<String, ApiError> {
    let (found, what) = match named {
        CheckRef::Id(id) => (
            conn.query_row(
                "SELECT id FROM checks WHERE id = ?1 AND task_id = ?2",
                params![id, task.id],
                |r| r.get(0),
            )
            .optional()?,
            id,
        ),
        CheckRef::Position(n) => (
            conn.query_row(
                "SELECT id FROM checks WHERE task_id = ?1 ORDER BY position LIMIT 1 OFFSET ?2",
                params![task.id, n - 1],
                |r| r.get(0),
            )
            .optional()?,
            format!("at position {n}"),
        ),
    };
    match found {
        Some(id) => Ok(id),
        None => Err(no_such_check(conn, task, &what)?),
    }
}

/// #624: `task #589 has no check 01a0…` cost a whole `task.get` to recover
/// from a one-character typo. A task carries a handful of checks, so the
/// refusal lists them all — position, id, first words — and the retry is one
/// call. Shared with `task.done`'s `checks_passed`, which refuses the same way.
pub(in crate::engine) fn no_such_check(
    conn: &Connection,
    task: &Task,
    what: &str,
) -> Result<ApiError, ApiError> {
    let mut stmt =
        conn.prepare("SELECT id, body FROM checks WHERE task_id = ?1 ORDER BY position")?;
    let rows: Vec<(String, String)> = stmt
        .query_map(params![task.id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let listed = if rows.is_empty() {
        "it has no checks".to_string()
    } else {
        let rows: Vec<String> = rows
            .iter()
            .enumerate()
            .map(|(i, (id, body))| format!("{}. {id} \"{}\"", i + 1, first_words(body)))
            .collect();
        format!(
            "its checks are: {} — name one by `check_id` or by `position`",
            rows.join(", ")
        )
    };
    Ok(ApiError::not_found(
        format!("task #{} has no check {what}; {listed}", task.short_id),
        None,
    ))
}
