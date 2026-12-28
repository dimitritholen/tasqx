//! Reading, guarding and writing the claim on a task (D236).

use super::holder::identity;
use super::lease::{lease_end, lease_is_live, DEFAULT_LEASE_SECS};
use super::*;
use crate::datetime::local_day::clock::stamp_said;

/// The holder's own fresh start renews its live lease to at least
/// [`DEFAULT_LEASE_SECS`] from `now`, never shortening it (D236), inside the
/// start's own rev bump. A start of a task already running writes nothing;
/// renewing there is an explicit `task.claim`.
pub(super) fn renew_on_start(
    tx: &rusqlite::Transaction,
    task: &Task,
    holder: &str,
    until: Timestamp,
    now: Timestamp,
) -> Result<(), ApiError> {
    let renewed = lease_end(now, DEFAULT_LEASE_SECS)?;
    if renewed > until {
        write_claim(
            tx,
            task,
            holder,
            &renewed.to_string(),
            &ClaimOp::Renew,
            false,
        )?;
    }
    Ok(())
}

/// The live claim on `task_id` as `(holder, expiry)`, or `None` when there is
/// none or it has run out at `now` (D236).
pub(crate) fn live_claim_on(
    conn: &rusqlite::Connection,
    task_id: &str,
    now: Timestamp,
) -> Result<Option<(String, Timestamp)>, ApiError> {
    Ok(Engine::claim_on(conn, task_id)?
        .filter(|(_, until)| lease_is_live(until, now))
        .and_then(|(by, until)| parse_ts(&until).map(|u| (by, u))))
}

/// What [`claim_close_guard`] found: the holder a `force_claim` overrode,
/// and the claim as stored (live or not), which a close records so `undo`
/// can put it back.
#[derive(Default)]
pub(super) struct ClosedClaim {
    pub(super) forced: Option<String>,
    pub(super) stored: Option<(String, String)>,
}

/// D236: stopping or closing (stop, done, cancel, a modify to cancelled) a
/// task under another holder's live claim is `conflict` unless
/// `force_claim`. One read of the claim serves the check and the event.
pub(super) fn claim_close_guard(
    tx: &rusqlite::Transaction,
    task: &Task,
    actor: Option<&str>,
    force_claim: bool,
) -> Result<ClosedClaim, ApiError> {
    let caller = identity(None, actor);
    let stored = Engine::claim_on(tx, &task.id)?;
    let live = stored
        .as_ref()
        .filter(|(_, until)| lease_is_live(until, crate::clock::now()));
    let forced = match live {
        Some((by, _)) if by == &caller => None,
        Some((by, until)) if !force_claim => {
            let message = format!(
                "#{} is claimed by {by} until {}; act as that holder (`actor`, or --holder \
                 on the CLI), or force_claim:true (--force-claim) to override it — the event \
                 records whose claim it overrode",
                task.short_id,
                stamp_said(until)
            );
            return Err(claim_conflict(message, by, until));
        }
        Some((by, _)) => Some(by.clone()),
        None => None,
    };
    Ok(ClosedClaim { forced, stored })
}

/// What a claim write is, and the event it logs (D236).
pub(super) enum ClaimOp {
    Claim,
    Renew,
    /// Another holder's expired lease, named.
    Takeover(String),
}

impl ClaimOp {
    /// The event op and `task.claim`'s `op` answer.
    pub(super) const fn name(&self) -> &'static str {
        match self {
            ClaimOp::Claim => "claim",
            ClaimOp::Renew => "renew",
            ClaimOp::Takeover(_) => "takeover",
        }
    }
}

