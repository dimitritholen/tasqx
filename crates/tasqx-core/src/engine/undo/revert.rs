//! `event.revert`: which event is undone, and how a refusal reads.

use super::annotations::{revert_annotation_add, revert_annotation_move, revert_annotation_update};
use super::clock::{revert_adjust_tracked, revert_stop};
use super::completion::revert_done;
use super::counts::revert_token_correct;
use super::modify::{log_total_back, revert_modify};
use super::relations::{revert_dependency_remove, revert_tag_add, revert_tag_remove};
use super::status::{restore_claim, revert_accept, revert_cancel};
use super::*;
use crate::datetime::local_day::clock::stamp_said;

impl Engine {
    /// `event.revert {ref?, expected_rev?}` — undo the newest event in the log.
    ///
    /// No `limit`, no `dry_run`: see the header of `undo.rs` for why "the newest
    /// event, or nothing" is the only position from which the inverses are
    /// exact rather than plausible — and, in the same place, why the newest
    /// EVENT can be older than the last command the user typed.
    ///
    /// Answers with what it undid — the operation, the task's short_id and
    /// title, and a per-op `restored` object — because "ok" is precisely the
    /// answer a user cannot check. Refuses with `conflict` when the newest event
    /// is outside [`UNDOABLE_OPS`], and with `not_found` when there is no event
    /// at all.
    ///
    /// Conditional (#638): with `ref`, the newest event must be that task's;
    /// with `expected_rev` too, the task must still be at that rev. Either
    /// miss is a `conflict` and nothing is undone, so a client undoing its own
    /// last write (the board's toast) can never take back a write somebody
    /// made after it. Without them it is the unconditional undo it always was.
    pub fn event_revert_with(&self, p: &Value) -> Result<Value, ApiError> {
        let expected_rev = opt_i64(p, "expected_rev")?;
        let guarded = p.get("ref").is_some_and(|r| !r.is_null());
        if expected_rev.is_some() && !guarded {
            return Err(ApiError::bad_request(
                "`expected_rev` names a task's rev, so it needs that task's `ref`",
            ));
        }
        // Everything happens inside one IMMEDIATE transaction: the read of "the
        // newest event" is the whole basis for the inverses being exact, so it
        // has to be taken under the write lock. Reading it first and locking
        // afterwards would let a racing writer append between the two, and undo
        // would then reverse an operation that is no longer the last one.
        let tx = self.begin_mutation()?;
        // Newest means appended last, which is `rowid` and nothing else (#422).
        // The two columns that read like better keys both lose:
        //
        //  * `id` is what this used to order by, reasoning that the engine mints
        //    UUIDv7 and UUIDv7 sorts by time. Both halves are true and the
        //    conclusion is still false, because the engine is not the only
        //    writer: `store.import` replays an event under the id its document
        //    carried, verbatim, since a re-import of a shared history has to be
        //    a no-op rather than a duplicate. One imported id above `f` — the
        //    top digit a UUID prints — therefore outranks every write made
        //    afterwards for the life of the store, not for a window.
        //  * `ts` cannot order this table at all. It is TEXT with no COLLATE,
        //    written by `Timestamp::to_string()`, and jiff prints a
        //    variable-length fractional second that it omits when zero, so
        //    SQLite answers `'…:10.5Z' >= '…:10Z'` with 0. D59 records that same
        //    trap costing `event.list`'s `from` bound every fractional event in
        //    its boundary second, and an index on `ts` would only have made the
        //    wrong answer fast.
        //
        // `rowid` is SQLite's own record of the order the rows arrived. It is
        // already what the daemon's watermark, the attribution cursor and the
        // token window mean by "since", it cannot be written by a document, and
        // it needs no migration to be right about a store that has been carrying
        // a foreign id since before this was fixed. It is deliberately NOT the
        // ordering `event.list` publishes, which is still by id — see the
        // module header.
        let newest: Option<(String, String, String, Option<String>, String)> = tx
            .query_row(
                "SELECT id, entity_id, op, payload, ts FROM events WHERE op NOT IN ('briefed', 'git.ref') \
                 ORDER BY rowid DESC LIMIT 1",
                [],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                },
            )
            .optional()?;
        let Some((mut event_id, mut entity_id, mut op, mut payload, mut event_ts)) = newest else {
            return Err(ApiError::not_found(
                "there is nothing to undo — this store's event log is empty",
                None,
            ));
        };

