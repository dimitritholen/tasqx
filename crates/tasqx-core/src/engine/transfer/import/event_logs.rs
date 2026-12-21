//! The event logs a merge compares: this store's and the document's.

use super::*;

impl Engine {
    /// This store's own log for task `id`: every task event except the ones
    /// this import just added (`fresh`), which belong to the payload's side,
    /// and its `import` events, which `store.export` never carries — so the
    /// store's log reads exactly as the other machine will read it, and the
    /// two directions of a merge see the same two logs.
    pub(super) fn stored_task_events(
        tx: &rusqlite::Transaction,
        id: &str,
        fresh: &HashSet<String>,
    ) -> Result<Vec<field_merge::LoggedEvent>, ApiError> {
        let mut stmt = tx.prepare(
            "SELECT id, op, payload, ts FROM events \
             WHERE entity = 'task' AND entity_id = ?1 AND op <> 'import'",
        )?;
        let rows = stmt.query_map(params![id], |r| {
            Ok(field_merge::LoggedEvent {
                id: r.get(0)?,
                op: r.get(1)?,
                payload: r
                    .get::<_, Option<String>>(2)?
                    .and_then(|p| serde_json::from_str(&p).ok())
                    .unwrap_or(Value::Null),
                ts: r.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for ev in rows {
            let ev = ev?;
            if !fresh.contains(&ev.id) {
                out.push(ev);
            }
        }
        Ok(out)
    }

    /// D197: every `entity` event this store holds, as `(entity_id, event)`.
    pub(super) fn stored_entity_events(
        tx: &rusqlite::Transaction,
        entity: Entity,
    ) -> Result<Vec<(String, field_merge::LoggedEvent)>, ApiError> {
        let mut stmt =
            tx.prepare("SELECT id, entity_id, op, payload, ts FROM events WHERE entity = ?1")?;
        let rows = stmt.query_map(params![entity.as_str()], |r| {
            Ok((
                r.get::<_, String>(1)?,
                field_merge::LoggedEvent {
                    id: r.get(0)?,
                    op: r.get(2)?,
                    payload: r
                        .get::<_, Option<String>>(3)?
                        .and_then(|p| serde_json::from_str(&p).ok())
                        .unwrap_or(Value::Null),
                    ts: r.get(4)?,
                },
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// D197: the payload's `entity` events as `(entity_id, event)`, read
/// tolerantly — the events pass refuses a malformed one by name, in the same
/// transaction, so one skipped here never reaches a commit.
pub(super) fn payload_entity_events(
    p: &Value,
    entity: Entity,
) -> Vec<(String, field_merge::LoggedEvent)> {
    let text = |ev: &Value, key: &str| ev[key].as_str().map(str::to_string);
    p["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|ev| ev["entity"] == entity.as_str())
        .filter_map(|ev| {
            Some((
                text(ev, "entity_id")?,
                field_merge::LoggedEvent {
                    id: text(ev, "id")?,
                    op: text(ev, "op")?,
                    payload: ev["payload"].clone(),
                    ts: text(ev, "ts")?,
                },
            ))
        })
        .collect()
}

/// D197: the union of two logs, one row per event id, the store's copy
/// first — the rule the events pass's `INSERT OR IGNORE` applies.
pub(super) fn union_log(
    store: Vec<(String, field_merge::LoggedEvent)>,
    payload: Vec<(String, field_merge::LoggedEvent)>,
) -> Vec<(String, field_merge::LoggedEvent)> {
    let mut seen: HashSet<String> = store.iter().map(|(_, e)| e.id.clone()).collect();
    let mut out = store;
    out.extend(
        payload
            .into_iter()
            .filter(|(_, e)| seen.insert(e.id.clone())),
    );
    out
}
