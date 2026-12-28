//! `event.revert`: which event is undone, and how a refusal reads.

use super::annotations::{revert_annotation_add, revert_annotation_move, revert_annotation_update};
use super::change::Change;
use super::clock::{revert_adjust_tracked, revert_stop};
use super::completion::revert_done;
use super::counts::revert_token_correct;
use super::log::{newest_own, Log, Stands};
use super::modify::revert_modify;
use super::refusals::{in_the_way, nothing_left};
use super::relations::{revert_dependency_remove, revert_tag_add, revert_tag_remove};
use super::status::{restore_claim, revert_accept, revert_cancel};
use super::*;
use crate::datetime::local_day::clock::stamp_said;
use crate::engine::mutation::MutationContext;

impl Engine {
    /// `event.revert {step?, ref?, expected_rev?}` — take back one step as a
    /// whole (D391): the one named, or else the caller's own newest that is not
    /// undone and is no undo.
    ///
    /// Answers with what it undid — the operation, the task's short_id and
    /// title, and a per-op `restored` object, for each change — because "ok" is
    /// precisely the answer a user cannot check. One change that cannot go back
    /// refuses the whole step, and then nothing is written.
    ///
    /// Conditional (#638): with `ref`, the step must have changed that task;
    /// with `expected_rev` too, the task must still be at that rev. Either
    /// miss is a `conflict` and nothing is undone, so a client undoing its own
    /// last write (the board's toast) can never take back a write somebody
    /// made after it.
    pub fn event_revert_with(&self, p: &Value) -> Result<Value, ApiError> {
        let expected_rev = opt_i64(p, "expected_rev")?;
        let named = opt_i64(p, "step")?;
        let guarded = p.get("ref").is_some_and(|r| !r.is_null());
        if expected_rev.is_some() && !guarded {
            return Err(ApiError::bad_request(
                "`expected_rev` names a task's rev, so it needs that task's `ref`",
            ));
        }
        // The step and every later change are read under the write lock, or a
        // racing writer could add the change that is in the way after the look.
        let tx = self.begin_mutation()?;
        let caller = storage::caller();
        let step = match named {
            Some(step) => step,
            None => newest_own(&tx, &caller, None)?.ok_or_else(|| nothing_left(&tx))?,
        };
        let log = Log::since(&tx, step)?;
        if guarded {
            let mine = self.resolve_ref_on(&tx, p)?;
            guard_step(&log.of(step), step, expected_rev, &mine)?;
        }
        let changes = match self.undo_step(&tx, &log, step) {
            Ok(changes) => changes,
            Err(refused) if named.is_some() => return Err(refused),
            Err(refused) => {
                tx.rollback()?;
                return Err(self.with_the_step_before(refused, &caller, step)?);
            }
        };
        tx.commit()?;
        // The change that was written last speaks for the step, as it did when
        // `undo` took back only that one.
        let mut answer = changes[0].clone();
        let of_task = |c: &&Value| c["short_id"] == answer["short_id"];
        let rev = changes.iter().rfind(of_task).map(|c| c["_rev"].clone());
        answer["_rev"] = rev.unwrap_or_default();
        answer["step"] = json!(step);
        answer["passed_over"] = json!(named.map_or_else(|| log.passed_over(step), |_| 0));
        answer["changes"] = json!(changes);
        Ok(answer)
    }

    /// Nothing is skipped by itself, so a refusal says how to go on from here.
    fn with_the_step_before(
        &self,
        mut refused: ApiError,
        caller: &str,
        step: i64,
    ) -> Result<ApiError, ApiError> {
        let tx = self.begin_mutation()?;
        if let Some(before) = newest_own(&tx, caller, Some(step))? {
            let goes = self
                .refusal(&tx, &Log::since(&tx, before)?, before)?
                .is_none();
            refused.message += &match goes {
                true => format!(" `tasqx undo {before}` takes back your step before it."),
                false => " `tasqx undo --list` shows which steps can go back.".to_string(),
            };
        }
        Ok(refused)
    }

