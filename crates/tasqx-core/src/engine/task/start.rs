//! `task.start`: run the clock on a task.

use super::claim_state::{claimed_elsewhere, live_claim_on, renew_on_start};
use super::holder::{clock_named, identity, SHELL_HOLDER};
use super::lease::{parse_lease, DEFAULT_LEASE_SECS};
use super::refusal::{article_for_status, guard_rev};
use super::*;

impl Engine {
    /// `task.start` — open a time interval. Params: `ref`, `keep`.
    ///
    /// `pending -> active` only; any other status is `conflict`, except an
    /// already-`active` task, which is idempotent and returns the interval it is
    /// already in. Without `keep`, D6's single-active rule auto-stops whatever
    /// else was running — the alternative is two clocks and no way to tell which
    /// one was the truth.
    pub fn task_start(&self, p: &Value) -> Result<Value, ApiError> {
        self.task_start_via(p, None)
    }

    /// `task.start`, naming what started the clock in the event payload
    /// (`via`, D239) without making it the clock's holder: the clock stays
    /// anonymous for D140, so any start may auto-stop it.
    pub(in crate::engine) fn task_start_via(
        &self,
        p: &Value,
        via: Option<&str>,
    ) -> Result<Value, ApiError> {
        let command = commands::parse_start_task(p)?;
        let expected_rev = opt_i64(p, "expected_rev")?;
        let claim_lease = Self::start_claim_lease(p)?;
        let tx = self.begin_mutation()?;
        let mut task = self.resolve_ref_value_on(&tx, &command.target)?;
        guard_rev(expected_rev, &task)?;
        // D291: `claim` takes the lease in this transaction, so a start
        // refused below rolls it back; `expected_rev` guarded the task before.
        if let Some(lease) = claim_lease {
            let holder = identity(command.holder.as_deref(), command.actor.as_deref());
            self.claim_within(&tx, &task, &holder, lease)?;
            task = self.resolve_ref_value_on(&tx, &command.target)?;
        }

        // D236: a live claim by another holder refuses the start — before the
        // already-running answer too, so a claimed running task is not
        // reported as started for somebody who does not hold it.
        let claim_now = crate::clock::now();
        let live_claim = live_claim_on(&tx, &task.id, claim_now)?;
        let starter = identity(command.holder.as_deref(), command.actor.as_deref());
        let starter = starter.as_str();
        if let Some((by, until)) = &live_claim {
            if by != starter {
                return Err(claimed_elsewhere(task.short_id, by, &until.to_string()));
            }
        }

        match task.status {
            Status::Active => {
                // Idempotent: already running, and no write (D236: renewing a
                // running task's lease is an explicit `task.claim`) — beyond
                // the claim a `claim: true` start just took.
                if claim_lease.is_some() {
                    tx.commit()?;
                }
                return Ok(commands::TaskStarted {
                    id: task.id,
                    interval_started: task.active_since,
                    short_id: task.short_id,
                    title: task.title,
                    already_running: true,
                    auto_stopped: Vec::new(),
                }
                .into());
            }
            Status::Pending => {}
            Status::Triage => return Err(Self::triage_refusal(&task, "start")),
            Status::Backlog => {
                return Err(ApiError::conflict(format!(
                    "cannot start a backlog task (only pending -> active){}",
                    Self::backlog_escape_hint(&task, crate::clock::now())
                )));
            }
            other => {
                return Err(ApiError::conflict(format!(
                    "cannot start {} {} task (only pending -> active)",
                    article_for_status(other),
                    other.as_str()
                )));
            }
        }

        let now_ts = crate::clock::now();
        let ts = now_ts.to_string();

        // D236: the holder's own start renews its lease, never shortening
        // it. No rev of its own: the start's UPDATE below is this call's one
        // bump.
        if let Some((by, until)) = &live_claim {
            renew_on_start(&tx, &task, by, *until, claim_now)?;
        }

        // D6 with D140 and D236. A start without `keep` auto-stops the
        // starter's own running clocks. A clock another identity owns is left
        // running when it is under that identity's live claim (its work,
        // allocated), and is otherwise D140's: a `conflict` when both the
        // start and that clock name somebody (stopping it would leave that
        // session's work untracked), the usual auto-stop when either is the
        // anonymous shell — two unknowns are not evidence of two parties.
        let starter_named = command.holder.is_some() || command.actor.is_some();
        let mut auto_stopped: Vec<commands::AutoStopped> = Vec::new();
        if !command.keep {
            type Active = (String, i64, Option<String>, i64, i64);
            let mut actives: Vec<Active> = Vec::new();
            {
                let mut stmt = tx.prepare(
                    "SELECT id, short_id, active_since, tracked_seconds, rev \
                     FROM tasks WHERE status = 'active'",
                )?;
                let rows = stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                })?;
                for row in rows {
                    actives.push(row?);
                }
            }
            for (aid, a_short_id, active_since, tracked, rev) in actives {
                let named = clock_named(&tx, &aid)?;
                let owner = named.as_deref().unwrap_or(SHELL_HOLDER);
                if owner != starter {
                    let claimed_by_owner =
                        live_claim_on(&tx, &aid, claim_now)?.is_some_and(|(by, _)| by == owner);
                    if claimed_by_owner {
                        continue;
                    }
                    if let (true, Some(held_by)) = (starter_named, named.as_deref()) {
                        return Err(ApiError::conflict(format!(
                            "#{a_short_id} is active and its clock is held by another session \
                             ({held_by}); stopping it here would leave that session's work \
                             untracked. Pass keep:true to run both clocks deliberately (D6), or \
                             wait for it to stop."
                        )));
                    }
                }
                let elapsed = seconds_between(active_since.as_deref(), now_ts);
                let elapsed_iso = iso_duration(elapsed);
                tx.execute(
                    "UPDATE tasks SET status='pending', active_since=NULL, \
                     tracked_seconds=?1, rev=?2, modified=?3 WHERE id=?4",
                    params![tracked + elapsed, rev + 1, ts, aid],
                )?;
                insert_event(
                    &tx,
                    Entity::Task,
                    &aid,
                    "stop",
                    // D189: the interval this closes, so a merge can place
                    // the close after its start whatever the clocks said.
                    &json!({
                        "reason": "auto_stop",
                        "tracked": elapsed_iso,
                        "interval_started": active_since,
                    }),
                )?;
                // #75: report what the stop loop already knows instead of
                // throwing it away — `task.start`'s own response used to say
                // nothing about the timer it just closed on the caller's
                // behalf.
                auto_stopped.push(commands::AutoStopped {
                    id: aid,
                    short_id: a_short_id,
                    tracked: elapsed_iso,
                });
            }
        }

        tx.execute(
            "UPDATE tasks SET status='active', active_since=?1, rev=?2, modified=?3 WHERE id=?4",
            params![ts, task.rev + 1, ts, task.id],
        )?;
        // #12: the start event is the durable half of the correlation record —
        // the attribution engine later pairs it with the done event to know
        // which session/transcript covered this interval.
        let mut start_payload = json!({ "interval_started": ts });
        command.correlation.apply(&mut start_payload);
        // D140: the durable half of the actor check. The next `task.start`
        // compares against THIS, so the record has to outlive the call —
        // `tasks` carries no column for it because a task holds a clock only
        // while it is active, and the event log is already the per-occurrence
        // record with its own timestamp (the same argument `Correlation` makes
        // for living here).
        if let Some(actor) = &command.actor {
            start_payload["actor"] = json!(actor);
        }
        // D236: whose clock this is for claim purposes — the resolved
        // identity, so a CLI `start --holder X` clock is X's while `actor`
        // above stays absent and D140's anonymous auto-stop is untouched.
        // Absent is the shell's, so a plain shell start's event is unchanged.
        if starter != SHELL_HOLDER {
            start_payload["holder"] = json!(starter);
        }
        if let Some(via) = via {
            start_payload["via"] = json!(via);
        }
        insert_event(&tx, Entity::Task, &task.id, "start", &start_payload)?;
        tx.commit()?;

        Ok(commands::TaskStarted {
            id: task.id,
            interval_started: Some(ts),
            short_id: task.short_id,
            title: task.title,
            already_running: false,
            auto_stopped,
        }
        .into())
    }

    /// `task.start`'s `claim` and `lease` (D291): the lease to claim with
    /// first, or `None`. A `lease` without `claim: true` is refused.
    fn start_claim_lease(p: &Value) -> Result<Option<i64>, ApiError> {
        let lease = opt_str_nonempty(p, "lease")?;
        match (opt_bool(p, "claim")?.unwrap_or(false), lease) {
            (true, Some(raw)) => Ok(Some(parse_lease(&raw)?)),
            (true, None) => Ok(Some(DEFAULT_LEASE_SECS)),
            (false, Some(_)) => Err(ApiError::bad_request("`lease` goes with `claim: true`")),
            (false, None) => Ok(None),
        }
    }
}
