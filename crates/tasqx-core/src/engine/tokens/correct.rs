//! `token.add` with `correct`: the caller's own count, replaced (D375).

use super::reporter::{self_reports, Reported};
use super::*;

/// The idempotency keys a row answers to, kept in its `extra` (#221).
///
/// A count holds the one it was sent with. A corrected count also takes over
/// the keys of what it replaced: a late retry of the wrong count would add it
/// again otherwise. `corrected` are the keys of corrections alone, because a
/// correction may be sent with the key of the count it corrects.
///
/// `extra` stays in this store. So it also holds, under `replaced`, the whole
/// `extra` of each count it replaced: `undo` gives that back, also from under
/// more than one correction, and the event, which an export carries, must not
/// have a key in it.
#[derive(Default)]
pub(in crate::engine) struct Keys {
    added: Vec<String>,
    corrected: Vec<String>,
}

impl Keys {
    /// The `extra` of a plain count.
    pub(super) fn of_count(key: &str) -> String {
        json!({ "idempotency_key": key }).to_string()
    }

    fn read(extra: &str) -> Keys {
        Keys::of(&serde_json::from_str(extra).unwrap_or(Value::Null))
    }

    fn of(v: &Value) -> Keys {
        let list = |key: &str| -> Vec<String> {
            let all = v[key].as_array().into_iter().flatten();
            all.filter_map(|k| k.as_str().map(String::from)).collect()
        };
        let mut added = list("added");
        added.extend(v["idempotency_key"].as_str().map(String::from));
        Keys {
            added,
            corrected: list("corrected"),
        }
    }

    fn write(&self) -> Option<Value> {
        let none = self.added.is_empty() && self.corrected.is_empty();
        (!none).then(|| json!({ "added": self.added, "corrected": self.corrected }))
    }

    /// The `extra` of a correction sent with `key` that replaces `old`.
    fn of_correction(key: Option<&str>, old: &[Reported]) -> Option<String> {
        let mut all = Keys::default();
        let mut replaced = json!({});
        for r in old {
            let own = serde_json::from_str(r.extra.as_deref().unwrap_or_default());
            let own: Value = own.unwrap_or(Value::Null);
            let keys = Keys::of(&own);
            if let (Some(id), false) = (r.measurement["id"].as_str(), own.is_null()) {
                replaced[id] = own;
            }
            all.added.extend(keys.added);
            all.corrected.extend(keys.corrected);
        }
        all.corrected.extend(key.map(String::from));
        let mut extra = all.write()?;
        extra["replaced"] = replaced;
        Some(extra.to_string())
    }

    /// The `extra` that count `id` had before the correction with `extra`
    /// replaced it.
    pub(in crate::engine) fn before(extra: Option<&str>, id: &str) -> Option<String> {
        let v: Value = serde_json::from_str(extra?).ok()?;
        let own = &v["replaced"][id];
        (!own.is_null()).then(|| own.to_string())
    }

    fn answer(&self, key: &str, correct: bool) -> bool {
        let has = |keys: &[String]| keys.iter().any(|k| k == key);
        has(&self.corrected) || (!correct && has(&self.added))
    }
}

/// The count on `task_id` that a call with `key` already wrote, if any.
pub(super) fn replayed(
    tx: &Transaction,
    task_id: &str,
    key: &str,
    correct: bool,
) -> Result<Option<Value>, ApiError> {
    let mut stmt = tx.prepare(&format!(
        "SELECT extra, {TOKEN_COLS} FROM token_usage \
         WHERE task_id = ?1 AND extra IS NOT NULL ORDER BY id"
    ))?;
    let mut rows = stmt.query(params![task_id])?;
    while let Some(row) = rows.next()? {
        if Keys::read(&row.get::<_, String>(0)?).answer(key, correct) {
            return Ok(Some(measurement_from_row(row, 1)?));
        }
    }
    Ok(None)
}

/// Replace every count `who` reported on `task` by `usage`, and log both.
/// Answers the new measurement, the ones it replaced and, when there are any,
/// those it left because nothing says who reported them.
///
/// It keeps the latest `created` among those it replaces: a report over a period
/// counts a measurement by that instant, and this is spend from before now.
pub(super) fn correct(
    tx: &Transaction,
    task: &Task,
    who: &str,
    key: Option<&str>,
    mut usage: NewTokenUsage,
) -> Result<Value, ApiError> {
    let (own, others): (Vec<_>, Vec<_>) = self_reports(tx, &task.id)?
        .into_iter()
        .partition(|r| r.by.as_deref() == Some(who));
    let Some(created) = latest(&own) else {
        return Err(nothing_to_correct(task, who, &others));
    };
    usage.extra = Keys::of_correction(key, &own);
    let id = crate::clock::uuid_v7().to_string();
    let measurement = insert_measurement(tx, &task.id, (&id, created), &usage)?;
    let replaced: Vec<&Value> = own.iter().map(|r| &r.measurement).collect();
    let mut payload = reported_by(&measurement, Some(who));
    payload["replaced"] = json!(replaced);
    payload["task"] = json!(task.id);
    for old in &replaced {
        tx.execute(
            "DELETE FROM token_usage WHERE id = ?1",
            params![old["id"].as_str()],
        )?;
    }
    insert_event(tx, Entity::Task, &task.id, "token.correct", &payload)?;
    let mut out = json!({
        "short_id": task.short_id, "measurement": measurement, "replaced": replaced,
    });
    let unknown = others.iter().filter(|r| r.by.is_none());
    let unknown: Vec<&Value> = unknown.map(|r| &r.measurement).collect();
    if !unknown.is_empty() {
        out["holder_unknown"] = json!(unknown);
    }
    Ok(out)
}

/// The latest `created` among `counts`. As instants: the text sorts a fraction
/// of a second before the whole one (D142).
fn latest(counts: &[Reported]) -> Option<&str> {
    let all = counts
        .iter()
        .filter_map(|r| r.measurement["created"].as_str());
    all.max_by_key(|at| parse_ts(at))
}

/// Why there is nothing to correct, and what the caller can do. Adding the count
/// after all would leave the sum that the caller wanted to be rid of.
fn nothing_to_correct(task: &Task, who: &str, others: &[Reported]) -> ApiError {
    let mut named: Vec<&str> = others.iter().filter_map(|r| r.by.as_deref()).collect();
    named.sort_unstable();
    named.dedup();
    let mut text = format!(
        "`{who}` reported no token count on #{}, so there is nothing to correct; nothing was \
         recorded.",
        task.short_id
    );
    if !named.is_empty() {
        text.push_str(&format!(
            " There are counts by `{}`: if that was you, name it as the `actor` (`--holder` on \
             the command line).",
            named.join("`, `")
        ));
    }
    let unnamed = others.iter().filter(|r| r.by.is_none());
    let ids: Vec<&str> = unnamed
        .filter_map(|r| r.measurement["id"].as_str())
        .collect();
    if !ids.is_empty() {
        text.push_str(&format!(
            " Nothing says who reported {}: a person can take that away with `tasqx api` and \
             token.remove.",
            ids.join(", ")
        ));
    }
    if others.is_empty() {
        text.push_str(" Leave `correct` out to add a count.");
    }
    ApiError::conflict(text)
}
