//! `task.modify`: change fields of a task.

use super::claim_state::{claim_close_guard, ClosedClaim};
use super::field_rules::{check_dates_not_inverted, check_remind_has_anchor, with_title_change};
use super::modify_plan::ModifyPlan;
use super::move_due::{check_move_due, with_moved_due};
use super::refusal::guard_rev;
use super::*;

/// What a `task.modify` call asks for, read before the lock.
#[derive(Clone)]
pub(super) struct ModifyAsk {
    pub(super) set: serde_json::Map<String, Value>,
    expected_rev: Option<i64>,
    /// D236: who is modifying, and whether a cancel may go past a claim.
    actor: Option<String>,
    force_claim: bool,
}

pub(super) fn modify_ask(p: &Value) -> Result<ModifyAsk, ApiError> {
    let set = req_object(p, "set").map_err(|e| {
        ApiError::bad_request(format!("{} (modify requires a `set` object)", e.message))
    })?;
    if set.is_empty() {
        return Err(ApiError::bad_request(
            "`set` must contain at least one field",
        ));
    }
    check_move_due(set)?;
    Ok(ModifyAsk {
        set: set.clone(),
        expected_rev: opt_i64(p, "expected_rev")?,
        actor: opt_str_nonempty(p, "actor")?,
        force_claim: opt_bool(p, "force_claim")?.unwrap_or(false),
    })
}

impl Engine {
    /// `task.modify`'s `set` map is a bare `object` in the MCP schema — the
    /// one place among the closed vocabularies D34 covers (`status:`, sort
    /// keys, `task.get`'s params) with no schema to consult, so a caller who
    /// misspells a key had to go look. This is the accepted set, named in the
    /// same order the `match` of `plan_modify` tests the keys, so `field not modifiable`
    /// can print it instead of leaving the caller to guess a second time.
    /// `modifiable_fields_are_all_accepted` (`modify_tests.rs`) fails if a name is listed
    /// here but the match arm for it is renamed or removed — it cannot see
    /// the reverse (a new arm added without adding its name here), because
    /// nothing short of re-typing the match can enumerate its arms.
    pub(crate) const MODIFIABLE_FIELDS: &[&str] = &[
        "title",
        "priority",
        "project",
        "due",
        "scheduled",
        "wait",
        "estimate",
        "recurrence",
        "remind",
        "status",
        "budget_tokens",
        "tracked",
    ];

    /// `task.modify` — set fields on a task. Params: `ref`, `set` (a non-empty
    /// object), `expected_rev`.
    ///
    /// `expected_rev` is the optimistic-concurrency guard: when supplied and it
    /// does not match the row's current `rev`, the write is refused with
    /// `conflict` instead of overwriting whatever landed in between. The check
    /// runs after `BEGIN IMMEDIATE`, because the only authoritative row is the
    /// one inside the write lock.
    pub fn task_modify(&self, p: &Value) -> Result<Value, ApiError> {
        // First, because callers have always seen a missing `ref` before errors in
        // `set`.
        let target = ref_param(p)?;
        let ask = modify_ask(p)?;
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, target)?;
        let out = self.modify_within(&tx, &task, ask)?;
        tx.commit()?;
        Ok(out)
    }

    /// The change in the caller's transaction, of the `task` read in it. Only that
    /// row is authoritative: another process may have changed the task before the lock.
    pub(super) fn modify_within(
        &self,
        tx: &Transaction,
        task: &Task,
        ask: ModifyAsk,
    ) -> Result<Value, ApiError> {
        guard_rev(ask.expected_rev, task)?;

        // ONE instant for the whole modify (as `task_add` does): every date
        // field in `set` resolves `today`/`tomorrow` against the same clock —
        // per-field reads could resolve `due:"today"` and `wait:"today"` in
        // one call across midnight — and the stored `modified`/urgency pair
        // derives from it too.
        let now_ts = crate::clock::now();
        let set = with_moved_due(ask.set, task)?;
        let plan = Self::plan_modify(&set, task, now_ts)?;

        // #141/#142: the same cross-field checks `task_add` runs, over the
        // EFFECTIVE post-merge values — so a modify is caught whichever side
        // of either combination it moves: a `due` set past an untouched
        // `wait`, a `wait` set past an untouched `due`, an offset `remind`
        // added with no `due`, or `due` cleared out from under one.
        let due = plan.due.as_deref();
        check_dates_not_inverted(due, plan.scheduled.as_deref(), plan.wait.as_deref())?;
        check_remind_has_anchor(plan.remind_effective.as_deref(), due)?;
        if let Some(name) = &plan.project_target {
            require_live_project(tx, name)?;
        }
        // D236: one read — the check, and the claim the cancellation's write
        // clears, so `undo` can put it back.
        let mut closed = ClosedClaim::default();
        if plan.cancelling {
            closed = claim_close_guard(tx, task, ask.actor.as_deref(), ask.force_claim)?;
        }
        let wrote = plan.columns(task);
        let mut payload = set;
        payload.insert("before".into(), columns_json(tx, &task.id, &wrote)?);
        plan.write(tx, task, now_ts)?;
        // D390: what `undo` finds when nothing changed them since.
        payload.insert("after".into(), columns_json(tx, &task.id, &wrote)?);
        if let Some(by) = &closed.forced {
            payload.insert("claim_forced".into(), json!(by));
        }
        if let Some((by, until)) = &closed.stored {
            let claim = json!({ "holder": by, "expires": until });
            payload.insert("claim".into(), claim);
        }
        insert_event(tx, Entity::Task, &task.id, "modify", &payload.into())?;

        let new_rev = task.rev + 1;
        let mut out = json!({ "short_id": task.short_id, "_rev": new_rev, "set": plan.resolved() });
        with_title_change(&mut out, &task.title);
        Ok(out)
    }
}