    /// Take back every change of a step, in the caller's transaction, and answer
    /// each. An error leaves the transaction half done, so nobody may commit it.
    fn undo_step(&self, tx: &Transaction, log: &Log, step: i64) -> Result<Vec<Value>, ApiError> {
        let refused = |why: &str| Err(ApiError::conflict(format!("step {step} {why}")));
        match log.stands(step) {
            Stands::Undone => return refused("is undone already. Nothing was changed."),
            Stands::IsAnUndo => {
                return refused("is an undo, and an undo is not undone. Nothing was changed.")
            }
            Stands::Yes => {}
        }
        let changes = log.of(step);
        if changes.is_empty() {
            return refused("only saw a commit, so there is nothing to undo.");
        }
        for change in &changes {
            change.require_undoable(tx, step)?;
        }
        for change in &changes {
            if let Some(later) = log.in_the_way(change) {
                return Err(in_the_way(tx, change, step, later));
            }
        }
        let undone = changes.iter().map(|change| change.undo_on(self, tx));
        undone.collect()
    }

    /// Why `undo` would refuse this step now, or `None` when it would not.
    ///
    /// It runs the whole undo and rolls it back, so the answer cannot differ
    /// from what `undo` does. On a panic the caller's transaction, which it
    /// must not commit either, rolls back when it is dropped.
    pub(super) fn refusal(
        &self,
        tx: &MutationContext,
        log: &Log,
        step: i64,
    ) -> Result<Option<String>, ApiError> {
        tx.execute_batch("SAVEPOINT refusal")?;
        let refused = self.undo_step(tx, log, step).err();
        tx.execute_batch("ROLLBACK TO refusal; RELEASE refusal")?;
        Ok(refused.map(|e| e.message))
    }
}

/// The guard of a client that undoes its own last write (#638).
fn guard_step(
    changes: &[Change],
    step: i64,
    expected_rev: Option<i64>,
    mine: &Task,
) -> Result<(), ApiError> {
    if !changes.iter().any(|c| c.entity_id == mine.id) {
        return Err(ApiError::new(
            crate::ErrorCode::Conflict,
            format!(
                "step {step} is not on #{}: something else was written since, so undoing now \
                 would take back that instead; nothing was undone",
                mine.short_id
            ),
            Some(json!({ "current": mine.rev,
                         "task": { "short_id": mine.short_id, "title": mine.title } })),
        ));
    }
    let counted = changes.iter().any(|c| c.op == "token.correct");
    counts::guard_rev(counted, expected_rev, mine)
}

impl Change {
    fn require_undoable(&self, tx: &Transaction, step: i64) -> Result<(), ApiError> {
        if UNDOABLE_OPS.contains(&self.op.as_str()) {
            return Ok(());
        }
        let why = not_undoable(&self.op, &self.ts, step);
        let why = way_back::fill(tx, &self.entity_id, &self.payload, &why);
        Err(ApiError::conflict(why))
    }

    /// Everything the undo of this change writes, in the caller's transaction.
    fn undo_on(&self, engine: &Engine, tx: &Transaction) -> Result<Value, ApiError> {
        // Every op in the closed set is written against a task row (the
        // constants in `ops.rs` are checked against the real writers, entity included,
        // by the guard in tests/engine/source_scans.rs), so this resolve cannot be
        // reached with a project or doc id.
        let task = engine.task_by_id_on(tx, &self.entity_id)?;
        let restored = self.revert(tx, &task).map_err(|e| ApiError {
            message: way_back::fill(tx, &self.entity_id, &self.payload, &e.message),
            ..e
        })?;
        // D236: a done, cancel or modify to cancelled cleared the task's claim
        // (the close trigger) and recorded it; undoing it puts back a lease
        // that is still live.
        if matches!(self.op.as_str(), "done" | "cancel" | "modify") {
            restore_claim(tx, &task.id, &self.payload)?;
        }
        self.log_undo(tx, &task, &restored)?;
        Ok(json!({
            // Named, not "ok": the operator has to be able to see that undo hit
            // the thing they meant. The title is here for the same reason — a
            // short_id alone is not something anyone recognizes at a glance.
            "reverted": { "event": self.id, "op": self.op, "ts": self.ts },
            "short_id": task.short_id,
            "title": task.title,
            "restored": restored,
            "_rev": task.rev + 1,
        }))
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
fn not_undoable(op: &str, event_ts: &str, step: i64) -> String {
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
        "step {step} holds `{op}` (at {}), and `undo` will not reverse it. {reason} `undo` reverses exactly these operations and nothing else: {}.",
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