        // D215: completing a recurring task writes `done` and then the next
        // instance's `add`, so the newest event is that `add`. When the event
        // before it is the `done` of the task it was spawned from, the pair is
        // one completion and undo takes it back as one.
        let mut spawn: Option<String> = None;
        if op == "add" {
            let spawned_from = payload
                .as_deref()
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
                .and_then(|v| v["spawned_from"].as_str().map(String::from));
            if let Some(from) = spawned_from {
                let prior: Option<(String, String, String, Option<String>, String)> = tx
                    .query_row(
                        "SELECT id, entity_id, op, payload, ts FROM events \
                         WHERE op NOT IN ('briefed', 'git.ref') ORDER BY rowid DESC LIMIT 1 OFFSET 1",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                    )
                    .optional()?;
                if let Some(p) = prior.filter(|p| p.2 == "done" && p.1 == from) {
                    spawn = Some(entity_id);
                    (event_id, entity_id, op, payload, event_ts) = p;
                }
            }
        }

        if guarded {
            let mine = self.resolve_ref_on(&tx, p)?;
            if mine.id != entity_id {
                return Err(ApiError::new(
                    crate::ErrorCode::Conflict,
                    format!(
                        "the newest event is not on #{}: something else was written since, so \
                         undoing now would take back that instead; nothing was undone",
                        mine.short_id
                    ),
                    Some(json!({ "current": mine.rev,
                                 "task": { "short_id": mine.short_id, "title": mine.title } })),
                ));
            }
            counts::guard_rev(&op, expected_rev, &mine)?;
        }

        // A payload that will not parse cannot be inverted from. `Value::Null`
        // rather than an error here so the per-op arms below each say what they
        // needed and did not find, naming the key — a bare "malformed payload"
        // tells the operator nothing about which undo failed or why.
        let payload: Value = payload
            .as_deref()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .unwrap_or(Value::Null);

        if !UNDOABLE_OPS.contains(&op.as_str()) {
            let refusal = not_undoable(&op, &event_ts);
            let refusal = way_back::fill(&tx, &entity_id, &payload, &refusal);
            return Err(ApiError::conflict(refusal));
        }

        // Every op in the closed set is written against a task row (the
        // constants in `ops.rs` are checked against the real writers, entity included,
        // by the guard in tests/engine/source_scans.rs), so this resolve cannot be
        // reached with a project or doc id.
        let task = self.task_by_id_on(&tx, &entity_id)?;

        let newest = Newest {
            id: &event_id,
            op: &op,
            payload: &payload,
            ts: &event_ts,
            spawn: spawn.as_deref(),
        };
        let restored = newest.revert(&tx, &task).map_err(|e| ApiError {
            message: way_back::fill(&tx, &task.id, &payload, &e.message),
            ..e
        })?;
        // D236: a done, cancel or modify to cancelled cleared the task's claim
        // (the close trigger) and recorded it; undoing it puts back a lease
        // that is still live.
        if matches!(op.as_str(), "done" | "cancel" | "modify") {
            restore_claim(&tx, &task.id, &payload)?;
        }

        newest.log_undo(&tx, &task, &restored)?;
        tx.commit()?;

        Ok(json!({
            // Named, not "ok": the operator has to be able to see that undo hit
            // the thing they meant. The title is here for the same reason — a
            // short_id alone is not something anyone recognizes at a glance.
            "reverted": { "event": event_id, "op": op, "ts": event_ts },
            "short_id": task.short_id,
            "title": task.title,
            "restored": restored,
            "_rev": task.rev + 1,
        }))
    }
}

/// The event being undone, as its inverse reads it.
struct Newest<'a> {
    id: &'a str,
    op: &'a str,
    payload: &'a Value,
    ts: &'a str,
    spawn: Option<&'a str>,
}

