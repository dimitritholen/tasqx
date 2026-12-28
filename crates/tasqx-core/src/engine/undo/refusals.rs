//! Why `undo` does not take a step back, in words.

use super::change::Change;
use super::log::first_step;
use super::*;

/// Why there is no step to take back at all.
pub(super) fn nothing_left(tx: &Transaction) -> ApiError {
    let first = first_step(tx).ok().flatten().unwrap_or(i64::MAX);
    let sql = "SELECT EXISTS(SELECT 1 FROM events WHERE step IS NULL AND rowid < ?1), \
               EXISTS(SELECT 1 FROM events)";
    let read = tx.query_row(sql, [first], |r| Ok((r.get(0)?, r.get(1)?)));
    let why = match read.unwrap_or((false, true)) {
        (_, false) => "this store's event log is empty",
        (true, _) => {
            "what is left has no step number, because a sync, an import or a tasqx from before \
             the steps wrote it"
        }
        (false, _) => "every step of yours is undone",
    };
    ApiError::not_found(format!("there is nothing to undo — {why}"), None)
}

/// The refusal of a step that a later change stands on: names both, and the task.
pub(super) fn in_the_way(tx: &Transaction, change: &Change, step: i64, later: &Change) -> ApiError {
    let on = way_back::fill(tx, &change.entity_id, &Value::Null, "#<ref>");
    let who = match (later.step, &later.actor) {
        (Some(n), Some(actor)) if actor == storage::PERSON => format!("step {n}"),
        (Some(n), Some(actor)) => format!("step {n}, by {actor},"),
        _ => "a sync, an import or an older tasqx".to_string(),
    };
    let mut e = ApiError::conflict(format!(
        "{who} later changed what step {step} changed on {on} (`{}`, then `{}`), so undoing \
         step {step} would undo that too. Nothing was changed.",
        change.op, later.op
    ));
    e.data = Some(json!({ "step": later.step }));
    e
}
