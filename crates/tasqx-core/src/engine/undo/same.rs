//! Whether a redo wrote what the step had written (D394).

use super::change::Change;
use super::log::Log;
use super::*;

/// What a second run cannot have in common with the first: when it happened, how
/// long a clock ran until then, and the ids that are made then. A field that is not here has to be the same, so
/// one that is added later leads to a refusal until somebody looks at it.
const NEW_EACH_TIME: &[(&str, &[&str])] = &[
    ("start", &["interval_started"]),
    ("stop", &["interval_started", "tracked"]),
    ("done", &["interval_started", "completed", "claim"]),
    ("cancel", &["interval_started", "interval", "claim"]),
    ("modify", &["claim"]),
    // The undo took the text out of the log.
    ("annotation.add", &["id", "body", "redacted"]),
    // `added` has the ones that the task did not have yet.
    ("tag.add", &["tags"]),
];

/// Refuse unless step `made` wrote the events of `step` again: the same
/// operations, on the same tasks, in the same order, with the same values.
pub(super) fn require_same(tx: &Transaction, step: i64, made: i64) -> Result<(), ApiError> {
    let log = Log::since(tx, step)?;
    let (before, now) = (log.of(step), log.of(made));
    let mut each = 0..before.len().max(now.len());
    let Some(i) = each.find(|&i| before.get(i).map(wrote) != now.get(i).map(wrote)) else {
        return Ok(());
    };
    let (change, what) = match (before.get(i), now.get(i)) {
        (Some(old), Some(new)) if (&old.op, &old.entity_id) == (&new.op, &new.entity_id) => {
            (new, "would come out differently now")
        }
        (_, Some(new)) => (new, "would happen too, which the step did not do"),
        (old, None) => (old.unwrap_or(&now[0]), "would not happen this time"),
    };
    let on = way_back::fill(tx, &change.entity_id, &Value::Null, "#<ref>");
    Err(ApiError::conflict(format!(
        "`{}` on {on} {what}. Nothing was changed.",
        change.op
    )))
}

/// The operation, its task, the next occurrence that it made and the values that
/// count.
fn wrote(change: &Change) -> (&str, &str, Option<Value>, Value) {
    let (op, task) = (change.op.as_str(), change.entity_id.as_str());
    let spawned = change.spawn.as_ref().map(|next| one_waiting(&next.payload));
    let mut payload = one_waiting(&change.payload);
    if op == "add" {
        // The redo of an `add` is a `reopen`, which has the status alone.
        return (op, task, spawned, payload["status"].take());
    }
    let new = NEW_EACH_TIME.iter().find(|(known, _)| *known == op);
    for field in new.map_or(&[][..], |(_, fields)| fields) {
        payload.as_object_mut().and_then(|p| p.remove(*field));
    }
    for (field, asked) in payload.as_object_mut().into_iter().flatten() {
        // `after` has what came of the words that were asked for, as `tomorrow`.
        if op == "modify" && !["before", "after", "tracked"].contains(&field.as_str()) {
            *asked = Value::Null;
        }
    }
    // A modify that cancelled a running task: `after` has the time until then in it.
    if op == "modify" && payload["before"]["active_since"].is_string() {
        payload["before"]["active_since"] = json!(true);
        payload["after"]["tracked_seconds"] = Value::Null;
    }
    (op, task, spawned, payload)
}

/// `payload` with one name for a task that is ready and one that waits: a store
/// holds either name for both, and the dates say which it is.
fn one_waiting(payload: &Value) -> Value {
    let mut payload = payload.clone();
    for at in ["/status", "/from", "/before/status"] {
        if let Some(status) = payload.pointer_mut(at).filter(|s| **s == "backlog") {
            *status = json!("pending");
        }
    }
    payload
}
