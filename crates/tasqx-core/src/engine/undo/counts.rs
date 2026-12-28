//! A corrected token count.

use super::*;
use crate::engine::tokens::{restore_measurement, Keys};

/// Take back a `token.correct` (D375): its count goes, and every count it
/// replaced comes back as it was.
///
/// Exact, as the payload has each replaced count whole, with its id and its
/// `created`, and the corrected row has their idempotency keys. Refuses when the count that the correction wrote is not
/// there, because the counts it replaced would then add to whatever took its
/// place.
pub(super) fn revert_token_correct(
    tx: &Transaction,
    task: &Task,
    payload: &Value,
) -> Result<Value, ApiError> {
    let refused = |what: &str| ApiError::conflict(format!("{what} Nothing was changed."));
    let (Some(id), Some(replaced)) = (payload["id"].as_str(), payload["replaced"].as_array())
    else {
        return Err(refused(
            "this `token.correct` event does not carry its count's `id` and the counts it \
             `replaced`.",
        ));
    };
    let gone: Option<Option<String>> = tx
        .query_row(
            "DELETE FROM token_usage WHERE id = ?1 AND task_id = ?2 RETURNING extra",
            params![id, task.id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(extra) = gone else {
        return Err(refused(&format!(
            "the corrected token count on #{} is no longer there, so the counts it replaced \
             cannot take its place again.",
            task.short_id
        )));
    };
    for m in replaced {
        let id = m["id"].as_str().unwrap_or_default();
        let keys = Keys::before(extra.as_deref(), id, replaced)?;
        restore_measurement(tx, &task.id, m, keys).map_err(|e| refused(&e.message))?;
    }
    Ok(json!({ "removed": id, "tokens": replaced }))
}

/// The `expected_rev` guard of `event.revert`. A count does not move the
/// revision, so the revision cannot say whether this correction is the one that
/// the caller saw, and it is not taken back on a guess (D375).
pub(super) fn guard_rev(counted: bool, expected: Option<i64>, task: &Task) -> Result<(), ApiError> {
    if expected.is_some() && counted {
        return Err(ApiError::conflict(format!(
            "this step has a correction of the token count on #{}. A count does not \
             change `_rev`, so `expected_rev` cannot tell whether somebody corrected it again \
             since you looked; nothing was undone. To undo it, leave `expected_rev` out.",
            task.short_id
        )));
    }
    crate::engine::task::guard_rev(expected, task)
}
