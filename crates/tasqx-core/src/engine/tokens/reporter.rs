//! Who reported a count (D375).
//!
//! The row has no column for it: the event that recorded the count names its
//! `actor`, and the events go along with an export and a sync.

use super::*;
use crate::engine::recur_dedupe::original_id;
use crate::tokens::SOURCE_SELF_REPORT;

/// The payload of a token event that records `measurement`: the count, and who gave
/// it. A call without an `actor` is the shell's, as with a claim (D236).
pub(super) fn reported_by(measurement: &Value, actor: Option<&str>) -> Value {
    let mut payload = measurement.clone();
    payload["actor"] = json!(actor.unwrap_or(task::SHELL_HOLDER));
    payload
}

/// One self-reported count on a task.
pub(super) struct Reported {
    /// The measurement object.
    pub(super) measurement: Value,
    /// The keys it answers to, for this store alone.
    pub(super) extra: Option<String>,
    /// `None` when its event does not say, as before D375.
    pub(super) by: Option<String>,
}

/// Every self-reported count on `task_id`, oldest first.
pub(super) fn self_reports(tx: &Transaction, task_id: &str) -> Result<Vec<Reported>, ApiError> {
    let by = reporters(tx, task_id)?;
    let mut stmt = tx.prepare(&format!(
        "SELECT extra, {TOKEN_COLS} FROM token_usage \
         WHERE task_id = ?1 AND source = ?2 ORDER BY id"
    ))?;
    let rows = stmt.query_map(params![task_id, SOURCE_SELF_REPORT], |r| {
        Ok((r.get(0)?, measurement_from_row(r, 1)?))
    })?;
    rows.map(|row| {
        let (extra, measurement) = row?;
        let id = original_id(measurement["id"].as_str().unwrap_or_default(), task_id);
        Ok(Reported {
            by: by.get(&id).cloned(),
            measurement,
            extra,
        })
    })
    .collect()
}

/// The reporter of each count in the log of `task_id`, by the id the count had
/// before any fold moved it (D191).
fn reporters(tx: &Transaction, task_id: &str) -> Result<HashMap<String, String>, ApiError> {
    let mut stmt = tx.prepare(
        "SELECT op, payload FROM events WHERE entity = 'task' AND entity_id = ?1 \
         AND op IN ('token.add', 'token.correct', 'done')",
    )?;
    let rows = stmt.query_map(params![task_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
    })?;
    let mut by = HashMap::new();
    for row in rows {
        let (op, payload) = row?;
        let payload: Value = payload
            .and_then(|p| serde_json::from_str(&p).ok())
            .unwrap_or(Value::Null);
        let (id, actor) = match op.as_str() {
            "done" => (&payload["tokens"]["id"], &payload["tokens_by"]),
            _ => (&payload["id"], &payload["actor"]),
        };
        if let (Some(id), Some(actor)) = (id.as_str(), actor.as_str()) {
            by.insert(original_id(id, task_id), actor.to_string());
        }
    }
    Ok(by)
}
