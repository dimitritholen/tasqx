//! The two copies of one occurrence: finding a pair, and reading what each holds.

use super::*;

/// The lowest two ids of the first group holding more than one task.
pub(super) fn next_pair(tx: &Transaction) -> Result<Option<(String, String)>, ApiError> {
    let group: Option<String> = tx
        .query_row(
            "SELECT group_concat(id, ' ' ORDER BY id) FROM tasks WHERE spawned_from IS NOT NULL \
             GROUP BY spawned_from, due, scheduled HAVING count(*) > 1 \
             ORDER BY spawned_from, due, scheduled LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(group.map(|g| {
        let mut ids = g.split(' ');
        let kept = ids.next().unwrap_or_default().to_string();
        let dropped = ids.next().unwrap_or_default().to_string();
        (kept, dropped)
    }))
}

/// The fields of one copy the fold reads.
pub(super) struct Copy {
    pub(super) short_id: i64,
    pub(super) status: String,
    pub(super) completed: Option<String>,
    pub(super) active_since: Option<String>,
    pub(super) tracked: i64,
    pub(super) adjustment: i64,
    pub(super) delivered: Option<String>,
    pub(super) parent: Option<String>,
    pub(super) modified: String,
}

pub(super) fn read_copy(tx: &Transaction, id: &str) -> Result<Copy, ApiError> {
    Ok(tx.query_row(
        "SELECT short_id, status, completed, active_since, tracked_seconds, \
         tracked_adjustment_seconds, delivered_annotation_id, spawned_from, modified \
         FROM tasks WHERE id = ?1",
        params![id],
        |r| {
            Ok(Copy {
                short_id: r.get(0)?,
                status: r.get(1)?,
                completed: r.get(2)?,
                active_since: r.get(3)?,
                tracked: r.get(4)?,
                adjustment: r.get(5)?,
                delivered: r.get(6)?,
                parent: r.get(7)?,
                modified: r.get(8)?,
            })
        },
    )?)
}

/// One copy's log: its task events here (bar `import`, which no export
/// carries) and every event the document carried for it. An event the
/// document names that this store already held under the other copy was
/// skipped by the event pass, so the document's list is what says this copy
/// saw it.
pub(super) fn copy_log(
    tx: &Transaction,
    task: &str,
    payload_events: &HashMap<String, Vec<field_merge::LoggedEvent>>,
) -> Result<Vec<field_merge::LoggedEvent>, ApiError> {
    let mut stmt = tx.prepare(
        "SELECT id, op, payload, ts FROM events \
         WHERE entity = ?1 AND entity_id = ?2 AND op <> 'import'",
    )?;
    let rows = stmt.query_map(params![Entity::Task.as_str(), task], |r| {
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
    let mut log: Vec<field_merge::LoggedEvent> = rows.collect::<Result<_, _>>()?;
    let held: HashSet<String> = log.iter().map(|e| e.id.clone()).collect();
    for ev in payload_events.get(task).into_iter().flatten() {
        if !held.contains(&ev.id) {
            log.push(field_merge::LoggedEvent {
                id: ev.id.clone(),
                op: ev.op.clone(),
                payload: ev.payload.clone(),
                ts: ev.ts.clone(),
            });
        }
    }
    Ok(log)
}