impl ModifyPlan {
    /// D215: every column this writes, for `undo`. `tracked` and a cancellation
    /// of a running task write columns that are not in `assignments`.
    fn columns(&self, task: &Task) -> Vec<&'static str> {
        let mut wrote: Vec<&str> = self.assignments.iter().map(|(c, _)| *c).collect();
        if self.new_tracked_seconds.is_some() {
            wrote.extend(["tracked_seconds", "tracked_adjustment_seconds"]);
        }
        if self.cancelling && task.status == Status::Active {
            wrote.extend(["active_since", "tracked_seconds"]);
        }
        wrote
    }

    fn write(&self, tx: &Transaction, task: &Task, now_ts: Timestamp) -> Result<(), ApiError> {
        for (col, val) in &self.assignments {
            update_column(tx, &task.id, col, val)?;
        }
        // D98: an explicit correction, applied before the cancel branch below
        // reads a base to add the closing interval onto — so `tracked` and
        // `status:cancelled` in the same call compose (correct, then close)
        // rather than one silently overwriting the other.
        if let Some(secs) = self.new_tracked_seconds {
            tx.execute(
                // D166: an absolute total replaces whatever the corrections
                // added up to, so there is no adjustment left to report.
                "UPDATE tasks SET tracked_seconds=?1, tracked_adjustment_seconds=0 WHERE id=?2",
                params![secs, task.id],
            )?;
        }
        // Cancelling a running task closes its open interval into tracked time
        // and clears active_since, exactly as task.stop/task.done would.
        if self.cancelling && task.status == Status::Active {
            let elapsed = seconds_between(task.active_since.as_deref(), now_ts);
            let base = self.new_tracked_seconds.unwrap_or(task.tracked_seconds);
            tx.execute(
                "UPDATE tasks SET active_since=NULL, tracked_seconds=?1 WHERE id=?2",
                params![base + elapsed, task.id],
            )?;
        }
        let urgency = urgency::score_at(self.priority, self.due.as_deref(), &task.created, now_ts);
        // The operation instant, as the stored string — see `task_add`.
        tx.execute(
            "UPDATE tasks SET urgency=?1, rev=?2, modified=?3 WHERE id=?4",
            params![urgency, task.rev + 1, now_ts.to_string(), task.id],
        )?;
        Ok(())
    }

    /// Audit #174: the RESOLVED form of every field the call named, as stored:
    /// `due:"friday"` as its instant, `estimate:"90m"` as `PT90M`. The caller
    /// could not learn it otherwise without a second `task.get`.
    fn resolved(&self) -> serde_json::Map<String, Value> {
        let held = self.assignments.iter();
        held.map(|(k, v)| (k.to_string(), v.clone())).collect()
    }
}