impl Newest<'_> {
    /// Run the op's inverse, answering what it put back.
    fn revert(&self, tx: &Transaction, task: &Task) -> Result<Value, ApiError> {
        match self.op {
            "stop" => revert_stop(tx, task, self.payload, self.ts),
            "done" => revert_done(tx, task, self.payload, self.spawn),
            "cancel" => revert_cancel(tx, task, self.payload, self.ts),
            "modify" => {
                let restored = revert_modify(tx, task, self.payload)?;
                log_total_back(tx, task, self.payload, self.id)?;
                Ok(restored)
            }
            "tag.add" => revert_tag_add(tx, task, self.payload),
            "tag.remove" => revert_tag_remove(tx, task, self.payload),
            "dependency.remove" => revert_dependency_remove(tx, task, self.payload),
            "annotation.add" => revert_annotation_add(tx, task, self.payload, self.id),
            "annotation.update" => revert_annotation_update(tx, task, self.payload),
            "annotation.move" => revert_annotation_move(tx, task, self.payload),
            "adjust_tracked" => revert_adjust_tracked(tx, task, self.payload),
            "accept" => revert_accept(tx, task),
            "token.correct" => revert_token_correct(tx, task, self.payload),
            // Unreachable while this match covers UNDOABLE_OPS, and an error
            // rather than a fallthrough precisely so that if the two ever drift
            // the store is left alone instead of being told the undo happened.
            other => Err(ApiError::internal(format!(
                "`{other}` is listed in UNDOABLE_OPS but has no inverse here — the list and \
                     the match have drifted, and nothing was undone"
            ))),
        }
    }

    /// Rule 1, in one call: the compensating mutation APPENDS. The original
    /// event stays, so `tasqx history` reads "the tag came off, then that was
    /// undone" — which is what happened — and any consumer that already
    /// replicated the original row stays consistent with this one.
    ///
    /// `rev` moves with it because a client's `expected_rev` has to mean "the
    /// task really changed", and this changed it.
    fn log_undo(&self, tx: &Transaction, task: &Task, restored: &Value) -> Result<(), ApiError> {
        tx.execute(
            "UPDATE tasks SET rev=?1, modified=?2 WHERE id=?3",
            params![task.rev + 1, now(), task.id],
        )?;
        // No scrub reaches an `undo` event, so a note's text in one would
        // outlive the note (D113).
        let mut logged = restored.clone();
        if let Some(fields) = logged.as_object_mut() {
            fields.remove("annotation");
        }
        insert_event(
            tx,
            Entity::Task,
            &task.id,
            "undo",
            &json!({ "reverted": self.id, "reverted_op": self.op, "restored": logged }),
        )?;
        Ok(())
    }
}

/// The refusal for an op outside [`UNDOABLE_OPS`], carrying the op's own reason
/// and the set that IS undoable.
///
/// `conflict` (exit 5) and not `bad_request`: the caller's request was
/// well-formed — `tasqx undo` takes no arguments and there is nothing they could
/// have spelled differently. What refuses it is the state the store happens to
/// be in, which is exactly what exit 5 means here.
fn not_undoable(op: &str, event_ts: &str) -> String {
    let reason = NOT_UNDOABLE
        .iter()
        .find(|(known, _)| *known == op)
        .map(|(_, why)| (*why).to_string())
        // Reachable on a store written by a NEWER tasqx (D12: a newer export
        // must stay readable), which can carry ops this build has never seen.
        // Inventing an inverse for one of those is the corruption this whole
        // closed set exists to prevent, so an unknown op refuses and says so.
        .unwrap_or_else(|| {
            format!(
                "`{op}` is not an operation this build knows how to reverse at all — a store \
                 written by a newer tasqx can carry ops this one has never seen, and guessing an \
                 inverse for one is how an undo corrupts a store."
            )
        });
    format!(
        "the newest thing in this store's log is `{op}` (at {}), and `undo` will not \
         reverse it. {reason} `undo` reverses exactly these operations and nothing else: {}.",
        stamp_said(event_ts),
        UNDOABLE_OPS.join(", ")
    )
}

/// A typed read of a logged event field. The util layer refuses a wrong-typed
/// value as a `bad_request` about the caller's params; here the value came out
/// of the log, so a malformed one is the same `conflict` an absent one is.
pub(super) fn event_field<T>(read: Result<T, ApiError>) -> Result<T, ApiError> {
    read.map_err(|e| ApiError::conflict(format!("{} Nothing was changed.", e.message)))
}
