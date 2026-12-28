//! The reads of the store that the scan and the recompute share.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::engine::Engine;
use crate::error::ApiError;
use crate::storage::NOT_UNDONE;
use crate::tokens::SOURCE_SELF_REPORT;

#[cfg(test)]
mod tests;

/// The sample ids each task's attribution(s) consumed, read from every
/// `tokens.attributed` payload (all markers, not just the latest: a reopen +
/// re-complete can bank twice, and each banked id stays consumed forever).
/// Shared by the live pending build (`pending_with_sessions`, where it feeds
/// `consumed_sample_ids`) and the D50 Decision 3 recompute
/// (`Engine::token_recompute`, which rebuilds these claims in marker order) —
/// both must read the same record or the migration and the live tick disagree
/// about what is banked. Markers written before sample ids were persisted
/// carry no claim here; that residual is exactly what the recompute closes.
pub(crate) fn consumed_sample_ids_by_task(
    engine: &Engine,
) -> Result<HashMap<String, Vec<String>>, ApiError> {
    let mut stmt = engine.conn().prepare(
        "SELECT entity_id, payload FROM events \
         WHERE op = 'tokens.attributed' AND payload LIKE '%sample_ids%'",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
    })?;
    let mut consumed: HashMap<String, Vec<String>> = HashMap::new();
    for r in rows {
        let (task_id, payload) = r?;
        let ids: Vec<String> = payload
            .as_deref()
            .and_then(|p| serde_json::from_str::<Value>(p).ok())
            .and_then(|v| {
                v.get("sample_ids").and_then(Value::as_array).map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
            })
            .unwrap_or_default();
        if !ids.is_empty() {
            consumed.entry(task_id).or_default().extend(ids);
        }
    }
    Ok(consumed)
}

/// The latest `tokens.attributed` rowid per task.
pub(super) fn latest_attributed_rowids(
    conn: &rusqlite::Connection,
) -> Result<HashMap<String, i64>, ApiError> {
    let mut stmt = conn.prepare(
        "SELECT entity_id, MAX(rowid) FROM events \
         WHERE op = 'tokens.attributed' GROUP BY entity_id",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    let mut map = HashMap::new();
    for r in rows {
        let (id, rowid) = r?;
        map.insert(id, rowid);
    }
    Ok(map)
}

/// The tasks that carry a stored self-report measurement.
pub(super) fn self_reported_task_ids(
    conn: &rusqlite::Connection,
) -> Result<HashSet<String>, ApiError> {
    let mut stmt = conn.prepare("SELECT DISTINCT task_id FROM token_usage WHERE source = ?1")?;
    let rows = stmt.query_map([SOURCE_SELF_REPORT], |r| r.get::<_, String>(0))?;
    let mut set = HashSet::new();
    for r in rows {
        set.insert(r?);
    }
    Ok(set)
}

/// A `start` that carried a session id: `(rowid, client, session_id, started)`.
pub(super) type SessionStart = (i64, Option<String>, String, String);

/// D247: every `start` that carried a session id, per task in rowid order.
pub(super) fn session_starts_by_task(
    conn: &rusqlite::Connection,
) -> Result<HashMap<String, Vec<SessionStart>>, ApiError> {
    let mut session_starts: HashMap<String, Vec<SessionStart>> = HashMap::new();
    let mut stmt = conn.prepare(&format!(
        "SELECT entity_id, payload, rowid, ts FROM events \
         WHERE op = 'start' AND payload LIKE '%session_id%' AND {NOT_UNDONE} ORDER BY rowid"
    ))?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    for r in rows {
        let (task_id, payload, rowid, ts) = r?;
        let v = payload
            .as_deref()
            .and_then(|p| serde_json::from_str::<Value>(p).ok())
            .unwrap_or(Value::Null);
        let field = |k: &str| {
            v.get(k)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        if let Some(sid) = field("session_id") {
            session_starts.entry(task_id).or_default().push((
                rowid,
                field("client"),
                sid,
                field("interval_started").unwrap_or(ts),
            ));
        }
    }
    Ok(session_starts)
}
