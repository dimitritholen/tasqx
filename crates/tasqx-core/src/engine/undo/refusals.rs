//! Why `undo` does not take a step back, in words.

use super::change::Change;
use super::log::first_step;
use super::*;
use crate::datetime::local_day::clock::stamp_said;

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
    let why = format!("undoing step {step} would undo that too");
    stands_on(tx, change, (step, later), &why)
}

/// The refusal of a redo over what somebody else changed since the undo.
pub(super) fn later_change(
    tx: &Transaction,
    change: &Change,
    step: i64,
    later: &Change,
) -> ApiError {
    let why = format!("a redo of step {step} would overwrite that");
    stands_on(tx, change, (step, later), &why)
}

fn stands_on(
    tx: &Transaction,
    change: &Change,
    (step, later): (i64, &Change),
    why: &str,
) -> ApiError {
    let on = way_back::fill(tx, &change.entity_id, &Value::Null, "#<ref>");
    let who = match (later.step, &later.actor) {
        (Some(n), Some(actor)) if actor == storage::PERSON => format!("step {n}"),
        (Some(n), Some(actor)) => format!("step {n}, by {actor},"),
        _ => "a sync, an import or an older tasqx".to_string(),
    };
    let mut e = ApiError::conflict(format!(
        "{who} later changed what step {step} changed on {on} (`{}`, then `{}`), so {why}. \
         Nothing was changed.",
        change.op, later.op
    ));
    e.data = Some(json!({ "step": later.step }));
    e
}

/// A refusal always names the task, also one that comes from a check that knows
/// of no task, such as that of an archived project.
pub(super) fn naming(task: &Task, why: String) -> String {
    let id = format!("#{}", task.short_id);
    let mut words = why.split(|c: char| c != '#' && !c.is_ascii_alphanumeric());
    match words.any(|word| word == id) {
        true => why,
        false => format!("{id} {}: {why}", task.title),
    }
}

/// The refusal for an op outside [`UNDOABLE_OPS`], carrying the op's own reason
/// and the set that IS undoable.
///
/// `conflict` (exit 5) and not `bad_request`: the caller's request was
/// well-formed — `tasqx undo` takes no arguments and there is nothing they could
/// have spelled differently. What refuses it is the state the store happens to
/// be in, which is exactly what exit 5 means here.
pub(super) fn not_undoable(op: &str, event_ts: &str, step: i64) -> String {
    let reason = NOT_UNDOABLE
        .iter()
        .find(|(known, _)| *known == op)
        .map(|(_, why)| (*why).to_string())
        // Reachable on a store written by a NEWER tasqx (D12: a newer export
        // must stay readable), which can carry ops this build has never seen.
        // Inventing an inverse for one of those is the corruption this whole
        // closed set exists to prevent, so an unknown op refuses and says so.
        .unwrap_or_else(|| {
            format!(
                "`{op}` is not an operation this build knows how to reverse at all — a store \
                 written by a newer tasqx can carry ops this one has never seen, and guessing an \
                 inverse for one is how an undo corrupts a store."
            )
        });
    format!(
        "step {step} holds `{op}` (at {}), and `undo` will not reverse it. {reason} `undo` reverses exactly these operations and nothing else: {}.",
        stamp_said(event_ts),
        UNDOABLE_OPS.join(", ")
    )
}
