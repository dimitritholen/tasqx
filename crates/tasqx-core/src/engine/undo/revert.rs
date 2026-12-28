//! `event.revert`: which event is undone, and how a refusal reads.

use super::annotations::{revert_annotation_add, revert_annotation_move, revert_annotation_update};
use super::clock::{revert_adjust_tracked, revert_stop};
use super::completion::revert_done;
use super::counts::revert_token_correct;
use super::modify::revert_modify;
use super::newest::Newest;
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
        let Some(newest) = Newest::read(&tx)? else {
            return Err(ApiError::not_found(
                "there is nothing to undo — this store's event log is empty",
                None,
            ));
        };

        if guarded {
            let mine = self.resolve_ref_on(&tx, p)?;
            if mine.id != newest.entity_id {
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
            counts::guard_rev(&newest.op, expected_rev, &mine)?;
        }

        let (task, restored) = newest.revert_on(self, &tx)?;
        // D236: a done, cancel or modify to cancelled cleared the task's claim
        // (the close trigger) and recorded it; undoing it puts back a lease
        // that is still live.
        if matches!(newest.op.as_str(), "done" | "cancel" | "modify") {
            restore_claim(&tx, &task.id, &newest.payload)?;
        }

        newest.log_undo(&tx, &task, &restored)?;
        tx.commit()?;

        Ok(json!({
            // Named, not "ok": the operator has to be able to see that undo hit
            // the thing they meant. The title is here for the same reason — a
            // short_id alone is not something anyone recognizes at a glance.
            "reverted": { "event": newest.id, "op": newest.op, "ts": newest.ts },
            "short_id": task.short_id,
            "title": task.title,
            "restored": restored,
            "_rev": task.rev + 1,
        }))
    }
}

impl Newest {
    /// Find the event's task and run the inverse on it.
    pub(super) fn revert_on(
        &self,
        engine: &Engine,
        tx: &Transaction,
    ) -> Result<(Task, Value), ApiError> {
        let fill = |text: &str| way_back::fill(tx, &self.entity_id, &self.payload, text);
        if !UNDOABLE_OPS.contains(&self.op.as_str()) {
            return Err(ApiError::conflict(fill(&not_undoable(&self.op, &self.ts))));
        }
        // Every op in the closed set is written against a task row (the
        // constants in `ops.rs` are checked against the real writers, entity included,
        // by the guard in tests/engine/source_scans.rs), so this resolve cannot be
        // reached with a project or doc id.
        let task = engine.task_by_id_on(tx, &self.entity_id)?;
        let restored = self.revert(tx, &task).map_err(|e| ApiError {
            message: fill(&e.message),
            ..e
        })?;
        Ok((task, restored))
    }

    /// Run the op's inverse, answering what it put back.
    fn revert(&self, tx: &Transaction, task: &Task) -> Result<Value, ApiError> {
        match self.op.as_str() {
            "stop" => revert_stop(tx, task, &self.payload, &self.ts),
            "done" => revert_done(tx, task, &self.payload, self.spawn.as_deref()),
            "cancel" => revert_cancel(tx, task, &self.payload, &self.ts),
            "modify" => revert_modify(tx, task, &self.payload),
            "tag.add" => revert_tag_add(tx, task, &self.payload),
            "tag.remove" => revert_tag_remove(tx, task, &self.payload),
            "dependency.remove" => revert_dependency_remove(tx, task, &self.payload),
            "annotation.add" => revert_annotation_add(tx, task, &self.payload, &self.id),
            "annotation.update" => revert_annotation_update(tx, task, &self.payload),
            "annotation.move" => revert_annotation_move(tx, task, &self.payload),
            "adjust_tracked" => revert_adjust_tracked(tx, task, &self.payload),
            "accept" => revert_accept(tx, task),
            "token.correct" => revert_token_correct(tx, task, &self.payload),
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
