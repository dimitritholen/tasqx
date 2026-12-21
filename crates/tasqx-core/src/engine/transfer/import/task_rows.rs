//! One task: read, checked against the stored copy, written, then its children.

mod parse;
mod row;
mod scalars;

use super::*;
use row::{refuse_older_payload, stored_rev_and_modified, upsert_task_row};

/// One `tasks` entry of a `store.import` document, read and validated.
struct ImportedTask {
    id: String,
    short_id: i64,
    title: String,
    status: &'static str,
    priority: Option<&'static str>,
    project: Option<String>,
    now_ts: Timestamp,
    due: Option<String>,
    scheduled: Option<String>,
    wait: Option<String>,
    estimate: Option<String>,
    recurrence: Option<String>,
    budget_tokens: Option<i64>,
    delivered_annotation_id: Option<String>,
    spawned_from: Option<String>,
    claimed_by: Option<String>,
    claim_expires: Option<String>,
    remind: Option<String>,
    created: String,
    modified: String,
    completed: Option<String>,
    rev: i64,
    tracked_seconds: Option<i64>,
    tracked_adjustment_seconds: Option<i64>,
    active_since: Option<String>,
    urgency: f64,
}

/// What the task upsert writes: the payload's row, or on a merge the
/// fields each side won.
struct TaskWrite {
    w: field_merge::Scalars,
    tracked: Option<i64>,
    adjustment: Option<i64>,
    created: String,
    modified: String,
    urgency: f64,
    write: bool,
}

