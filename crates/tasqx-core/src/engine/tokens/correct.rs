//! `token.add` with `correct`: the caller's own count, replaced (D375).

use super::reporter::{self_reports, Reported};
use super::*;
use serde_json::Map;

/// The idempotency keys a row answers to, kept in its `extra` (#221).
///
/// A count holds the one it was sent with. A corrected count also takes over
/// the keys of what it replaced: a late retry of the wrong count would add it
/// again otherwise. `corrected` are the keys of corrections alone, because a
/// correction may be sent with the key of the count it corrects.
///
/// `extra` stays in this store. So a correction's also holds, under `replaced`,
/// what `undo` needs and the event, which an export carries, must not have: the
/// keys of every count that went before it, by id. That map is flat, and each
/// entry has only what came with that count, so it grows by one per correction.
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

    /// What an `extra` holds. One that cannot be read is an error: taken for no
    /// keys, a retry would count twice.
    fn read(extra: Option<&str>) -> Result<Value, ApiError> {
        let Some(extra) = extra else {
            return Ok(Value::Null);
        };
        serde_json::from_str(extra).map_err(|e| {
            ApiError::internal(format!(
                "the idempotency keys of a token count cannot be read ({e}), so nobody can tell \
                 whether this one was counted before"
            ))
        })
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

    fn extend(&mut self, more: Keys) {
        self.added.extend(more.added);
        self.corrected.extend(more.corrected);
    }

    /// The `extra` of a correction, with the counts that went before it.
    fn write(&self, replaced: &Map<String, Value>) -> Option<String> {
        let none = self.added.is_empty() && self.corrected.is_empty();
        let extra =
            json!({ "added": self.added, "corrected": self.corrected, "replaced": replaced });
        (!none).then(|| extra.to_string())
    }

    /// What came with the count of `extra` itself, without what it took over.
    fn own(extra: &Value) -> Value {
        if !is_correction(extra) {
            return extra.clone();
        }
        let (mut own, before) = (Keys::of(extra), Keys::of_all(&replaced_by(extra)));
        own.added.retain(|key| !before.added.contains(key));
        own.corrected.retain(|key| !before.corrected.contains(key));
        json!({ "added": own.added, "corrected": own.corrected })
    }

    fn of_all(counts: &Map<String, Value>) -> Keys {
        let mut all = Keys::default();
        for count in counts.values() {
            all.extend(Keys::of(count));
        }
        all
    }

    /// The `extra` of a correction sent with `key` that replaces `old`.
    fn of_correction(key: Option<&str>, old: &[Reported]) -> Result<Option<String>, ApiError> {
        let mut all = Keys::default();
        let mut replaced = Map::new();
        for r in old {
            let extra = Keys::read(r.extra.as_deref())?;
            all.extend(Keys::of(&extra));
            replaced.extend(replaced_by(&extra));
            if let (Some(id), false) = (r.measurement["id"].as_str(), extra.is_null()) {
                replaced.insert(id.to_string(), Keys::own(&extra));
            }
        }
        all.corrected.extend(key.map(String::from));
        Ok(all.write(&replaced))
    }

    /// The `extra` that count `id` had before the correction with `extra`
    /// replaced it, together with the others in `gone`.
    pub(in crate::engine) fn before(
        extra: Option<&str>,
        id: &str,
        gone: &[Value],
    ) -> Result<Option<String>, ApiError> {
        let mut earlier = replaced_by(&Keys::read(extra)?);
        let own = earlier.get(id).cloned().unwrap_or(Value::Null);
        if !is_correction(&own) {
            return Ok((!own.is_null()).then(|| own.to_string()));
        }
        for count in gone {
            earlier.remove(count["id"].as_str().unwrap_or_default());
        }
        let mut keys = Keys::of_all(&earlier);
        keys.extend(Keys::of(&own));
        Ok(keys.write(&earlier))
    }

    fn answer(&self, key: &str, correct: bool) -> bool {
        let has = |keys: &[String]| keys.iter().any(|k| k == key);
        has(&self.corrected) || (!correct && has(&self.added))
    }
}

/// A plain count has only the key it was sent with.
fn is_correction(extra: &Value) -> bool {
    extra["corrected"].is_array()
}

/// The counts that went before a correction, by id.
fn replaced_by(extra: &Value) -> Map<String, Value> {
    extra["replaced"].as_object().cloned().unwrap_or_default()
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
        let extra: Option<String> = row.get(0)?;
        if Keys::of(&Keys::read(extra.as_deref())?).answer(key, correct) {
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
    usage.extra = Keys::of_correction(key, &own)?;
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