/// Write `holder`'s lease and its event, the holder as the event's actor.
/// A takeover names who it took the expired lease from. `bump` writes this
/// call's one rev increment; a caller that bumps the rev itself
/// (`task.start`) passes false.
pub(super) fn write_claim(
    tx: &rusqlite::Transaction,
    task: &Task,
    holder: &str,
    expires: &str,
    op: &ClaimOp,
    bump: bool,
) -> Result<(), ApiError> {
    if bump {
        tx.execute(
            "UPDATE tasks SET claimed_by = ?1, claim_expires = ?2, rev = ?3, modified = ?4 \
             WHERE id = ?5",
            params![holder, expires, task.rev + 1, now(), task.id],
        )?;
    } else {
        tx.execute(
            "UPDATE tasks SET claimed_by = ?1, claim_expires = ?2 WHERE id = ?3",
            params![holder, expires, task.id],
        )?;
    }
    let mut payload = json!({ "holder": holder, "expires": expires });
    // One literal per op: the undo vocabulary guard (tests/engine/source_scans.rs)
    // reads each `insert_event` op as a string literal.
    crate::storage::as_actor(Some(holder.to_string()), || match op {
        ClaimOp::Claim => insert_event(tx, Entity::Task, &task.id, "claim", &payload),
        ClaimOp::Renew => insert_event(tx, Entity::Task, &task.id, "renew", &payload),
        ClaimOp::Takeover(from) => {
            payload["from"] = json!(from);
            insert_event(tx, Entity::Task, &task.id, "takeover", &payload)
        }
    })
}

/// The `conflict` a live lease held by someone else answers, naming both.
pub(super) fn claimed_elsewhere(short_id: i64, holder: &str, expires: &str) -> ApiError {
    let message = format!(
        "#{short_id} is claimed by {holder} until {}; wait for the lease to expire or \
         ask its holder to release it",
        stamp_said(expires)
    );
    claim_conflict(message, holder, expires)
}

/// A refusal over a live claim, with the claim as data: a client asks its
/// reader by the holder's name and not by this sentence (D376).
fn claim_conflict(message: String, holder: &str, expires: &str) -> ApiError {
    let data = json!({ "claimed_by": holder, "claim_expires": expires });
    ApiError::new(crate::ErrorCode::Conflict, message, Some(data))
}

/// D236: another holder's live claim refuses a start. With `force_claim` the
/// start ends that claim instead (D376): a task running on one holder's clock
/// under another's claim could be stopped by neither without force. It is a
/// `release` event, which is what a merge reads the claim from; the rev bump
/// is the start's own.
pub(super) fn claim_start_guard(
    tx: &rusqlite::Transaction,
    task: &Task,
    starter: &str,
    force_claim: bool,
) -> Result<(), ApiError> {
    let Some((by, until)) = live_claim_on(tx, &task.id, crate::clock::now())? else {
        return Ok(());
    };
    if by == starter {
        return Ok(());
    }
    if !force_claim {
        return Err(claimed_elsewhere(task.short_id, &by, &until.to_string()));
    }
    tx.execute(
        "UPDATE tasks SET claimed_by = NULL, claim_expires = NULL WHERE id = ?1",
        params![task.id],
    )?;
    let payload = json!({ "holder": by, "claim_forced": by, "by": starter });
    crate::storage::as_actor(Some(starter.to_string()), || {
        insert_event(tx, Entity::Task, &task.id, "release", &payload)
    })
}

impl Engine {
    /// The stored claim on `task_id`, live or not: `(holder, expires)`.
    pub(super) fn claim_on(
        conn: &rusqlite::Connection,
        task_id: &str,
    ) -> Result<Option<(String, String)>, ApiError> {
        let row: Option<(Option<String>, Option<String>)> = conn
            .query_row(
                "SELECT claimed_by, claim_expires FROM tasks WHERE id = ?1",
                params![task_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(match row {
            Some((Some(by), Some(until))) => Some((by, until)),
            _ => None,
        })
    }

    /// D236: the holder of `task_id`'s live claim, if there is one.
    pub(in crate::engine) fn live_claim_holder(
        &self,
        task_id: &str,
    ) -> Result<Option<String>, ApiError> {
        Ok(live_claim_on(&self.conn, task_id, crate::clock::now())?.map(|(by, _)| by))
    }
}
