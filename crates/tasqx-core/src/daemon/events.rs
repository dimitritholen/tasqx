//! The append-only event log as the daemon follows it: how far it is, and the
//! broadcast of what is new.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde_json::{json, Map, Value};

use super::lock_recover;
use super::shared::{report_fatal, Shared};
use crate::engine::Engine;
use crate::error::ApiError;

/// Poll interval for detecting external (out-of-daemon) writes.
const POLL_MS: u64 = 400;

/// One `events` row joined to its task, as [`pump`] reads it before turning it
/// into a `task.changed` notification.
///
/// This was a bare six-field tuple. Six positional fields of which four are
/// `String`/`Option<i64>` is a shape where transposing two columns in either the
/// `SELECT` or the `query_map` still compiles and still type-checks — it just
/// broadcasts `entity_id` in the `op` field forever. Names make that a compile
/// error instead.
struct EventRow {
    rowid: i64,
    entity: String,
    entity_id: String,
    op: String,
    short_id: Option<i64>,
    rev: Option<i64>,
}

pub(super) fn max_event_rowid(engine: &Engine) -> Result<i64, ApiError> {
    engine
        .conn()
        .query_row("SELECT COALESCE(MAX(rowid), 0) FROM events", [], |r| {
            r.get(0)
        })
        .map_err(ApiError::from)
}

/// Whether any row past `rowid` can change the attribution pending set: a
/// `done`, or an `import`. A committed `store.import` with tasks appends one
/// `import` row per task, and it is the only write that rewrites history in
/// place: it can bring in the task row an already-logged `done` names, and
/// its recurrence fold (D191) moves a dropped copy's events under the kept
/// one, which can give a logged `done` a session start (D247). Reads only the
/// rows after `rowid`, so its cost follows what was appended, not the size of
/// the log. The unary `+` keeps the planner off `idx_events_op`, which would
/// walk every such row the store holds rather than the rowid range.
pub(super) fn rebuild_due_after(engine: &Engine, rowid: i64) -> Result<bool, ApiError> {
    engine
        .conn()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE rowid > ?1 AND +op IN ('done', 'import'))",
            [rowid],
            |r| r.get(0),
        )
        .map_err(ApiError::from)
}

/// Broadcast every `events` row newer than the watermark as a `task.changed`
/// notification, then advance the watermark. Holds the watermark lock across
/// the whole call so concurrent pumps can't emit the same row twice; the
/// engine lock is taken only briefly to read the new rows (never during the
/// broadcast).
pub(super) fn pump(sh: &Shared) -> Result<(), ApiError> {
    // Under the watermark (and, inside `broadcast`, the subscriber) mutex, so
    // a line logged here waits until both are released (D281).
    crate::log::deferred(|| pump_locked(sh))
}

/// [`pump`]'s body, run inside [`crate::log::deferred`].
fn pump_locked(sh: &Shared) -> Result<(), ApiError> {
    let mut wm = lock_recover(&sh.watermark);
    let last = *wm;
    let rows: Vec<EventRow> = {
        let g = lock_recover(&sh.engine);
        let conn = g.conn();
        let mut stmt = conn.prepare(
            "SELECT e.rowid, e.entity, e.entity_id, e.op, t.short_id, t.rev \
             FROM events e LEFT JOIN tasks t ON t.id = e.entity_id \
             WHERE e.rowid > ?1 ORDER BY e.rowid",
        )?;
        let mapped = stmt.query_map([last], |r| {
            Ok(EventRow {
                rowid: r.get(0)?,
                entity: r.get(1)?,
                entity_id: r.get(2)?,
                op: r.get(3)?,
                short_id: r.get(4)?,
                rev: r.get(5)?,
            })
        })?;
        mapped.collect::<Result<Vec<_>, _>>()?
    };
    for row in rows {
        let mut data = Map::new();
        data.insert("entity".into(), json!(row.entity));
        data.insert("entity_id".into(), json!(row.entity_id));
        data.insert("op".into(), json!(row.op));
        if let Some(s) = row.short_id {
            data.insert("short_id".into(), json!(s));
        }
        if let Some(r) = row.rev {
            data.insert("_rev".into(), json!(r));
        }
        let notif = json!({
            "tasqx": crate::API_VERSION,
            "event": "task.changed",
            "data": Value::Object(data),
        });
        sh.hub.broadcast(&format!("{notif}\n"));
        if row.rowid > *wm {
            *wm = row.rowid;
        }
    }
    Ok(())
}

/// The background poller: pumps what a write outside the daemon appended.
pub(super) fn poll_loop(sh: Shared, shutdown: Arc<AtomicBool>) {
    while !shutdown.load(Ordering::Relaxed) {
        if let Err(e) = pump(&sh) {
            report_fatal(&sh, "event poller", &e);
            return;
        }
        // Sleep in small steps so shutdown stays responsive.
        for _ in 0..(POLL_MS / 50).max(1) {
            if shutdown.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
}

#[cfg(test)]
mod tests;
