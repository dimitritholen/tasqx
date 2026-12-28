//! `task.done`: complete a task.

use super::claim_state::claim_close_guard;
use super::done_ask::{done_ask, DoneAsk};
use super::done_gates::{refuse_open_blockers, stamp_done_overrides};
use super::refusal::guard_rev;
use super::*;

/// D239: what a merge's completion found inside its transaction.
pub(in crate::engine) enum MergeDone {
    /// Completed, with `task.done`'s answer.
    Completed(Value),
    /// What holds it back, worded (checks not passed, open blockers).
    Held(String),
    /// No longer open: done or cancelled.
    NotOpen(Status),
    /// Completable, but there is no live delivery note to pin yet.
    NeedsNote,
}

/// D291: `task.done`'s delivery note. Its own event and rev come first, as
/// a separate `annotation.add` would have written them; answers the id it
/// wrote, which the completion pins (the newest id need not be it: a
/// backdated clock mints an id older than notes already there).
fn delivery_note(
    tx: &Transaction,
    task: &Task,
    body: Option<&str>,
    ts: &str,
) -> Result<Option<String>, ApiError> {
    let Some(body) = body else {
        return Ok(None);
    };
    let aid = crate::clock::uuid_v7().to_string();
    super::write_note(tx, task, &aid, body, ts)?;
    Ok(Some(aid))
}

/// Record the count a completion came with, and who gave it (D375), in its
/// event.
fn count_at_completion(
    tx: &Transaction,
    task: &Task,
    usage: &tokens::NewTokenUsage,
    actor: Option<&str>,
    payload: &mut Value,
) -> Result<(), ApiError> {
    payload["tokens"] = tokens::record_token_usage(tx, &task.id, usage)?;
    payload["tokens_by"] = json!(actor.unwrap_or(SHELL_HOLDER));
    Ok(())
}

