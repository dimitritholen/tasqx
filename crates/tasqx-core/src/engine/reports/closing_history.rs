//! How each task closed, read from the event log.

use super::*;
use crate::storage::NOT_UNDONE;

impl Engine {
    /// Every task's closing history, read from the event log in one pass.
    ///
    /// `at`/`completed` describe the task's most recent CLOSE: a `done`, a
    /// `cancel`, or the `modify` that set `status: cancelled` — because
    /// `task.modify` is a second, equally valid path to cancellation (§7,
    /// "Cancellation goes through task.modify status:cancelled") and it writes
    /// a `modify` event rather than a `cancel` one. Reading only `cancel`
    /// would count one path and silently miss the other.
    ///
    /// `modify` is the one high-frequency op here, so the SQL pre-filters it
    /// on the payload text before any of it is parsed: an edit that named no
    /// status is not a close and never reaches this reader. `op` leads
    /// `idx_events_op`, so the other four are index seeks.
    ///
    /// `reopened_from_done` is a property of the TASK rather than of one
    /// close: a task done, reopened and done again came back, and the report
    /// says so on the completion that is in scope.
    pub(super) fn task_closing_history(&self) -> Result<HashMap<String, TaskClose>, ApiError> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT entity_id, op, ts, payload FROM events \
             WHERE entity = 'task' \
               AND op IN ('done', 'cancel', 'reopen', 'start', 'modify') \
               AND (op <> 'modify' OR payload LIKE '%\"status\"%') \
               AND {NOT_UNDONE} ORDER BY id ASC"
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })?;

        let mut out: HashMap<String, TaskClose> = HashMap::new();
        for row in rows {
            let (task_id, op, ts, payload) = row?;
            let entry = out.entry(task_id).or_default();
            if op == "start" {
                entry.ever_started = true;
                continue;
            }
            // A row whose instant will not parse contributes no close rather
            // than aborting the report — `task_tracked_intervals`' rule, for
            // the same reason.
            let Some(at) = parse_ts(&ts) else { continue };
            let from = payload
                .as_deref()
                .and_then(|p| serde_json::from_str::<Value>(p).ok());
            match op.as_str() {
                "done" => {
                    entry.at = at;
                    entry.completed = true;
                    entry.closed = true;
                    // D150, and assigned rather than or-ed: this describes the
                    // completion now in scope, so a later ordinary `done`
                    // clears an earlier override instead of carrying it
                    // forever.
                    entry.forced = payload_bool(from.as_ref(), "forced");
                }
                // The `cancel` that the undo of an `add` writes: the task was
                // a mistake, and nobody closed work (D392).
                "cancel" if payload_str(from.as_ref(), "undoes").is_some() => {}
                "cancel" => {
                    entry.at = at;
                    entry.completed = false;
                    entry.closed = true;
                }
                "modify" => {
                    // The pre-filter above only proves the word `status`
                    // appears in the payload; this is where it has to actually
                    // BE a cancellation. `task.modify` refuses every other
                    // status target, but the payload is the caller's `set`
                    // object and this reader may not assume that.
                    if payload_str(from.as_ref(), "status") == Some("cancelled") {
                        entry.at = at;
                        entry.completed = false;
                        entry.closed = true;
                    }
                }
                "reopen" => {
                    // D137's rule: rework is a COMPLETION that came back.
                    // `reopen` carries the status it reopened out of, so
                    // resurrecting a cancelled task is visibly not that.
                    let was_done = payload_str(from.as_ref(), "from") == Some("done");
                    if was_done {
                        entry.reopened_from_done = true;
                    }
                }
                _ => {}
            }
        }
        out.retain(|_, v| v.closed);
        Ok(out)
    }
}

/// One task's closing history, as [`Engine::task_closing_history`] reads it.
///
/// `closed` rather than an `Option<Timestamp>` because `ever_started` is
/// collected for tasks that never closed at all (a `start` alone creates the
/// entry), and those are dropped at the end rather than being representable
/// half-way through.
#[derive(Default)]
pub(super) struct TaskClose {
    /// The instant of the most recent close. Meaningless unless `closed`.
    pub(super) at: Timestamp,
    /// Whether that most recent close was a completion rather than a
    /// cancellation.
    pub(super) completed: bool,
    pub(super) closed: bool,
    /// Whether this task has ever been reopened out of `done`.
    pub(super) reopened_from_done: bool,
    /// Whether the most recent completion overrode open blockers (D150).
    ///
    /// A property of THAT completion and not of the task, which is where it
    /// differs from `reopened_from_done` one field up: a task forced through
    /// once, reopened, and then completed in order after its blocker landed
    /// has nothing left to answer for, so the later `done` RESETS this. The
    /// ever-flag spelling would make the count unclearable and the metric
    /// useless the first time somebody did the right thing afterwards.
    pub(super) forced: bool,
    /// Whether this task has ever had its clock started. Abandonment counts
    /// work that was picked up and dropped, not a task that was struck off.
    pub(super) ever_started: bool,
}

/// One string field out of an event payload, or `None`.
///
/// A function taking the key as a parameter rather than four literal
/// `.get("...")` chains: D32's guard bans that shape across the engine because
/// it cannot tell an absent value from a wrong-typed one, and `report_summary`
/// already reads its measurement fields through the same closure form. An
/// event payload is not a caller param, so `util`'s typed layer — which
/// answers with an `ApiError` naming the offending param — is the wrong tool
/// here: a malformed payload row degrades to "no close" rather than failing
/// the whole report.
fn payload_str<'a>(payload: Option<&'a Value>, key: &str) -> Option<&'a str> {
    payload.and_then(|v| v.get(key)).and_then(Value::as_str)
}

/// One boolean flag out of an event payload; absent, null or wrong-typed reads
/// as `false`.
///
/// [`payload_str`]'s sibling, and the same argument for existing at all. The
/// degradation is deliberate and different from a param's: a flag that is not
/// there was not set, and D150 writes `forced` only when it is true, so
/// "absent" is the ordinary case rather than a malformed one.
fn payload_bool(payload: Option<&Value>, key: &str) -> bool {
    payload
        .and_then(|v| v.get(key))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}
