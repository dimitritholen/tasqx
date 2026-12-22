//! A task as the JSON object the API returns, whole or as a list row.

use super::*;

/// Render a task as the canonical full JSON object used by `task.list`.
///
/// Not the export shape: `store_export` builds its own §3 object, so fields
/// added here for a reader's benefit cannot disturb the D12 round trip.
///
/// `tracked` includes the interval still running, up to `now` (D166) — read
/// through `Task::tracked_at`, the one place that sum is made, which
/// `report.summary`'s `tracked_total` reads too, so the two cannot disagree
/// about the same task. It used to be the stored total alone, and every
/// surface printed `PT0S` for as long as a clock ran. `active_since` still
/// marks where the open interval began; `tracked_adjustment` is the net of
/// the `task.adjust_tracked` corrections already inside `tracked`.
pub fn task_to_json(t: &Task, tags: &[String], now: Timestamp) -> Value {
    Value::Object(
        TASK_JSON_KEYS
            .iter()
            .filter_map(|&k| task_json_field(t, tags, now, k).map(|v| (k.to_string(), v)))
            .collect(),
    )
}

/// The keys [`task_to_json`] renders, `status_unrecognized` included (it is
/// emitted only when the status is one, see [`flag_unrecognized_status`]).
/// One list for the whole row and for a projected one (D275), so
/// `fields:[…]` builds only what it names and cannot disagree with the row it
/// is a projection of.
const TASK_JSON_KEYS: [&str; 23] = [
    "id",
    "short_id",
    "title",
    "status",
    "status_unrecognized",
    "priority",
    "project",
    "due",
    "scheduled",
    "wait",
    "estimate",
    "tracked",
    "tracked_adjustment",
    "active_since",
    "recurrence",
    "remind",
    "urgency",
    "tags",
    "created",
    "modified",
    "completed",
    // D139: null when unset, which is a true answer rather than a
    // silent zero — zero is a real budget somebody might set.
    "budget_tokens",
    "_rev",
];

/// One key of [`task_to_json`]'s row, `None` when the row has no such key.
fn task_json_field(t: &Task, tags: &[String], now: Timestamp, key: &str) -> Option<Value> {
    Some(match key {
        "id" => json!(t.id),
        "short_id" => json!(t.short_id),
        "title" => json!(t.title),
        "status" => json!(t.status_text()),
        "status_unrecognized" => return t.status_is_unrecognized().then_some(Value::Bool(true)),
        "priority" => json!(t.priority.map(|x| x.as_str())),
        "project" => json!(t.project),
        "due" => json!(t.due),
        "scheduled" => json!(t.scheduled),
        "wait" => json!(t.wait),
        "estimate" => json!(t.estimate),
        "tracked" => json!(iso_duration(t.tracked_at(now))),
        "tracked_adjustment" => json!(signed_iso_duration(t.tracked_adjustment_seconds)),
        "active_since" => json!(t.active_since),
        "recurrence" => json!(t.recurrence),
        "remind" => json!(t.remind),
        "urgency" => json!(t.urgency),
        "tags" => json!(tags),
        "created" => json!(t.created),
        "modified" => json!(t.modified),
        "completed" => json!(t.completed),
        "budget_tokens" => json!(t.budget_tokens),
        "_rev" => json!(t.rev),
        _ => return None,
    })
}

/// What one `task.list` row is rendered from: the task, its tags, and the
/// facts about the store `task_to_json` does not carry.
pub(super) struct RowFacts<'a> {
    pub(super) t: &'a Task,
    pub(super) tags: &'a [String],
    pub(super) blocked: bool,
    pub(super) claim: Option<(&'a str, &'a str)>,
    pub(super) depends_on: Option<&'a [i64]>,
    pub(super) tokens: Option<&'a Value>,
    pub(super) stalled_since: Option<&'a str>,
    pub(super) started_by: Option<&'a str>,
    pub(super) now: Timestamp,
}

/// The keys a list row adds to [`task_to_json`]'s.
const LIST_ROW_KEYS: [&str; 7] = [
    "blocked",
    "claimed_by",
    "claim_expires",
    "depends_on",
    "tokens",
    "stalled_since",
    "started_by",
];

/// One key of a `task.list` row, `None` when the row has no such key.
fn list_row_field(r: &RowFacts<'_>, key: &str) -> Option<Value> {
    match key {
        "blocked" => Some(json!(r.blocked)),
        // D236: the live claim's holder and expiry, null when there is none —
        // what a board or a list needs to say whose a task is, and until when,
        // without a `task.get` per row.
        "claimed_by" => Some(json!(r.claim.map(|(by, _)| by))),
        "claim_expires" => Some(json!(r.claim.map(|(_, until)| until))),
        // Emitted only when the caller projected it (D70). It is a name
        // `TASK_FIELDS` publishes and `parse_fields` accepts, and it is absent
        // from the default row on purpose: the edge list costs a statement and
        // a per-row array that every unfiltered `tasqx list` would pay for, on
        // a surface whose default response was already the largest thing this
        // server sends. Conditional emission has precedent in
        // `status_unrecognized`.
        "depends_on" => r.depends_on.map(|d| json!(d)),
        // Same gate, same reason, for the roll-up #215 added: a task's own
        // measurements are already read only when `parts.tokens` is set, and
        // this is that read's one consumer besides `report.summary`. The value
        // is the four-bucket object `engine::tokens::bucket_json` renders —
        // never a blended total (D48) — so a caller sees exactly what a
        // measurement row shows, summed.
        "tokens" => r.tokens.cloned(),
        // D359: only on a stalled task, so no other row changes.
        "stalled_since" => r.stalled_since.map(|s| json!(s)),
        "started_by" => r.started_by.map(|s| json!(s)),
        _ => task_json_field(r.t, r.tags, r.now, key),
    }
}

/// One `task.list` row: the canonical task object plus the derived `blocked`
/// fact, or — under `fields` — only the keys named there, built alone rather
/// than cut out of the whole row (D275).
///
/// `blocked` is set here rather than inside `task_to_json` because it is a fact
/// about the store, not a column, and `task.get`/`store.export` must keep
/// saying it (or not) exactly once themselves. It is a named function rather
/// than two lines in the loop so [`TASK_FIELDS`] can be read off the very
/// object the loop projects — one call site's keys, not a second list that has
/// to be remembered.
pub(super) fn list_row_json(r: &RowFacts<'_>, fields: Option<&Vec<String>>) -> Value {
    let row = |k: &str| list_row_field(r, k).map(|v| (k.to_string(), v));
    Value::Object(match fields {
        Some(keys) => keys.iter().filter_map(|k| row(k)).collect(),
        None => TASK_JSON_KEYS
            .iter()
            .chain(LIST_ROW_KEYS.iter())
            .filter_map(|&k| row(k))
            .collect(),
    })
}

/// Add `status_unrecognized: true` when — and only when — the row's status is a
/// value no writer of this engine could have produced.
///
/// The key is absent on every well-formed task on purpose: a boolean that is
/// almost always `false` is noise on every surface that renders it, and its
/// absence keeps the §3 export shape byte-identical for stores that never hit
/// the bug. It exists at all because `status` alone carries the anomaly as a
/// *string*, which a machine consumer would have to recognize by not matching
/// anything — the same "squint at every reader" the D23 note rejected.
pub(super) fn flag_unrecognized_status(t: &Task, mut v: Value) -> Value {
    if t.status_is_unrecognized() {
        v["status_unrecognized"] = Value::Bool(true);
    }
    v
}