impl Engine {
    /// `task.done` — complete a task. Param: `ref`. `pending|active -> done`;
    /// an active task's open interval is closed on the way, so finishing
    /// directly never silently loses the time already tracked.
    ///
    /// Also the point recurrence spawns the next instance and dependents may
    /// become unblocked — both consequences of the same commit, so history and
    /// state cannot disagree about them.
    pub fn task_done(&self, p: &Value) -> Result<Value, ApiError> {
        let ask = done_ask(p)?;
        let target = ref_param(p)?;
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, target)?;
        let (mut out, task) = self.done_within(&tx, task, &ask)?;
        tx.commit()?;
        self.done_hints(&mut out, &task, &ask)?;
        Ok(out)
    }

    /// `task.done` in the caller's transaction, of the `task` read in it: its
    /// answer and that task. The hints are the caller's to add, after its commit: one that cannot
    /// be read must not take the completion back.
    pub(super) fn done_within(
        &self,
        tx: &Transaction,
        task: Task,
        ask: &DoneAsk,
    ) -> Result<(Value, Task), ApiError> {
        match self.task_done_inner(tx, task, ask, None)? {
            (MergeDone::Completed(out), task) => Ok((out, task)),
            _ => Err(ApiError::internal("task.done answered without completing")),
        }
    }

    /// A merge's completion (D239). The decision is made here, inside the
    /// completing transaction and nowhere else: a task no longer open is
    /// [`MergeDone::NotOpen`], one with a check that has not passed or an
    /// open blocker is [`MergeDone::Held`] with the reasons worded, and one
    /// with no live note `pin` to pin as its delivery note is
    /// [`MergeDone::NeedsNote`] — the caller writes the note in its own commit
    /// and asks again. Only then is it completed, the note pinned by id. A
    /// merge also completes a backlog task: a merged PR is delivered work
    /// whatever the schedule said.
    pub(in crate::engine) fn task_done_merged(
        &self,
        p: &Value,
        pin: Option<&str>,
    ) -> Result<MergeDone, ApiError> {
        let ask = done_ask(p)?;
        let target = ref_param(p)?;
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, target)?;
        let (mut done, task) = self.task_done_inner(&tx, task, &ask, Some(pin))?;
        // The other answers wrote nothing.
        if let MergeDone::Completed(out) = &mut done {
            tx.commit()?;
            self.done_hints(out, &task, &ask)?;
        }
        Ok(done)
    }

    /// The completion in the caller's transaction.
    pub(super) fn task_done_inner(
        &self,
        tx: &Transaction,
        task: Task,
        ask: &DoneAsk,
        merge: Option<Option<&str>>,
    ) -> Result<(MergeDone, Task), ApiError> {
        guard_rev(ask.expected_rev, &task)?;
        if let Some(pin) = merge {
            if let Some(early) = self.merge_done_gate(tx, &task, pin)? {
                return Ok((early, task));
            }
        }
        let pin = merge.flatten();
        Self::done_status_gate(&task, merge.is_some())?;

        // D236, after the status check so the first refusal names the cause.
        // One read: the check, and the claim the UPDATE below clears.
        let closed = claim_close_guard(tx, &task, ask.actor.as_deref(), ask.force_claim)?;
        let (claim_forced, ended_claim) = (closed.forced, closed.stored);

        // D150, finding #626. Completing a task whose dependencies are still
        // open used to succeed in silence — on a store that KNEW, and had said
        // so through `blocked: true` on the same task a moment earlier. The
        // one moment the fact would have changed what the caller did next is
        // the moment it went unsaid.
        //
        // Refused, and not answered with a warning field on a success: a
        // warning on a success IS the silent shape #626 named. The caller that
        // did not read `blocked` does not read `warning` either, the dependency
        // graph is left saying something nobody acted on, and the store keeps
        // no record that anything unusual happened. A refusal has to be
        // answered — with `force`, which is then a fact on the completion event
        // that `report.outcomes` counts under `forced`. That is D138's shape
        // (count it, do not block it) applied one level up: the ACT is not
        // blocked, only the silent version of it.
        //
        // Read inside the transaction, like `dependency.add`'s `is_blocked`:
        // the check and the UPDATE it guards must see one serialized snapshot,
        // or a blocker closing in the gap decides the refusal.
        //
        // AFTER the status match on purpose: a done/cancelled/backlog task is
        // told the thing that actually stops it, rather than being sent to
        // close a blocker that would not have helped.
        //
        // `task.cancel` and the `modify` path to cancellation stay open with
        // no force at all. Cancelling blocked work is precisely what
        // cancelling is for — the usual reason a task sits behind a blocker
        // forever is that it should go away — and a cancel closes nothing that
        // depended on the blocker: it releases dependents (D11) rather than
        // claiming the work was carried out.
        let blockers = self.open_blockers(&task.id)?;
        if !ask.force {
            refuse_open_blockers(&task, &blockers)?;
        }

        let now_ts = crate::clock::now();
        let ts = now_ts.to_string();
        // If it was active, close the open interval into tracked time.
        let elapsed = if task.status == Status::Active {
            seconds_between(task.active_since.as_deref(), now_ts)
        } else {
            0
        };
        let total = task.tracked_seconds + elapsed;

        // A recurring template spawns its next instance on completion (D2).
        // Tags belong to the same locked snapshot as the template row.
        let template_tags = task_tags(tx, &task.id)?;
        let noted = delivery_note(tx, &task, ask.annotation.as_deref(), &ts)?;
        let revs = 1 + i64::from(noted.is_some());
        let pin = pin.or(noted.as_deref());
        // D165: the newest live note at this instant is the delivery note,
        // pinned so a note written after completion cannot displace it on the
        // card. Ordered by id, the order `annotations_page` pages in. D291: a
        // note this completion wrote is pinned by its id, not looked up.
        tx.execute(
            "UPDATE tasks SET status='done', completed=?1, active_since=NULL, \
             tracked_seconds=?2, rev=?3, modified=?4, delivered_annotation_id=COALESCE(?6, ( \
                 SELECT id FROM annotations WHERE task_id=?5 AND removed IS NULL \
                 ORDER BY id DESC LIMIT 1)) \
             WHERE id=?5",
            params![ts, total, task.rev + revs, ts, task.id, pin],
        )?;
        // #12: the done event carries the correlation record for this
        // completion — see `commands::Correlation` for why it lives in the
        // event payload rather than on the task row.
        // D215: `from` is the status this completion left, so `undo` can put it
        // back; with `interval_started` it also says how long the closed
        // interval was (`completed` minus the start).
        let mut done_payload = json!({ "completed": ts, "from": task.status.as_str() });
        // D236: the claim this completion ends, so `undo` can put it back.
        if let Some((by, until)) = &ended_claim {
            done_payload["claim"] = json!({ "holder": by, "expires": until });
        }
        // D189: completing a running task closes its interval, and names it.
        if task.status == Status::Active {
            done_payload["interval_started"] = json!(task.active_since);
        }
        ask.correlation.apply(&mut done_payload);
        // D150: the durable half of the override. Reaching here with blockers
        // in hand means `force` was passed, so this is the record of a
        // completion that went ahead of its dependencies — with WHICH ones
        // were open at that instant, which is the part nothing else can
        // reconstruct once they close. Short_ids and not titles: the event is
        // the fact, and a title is re-readable from the task.
        //
        // Written only when something was actually overridden. `force` on an
        // unblocked task overrode nothing, so the payload stays exactly as it
        // has always been — `report.outcomes` counts overrides, not callers
        // who pass the flag by habit.
        stamp_done_overrides(
            &mut done_payload,
            &blockers,
            claim_forced.as_deref(),
            [("tool", &ask.named.0), ("model", &ask.named.1)],
        );
        // #13: a self-report is one measurement row in the SAME transaction,
        // echoed in this done event's payload — NOT a second `token.add`
        // event, because one mutation writes exactly one event (the invariant
        // tests/engine/event_log.rs pins), and the completion is the occurrence the
        // measurement belongs to.
        if let Some(u) = &ask.usage {
            count_at_completion(tx, &task, u, ask.actor.as_deref(), &mut done_payload)?;
        }
        let checks_before =
            Self::pass_checks(tx, &task, &ask.checks_passed, ask.evidence.as_deref(), &ts)?;
        if !checks_before.is_empty() {
            done_payload["checks_before"] = json!(checks_before);
        }
        insert_event(tx, Entity::Task, &task.id, "done", &done_payload)?;

        // Spawn the next recurring instance in the SAME transaction: if this
        // fails, the whole completion rolls back — no orphan spawn, no event.
        let spawned = self.spawn_next(tx, &task, &template_tags, noted.as_deref(), &ts)?;

        // Which dependents just became fully unblocked?
        let unblocked = Self::compute_unblocked(tx, &task.id)?;

        let mut out = json!({
            "status": "done",
            "completed": ts,
            "unblocked": unblocked,
            // Finding #3 (audit-2026-09): `done` echoed no name of the task it
            // acted on, and the tracked-vs-estimate comparison — the entire
            // payoff of typing `est:2h` at capture time — was left for a
            // separate `show`. Both are already in hand from the row read
            // above, at no extra query.
            "short_id": task.short_id,
            "title": task.title,
            "tracked": iso_duration(total),
            "estimate": task.estimate,
        });
        // D150: the response half, additive and present only on a completion
        // that actually overrode something — the unblocked path answers byte
        // for byte as it did before, which is what every existing client reads.
        // `blocked_by` carries the `{short_id, title}` row `unmet_blockers`
        // already uses on `task.get`, so a caller reads one vocabulary for
        // blockers rather than two.
        if !blockers.is_empty() {
            out["forced"] = json!(true);
            out["blocked_by"] = json!(blockers
                .iter()
                .map(|b| json!({ "short_id": b.short_id, "title": b.title }))
                .collect::<Vec<_>>());
        }
        if let Some(sp) = spawned {
            out["spawned"] = sp;
        }
        Ok((MergeDone::Completed(out), task))
    }
}