impl ImportState {
    pub(super) fn import_task(
        &mut self,
        tx: &rusqlite::Transaction,
        tv: &Value,
        declared: Option<&[Value]>,
    ) -> Result<(String, i64), ApiError> {
        // Shape first, fields second: a non-object entry used to be
        // diagnosed by `req_str` as "missing required field: id", sending
        // the reader to hunt for a key in a value that cannot hold one.
        let tv = import_shape("", "task", tv)?;
        let ImportedTask {
            id,
            short_id,
            title,
            status,
            priority,
            project,
            now_ts,
            due,
            scheduled,
            wait,
            estimate,
            recurrence,
            budget_tokens,
            delivered_annotation_id,
            spawned_from,
            claimed_by,
            claim_expires,
            remind,
            created,
            modified,
            completed,
            rev,
            tracked_seconds,
            tracked_adjustment_seconds,
            active_since,
            urgency,
        } = self.parse_task(tx, tv, declared)?;
        let id = id.as_str();
        let short_id = self.resolve_short_id(tx, id, short_id)?;

        // #177: a task ALREADY in this store, at a HIGHER `_rev` than the
        // payload's, means the payload is a stale copy of this very task —
        // annotations, tags and dependency edges added since the export
        // was taken are about to be replaced wholesale by the
        // DELETE+reinsert every child table below uses, and the caller
        // finds out only by noticing they are gone afterwards. `_rev` is
        // exported on every task for exactly this comparison (D13's
        // `expected_rev` guard already trusts it as one) and nothing here
        // ever consulted it. Refused by name, the same shape the short_id
        // collision just above already gets; a payload at or ahead of the
        // stored rev still passes, which is what keeps re-importing a
        // store's own export (D12's round trip) a no-op rather than a
        // refusal.
        //
        // D185: `merge` skips it outright for this task, and `modified`
        // decides instead. The two counters were minted independently, on
        // stores that never saw each other's writes, so a payload at a
        // lower `_rev` is not a stale copy of this task but a different
        // count of a different history — D183's reasoning for a doc's
        // `rev`, one table over — and nothing is discarded either way,
        // because every child table below is a union on a merge.
        let stored = stored_rev_and_modified(tx, id)?;
        let merging = self.merge && stored.is_some();
        // D185's task-level comparison: `modified` is the one stamp both
        // machines mean the same thing by. A tie keeps the store's copy.
        // D189 narrowed it to a fallback — the scalars follow each field
        // group's own latest event below, and this decides only a group
        // neither log touched, a copy with no log at all, and (D185) a
        // note both stores hold under one id.
        let take_payload = match &stored {
            Some((_, held)) => parse_ts(&modified) > parse_ts(held),
            None => true,
        };
        let stored_rev = stored.as_ref().map(|(r, _)| *r);
        if let Some(stored) = stored_rev.filter(|_| !merging) {
            refuse_older_payload(id, rev, stored)?;
        }

        // Upsert by id.
        // Both timing columns are driven by the payload's STATUS, not
        // written blindly:
        //
        // `active_since` — an open interval belongs to an `active` task and
        // to no other. Importing a terminal status over a running task used
        // to leave the live anchor in place (the SET list omitted the
        // column), producing a `done` task with an open interval: a state no
        // sequence of API calls can reach, that `task.reopen` does not
        // clear, that `task.stop` refuses to touch, and that the active
        // sweep never sees because it selects `WHERE status='active'`.
        // COALESCE prefers the payload's anchor, falls back to the one
        // already stored (so re-importing a store's own export while a timer
        // runs is a no-op), and only then to now.
        //
        // `tracked_seconds` — COALESCE, never a plain bind: a legacy export
        // has no such key, and reading absent as zero would wipe the live
        // total on every merge-import.
        //
        // `tracked_adjustment_seconds` travels with the total it is part
        // of: absent beside a present `tracked_seconds` means the payload's
        // total carries no correction (0); absent beside an absent total
        // keeps what the store holds, as the total itself does.
        //
        // D185: on a merge the row already exists and the scalars follow
        // the later `modified`, so this statement runs only when the
        // PAYLOAD is that side; when the store is, nothing here is
        // touched at all and only the child unions below happen. The
        // `rev` it writes is `max(stored, payload) + 1` — one past
        // whichever counter was higher, so neither store's own
        // `expected_rev` guard (D13) reads the merge as a rewind.
        let rev_target = match stored_rev.filter(|_| merging) {
            Some(held) => held.max(rev).saturating_add(1),
            None => rev,
        };
        let children_before = if merging {
            Engine::child_row_count(tx, id)?
        } else {
            0
        };
        // D189: what the upsert below writes. Outside a merge, and for a
        // task new to this store, that is the payload's row, as it always
        // was. On a merge each field group is taken from the side whose
        // latest event touched it, and the tracked pair is counted from
        // the union of both logs plus the larger unexplained residual.
        let mut tw = TaskWrite {
            w: field_merge::Scalars(HashMap::from([
                ("title", json!(title)),
                ("status", json!(status)),
                ("priority", json!(priority)),
                ("project", json!(project)),
                ("due", json!(due)),
                ("scheduled", json!(scheduled)),
                ("wait", json!(wait)),
                ("estimate", json!(estimate)),
                ("recurrence", json!(recurrence)),
                ("remind", json!(remind)),
                ("completed", json!(completed)),
                (
                    "active_since",
                    json!(active_since.as_ref().filter(|_| status == "active")),
                ),
                ("budget_tokens", json!(budget_tokens)),
                ("delivered_annotation_id", json!(delivered_annotation_id)),
                ("spawned_from", json!(spawned_from)),
                ("claimed_by", json!(claimed_by)),
                ("claim_expires", json!(claim_expires)),
            ])),
            tracked: tracked_seconds,
            adjustment: tracked_adjustment_seconds,
            created: created.clone(),
            modified: modified.clone(),
            urgency,
            write: !merging || take_payload,
        };
        let outcome = if merging {
            Some(self.merge_task_scalars(
                tx,
                id,
                take_payload,
                now_ts,
                (&modified, tracked_seconds, tracked_adjustment_seconds),
                &mut tw,
            )?)
        } else {
            None
        };
        let write = tw.write;
        if write {
            upsert_task_row(tx, id, short_id, rev_target, &tw)?;
        }

        let (checks_updated, refs_updated, removals_applied) =
            self.import_task_children(tx, id, tv, merging, take_payload, now_ts)?;
        if let Some((took, from_payload, from_store, tracked_delta)) = outcome {
            // An upsert reports a row affected even when it rewrote the
            // same bytes, so "did this merge add anything" is counted from
            // the child rows themselves — plus the one change a count
            // cannot see, a check both stores held taking the payload's
            // state on its own `modified`. Pass 2 finishes the answer with
            // the edges it inserts.
            let changed = write
                || checks_updated
                || refs_updated
                || removals_applied
                || Engine::child_row_count(tx, id)? != children_before;
            self.merged.push(MergedTask {
                id: id.to_string(),
                took,
                from_payload,
                from_store,
                tracked_delta,
                rev_target,
                written: write,
                changed,
            });
        }
        Ok((id.to_string(), short_id))
    }
}
