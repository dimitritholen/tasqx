//! A corrected token count.

use super::*;
use crate::engine::tokens::restore_measurement;

/// Take back a `token.correct` (D375): its count goes, and every count it
/// replaced comes back as it was.
///
/// Exact, as the payload has each replaced row whole: its id, its `created` and
/// its idempotency key. Refuses when the count that the correction wrote is not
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
    let gone = tx.execute(
        "DELETE FROM token_usage WHERE id = ?1 AND task_id = ?2",
        params![id, task.id],
    )?;
    if gone == 0 {
        return Err(refused(&format!(
            "the corrected token count on #{} is no longer there, so the counts it replaced \
             cannot take its place again.",
            task.short_id
        )));
    }
    for m in replaced {
        restore_measurement(tx, &task.id, m).map_err(|e| refused(&e.message))?;
    }
    Ok(json!({ "removed": id, "tokens": replaced }))
}
