//! Every task whose samples can be found: the completed ones and the ones still
//! being worked on.

use std::collections::HashMap;

use rusqlite::{params, OptionalExtension};
use serde_json::Value;

use super::correlation::DoneInfo;
use super::event_log::{latest_attributed_rowids, self_reported_task_ids, session_starts_by_task};
use crate::engine::Engine;
use crate::error::ApiError;
use crate::storage::NOT_UNDONE;

/// Every task with a correlated `done` event, keyed by task id — the first
/// half of the window scan, cheap enough to run per tick so
/// `pending_with_sessions` can return early on an all-attributed store
/// before any path canonicalization or window assembly happens.
pub(super) fn correlated_done_scan(engine: &Engine) -> Result<HashMap<String, DoneInfo>, ApiError> {
    let conn = engine.conn();

    // 1. The latest `tokens.attributed` rowid per task — the dedupe record
    //    (reminded_keys precedent). Keyed by rowid, not mere presence, so a
    //    marker written for an *earlier* completion does not suppress a later
    //    one: a reopen + re-complete appends a fresh `done` past this marker and
    //    must re-enter the queue (task_reopen leaves the old marker in place, as
    //    the event log is append-only).
    let attributed = latest_attributed_rowids(conn)?;

    // 1b. Tasks that already carry a stored self-report measurement. The
    //     done-payload `tokens` key only covers a self-report made ON
    //     `task.done`; a `token.add` with `source=self-report` after the
    //     completion is the same claim through the other door, and log-parse
    //     reconstructing a second measurement for it would double-count the
    //     identical spend. One indexed query (idx_token_usage_task's table,
    //     filtered on source) per pending build.
    let self_report_rows = self_reported_task_ids(conn)?;

    // 2. Latest `done` per task carrying correlation. Rowid order so a
    //    reopened-then-redone task's most recent completion wins — and a `done`
    //    is "not yet attributed" when no `tokens.attributed` marker exists
    //    *after* it (rowid strictly greater), so tokens spent between a reopen
    //    and the next completion are attributed rather than silently lost.
    //    Already-attributed tasks are RETAINED (flagged, not skipped): they are
    //    no longer pending, but their windows still contest samples on a shared
    //    transcript or session (D50), so every pending entry needs them.
    // 2a. D247: every `start` that carried a session id, per task in rowid
    //     order, as `(rowid, client, session_id, started)` — what a `done`
    //     without any correlation falls back to (`tasqx work` puts it on the
    //     start only).
    let session_starts = session_starts_by_task(conn)?;

    let mut correlated: HashMap<String, DoneInfo> = HashMap::new();
    let mut last_done: HashMap<String, i64> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT entity_id, payload, ts, rowid FROM events WHERE op = 'done' ORDER BY rowid",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?;
        for r in rows {
            let (task_id, payload, ts, done_rowid) = r?;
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
            let previous_done = last_done.insert(task_id.clone(), done_rowid).unwrap_or(0);
            let mut client = field("client");
            let transcript_path = field("transcript_path");
            let session_id = field("session_id");
            // "Carrying correlation" = at least one correlation key present. A
            // human's `tasqx done 4` has none, so it falls back to the session
            // ids on the task's starts since its previous `done` (D247), every
            // work session's, and is attributed only when there are some.
            let mut fallback_sessions = Vec::new();
            let mut fallback_start = None;
            if client.is_none() && transcript_path.is_none() && session_id.is_none() {
                for (rowid, start_client, sid, started) in
                    session_starts.get(&task_id).into_iter().flatten()
                {
                    if *rowid > previous_done && *rowid < done_rowid {
                        fallback_start.get_or_insert_with(|| started.clone());
                        client = start_client.clone().or(client);
                        match fallback_sessions
                            .iter_mut()
                            .find(|(known, _): &&mut (String, Option<String>)| known == sid)
                        {
                            Some((_, known_client)) => {
                                *known_client = start_client.clone().or(known_client.take());
                            }
                            None => fallback_sessions.push((sid.clone(), start_client.clone())),
                        }
                    }
                }
                if fallback_sessions.is_empty() {
                    continue;
                }
            }
            // A self-report on `task.done` (#13) echoes its measurement into the
            // done payload's `tokens` key. Its presence means the spend is already
            // recorded, so this task must terminate with a marker only — never a
            // second, double-counting measurement. A stored self-report row
            // (`token.add` after the done) means exactly the same thing (D50:
            // one task never mixes channels).
            let self_reported = v.get("tokens").is_some_and(|t| !t.is_null())
                || self_report_rows.contains(&task_id);
            let completed = field("completed").unwrap_or(ts);
            let is_attributed = attributed
                .get(&task_id)
                .is_some_and(|&attr_rowid| attr_rowid > done_rowid);
            correlated.insert(
                task_id,
                DoneInfo {
                    completed,
                    client,
                    transcript_path,
                    session_id,
                    fallback_sessions,
                    fallback_start,
                    self_reported,
                    attributed: is_attributed,
                    canon_path: None,
                    open: false,
                },
            );
        }
    }

    // 3. Currently-ACTIVE tasks with no `done` event yet, but carrying
    //    correlation on their current interval (#207). `start parent / start
    //    child --keep / done child` is the ordinary shape of agent work on a
    //    ticket with sub-tasks, and the parent's window has no end yet only
    //    because it has not finished — that is precisely the condition D50's
    //    contest rule exists for, not an escape from it. A task already
    //    present above (an unattributed `done` from an earlier reopen cycle)
    //    keeps that entry: layering an open window over a stale closed one is
    //    an edge case wider than #207's repro, and the closed entry is at
    //    least as safe a foreign window as none at all.
    add_open_windows(conn, &mut correlated)?;
    Ok(correlated)
}

/// The payload of the current open interval's `start` event — the latest one, in
/// case the task was stopped and restarted while pending earlier.
fn latest_start(
    conn: &rusqlite::Connection,
    task_id: &str,
) -> Result<Option<Option<String>>, ApiError> {
    let sql = format!(
        "SELECT payload FROM events WHERE entity_id = ?1 AND op = 'start' \
         AND {NOT_UNDONE} ORDER BY rowid DESC LIMIT 1"
    );
    Ok(conn
        .query_row(&sql, params![task_id], |r| r.get(0))
        .optional()?)
}

/// Step 3 of [`correlated_done_scan`]: an open window for each active task
/// with no entry yet whose current interval carries correlation (#207).
fn add_open_windows(
    conn: &rusqlite::Connection,
    correlated: &mut HashMap<String, DoneInfo>,
) -> Result<(), ApiError> {
    let mut stmt = conn.prepare("SELECT id FROM tasks WHERE status = 'active'")?;
    let active_ids: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<_>>()?;
    let now = crate::clock::now().to_string();
    for task_id in active_ids {
        if correlated.contains_key(&task_id) {
            continue;
        }
        let Some(payload) = latest_start(conn, &task_id)? else {
            continue;
        };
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
        let client = field("client");
        let transcript_path = field("transcript_path");
        let session_id = field("session_id");
        // Same rule as a `done`: no correlation key, no entry — a plain
        // `tasqx start` shares no sample source with anything.
        if client.is_none() && transcript_path.is_none() && session_id.is_none() {
            continue;
        }
        correlated.insert(
            task_id,
            DoneInfo {
                completed: now.clone(),
                client,
                transcript_path,
                session_id,
                fallback_sessions: Vec::new(),
                fallback_start: None,
                self_reported: false,
                attributed: false,
                canon_path: None,
                open: true,
            },
        );
    }
    Ok(())
}
