//! `task.claim` and `task.release` (D236).

use super::claim_state::{claimed_elsewhere, write_claim, ClaimOp};
use super::holder::claim_holder;
use super::lease::{lease_end, lease_is_live, parse_lease, DEFAULT_LEASE_SECS};
use super::refusal::{article_for_status, guard_rev};
use super::*;
use crate::datetime::local_day::clock::stamp_said;

impl Engine {
    /// `task.claim` — take, renew or take over a lease on a task (D236).
    /// Params: `ref`, `lease` (`estimate`'s duration grammar, default
    /// `DEFAULT_LEASE_SECS`, at most `MAX_LEASE_SECS`), `actor`.
    ///
    /// The holder is D140's actor key; a call naming none holds as `user`.
    /// A live lease held by someone else is `conflict`, naming the holder and
    /// the expiry. The same holder renews; an expired lease is anyone's, and a
    /// different holder taking it is a `takeover`. Liveness is read against the
    /// clock (D29's rule), so nothing sweeps expired leases.
    pub fn task_claim(&self, p: &Value) -> Result<Value, ApiError> {
        let target = ref_param(p)?.clone();
        let holder = claim_holder(p)?;
        let lease = match opt_str_nonempty(p, "lease")? {
            Some(raw) => parse_lease(&raw)?,
            None => DEFAULT_LEASE_SECS,
        };
        let expected_rev = opt_i64(p, "expected_rev")?;
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, &target)?;
        guard_rev(expected_rev, &task)?;
        let (op, expires) = self.claim_within(&tx, &task, &holder, lease)?;
        tx.commit()?;
        Ok(json!({
            "short_id": task.short_id,
            "title": task.title,
            "op": op.name(),
            "claimed_by": holder,
            "claim_expires": expires,
            "_rev": task.rev + 1,
        }))
    }

    /// The body of `task.claim` on an open transaction (D236), shared with
    /// `task.start`'s `claim` so a refused start takes its claim with it
    /// (D291). Writes the claim and its event; the caller commits.
    pub(super) fn claim_within(
        &self,
        tx: &rusqlite::Transaction,
        task: &Task,
        holder: &str,
        lease: i64,
    ) -> Result<(ClaimOp, String), ApiError> {
        if task.status.is_terminal() {
            return Err(ApiError::conflict(format!(
                "cannot claim {} {} task: only open work takes a claim",
                article_for_status(task.status),
                task.status.as_str()
            )));
        }
        // D236 beside D140: a running task is its clock owner's work, claimed
        // or not — the owner being the identity its start recorded.
        let now_ts = crate::clock::now();
        let held = Self::claim_on(tx, &task.id)?;
        if task.status == Status::Active {
            let clock = self.clock_holder_of(&task.id)?;
            if clock != holder {
                return Err(ApiError::conflict(format!(
                    "#{} is running on {clock}'s clock; it is that session's work, so it \
                     cannot be claimed by {holder}",
                    task.short_id
                )));
            }
        }
        let op = match held {
            Some((by, until)) if by == holder => {
                if lease_is_live(&until, now_ts) {
                    ClaimOp::Renew
                } else {
                    ClaimOp::Claim
                }
            }
            Some((by, until)) if lease_is_live(&until, now_ts) => {
                return Err(claimed_elsewhere(task.short_id, &by, &until));
            }
            Some((by, _)) => ClaimOp::Takeover(by),
            None => ClaimOp::Claim,
        };
        let expires = lease_end(now_ts, lease)?.to_string();
        write_claim(tx, task, holder, &expires, &op, true)?;
        Ok((op, expires))
    }

    /// `task.release` — give a claim up (D236). Params: `ref`, `actor`.
    ///
    /// Only the holder releases; a task with no claim, or one held by somebody
    /// else, is `conflict`. An expired lease of the caller's own releases too.
    pub fn task_release(&self, p: &Value) -> Result<Value, ApiError> {
        let target = ref_param(p)?.clone();
        let holder = claim_holder(p)?;
        let force_claim = opt_bool(p, "force_claim")?.unwrap_or(false);
        let expected_rev = opt_i64(p, "expected_rev")?;
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, &target)?;
        guard_rev(expected_rev, &task)?;
        let Some((by, until)) = Self::claim_on(&tx, &task.id)? else {
            return Err(ApiError::conflict(format!(
                "#{} is not claimed; there is nothing to release",
                task.short_id
            )));
        };
        // An expired lease is anyone's to clear, no `force_claim` needed; a
        // live one is the holder's, or `force_claim`'s.
        let live = lease_is_live(&until, crate::clock::now());
        if live && by != holder && !force_claim {
            return Err(held_by_another(task.short_id, &by, &until, &holder));
        }
        let forced = live && by != holder;
        let mut payload = json!({ "holder": by });
        if !live {
            payload["expired"] = json!(true);
        }
        if forced {
            payload["claim_forced"] = json!(by);
        }
        if by != holder {
            payload["by"] = json!(holder);
        }
        let ts = now();
        tx.execute(
            "UPDATE tasks SET claimed_by = NULL, claim_expires = NULL, rev = ?1, modified = ?2 \
             WHERE id = ?3",
            params![task.rev + 1, ts, task.id],
        )?;
        crate::storage::as_actor(Some(holder.clone()), || {
            insert_event(&tx, Entity::Task, &task.id, "release", &payload)
        })?;
        tx.commit()?;
        Ok(json!({
            "short_id": task.short_id,
            "title": task.title,
            "released_by": holder,
            "forced": forced,
            "_rev": task.rev + 1,
        }))
    }
}

/// The `conflict` of a release by who does not hold the claim.
fn held_by_another(short_id: i64, by: &str, until: &str, holder: &str) -> ApiError {
    ApiError::conflict(format!(
        "#{short_id} is claimed by {by} until {}, not by {holder}; only the holder \
         releases a claim, or force_claim:true (--force-claim) takes it from a holder \
         that is gone",
        stamp_said(until)
    ))
}
