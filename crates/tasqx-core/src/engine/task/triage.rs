//! `task.triage`: accept, decline or merge away a proposal (D238).

use super::claim_state::claim_close_guard;
use super::refusal::guard_rev;
use super::triage_close::{close_proposal, Closing};
use super::*;

/// `task.triage`'s params, read before the write lock.
struct TriageParams {
    target: Value,
    action: String,
    reason: Option<String>,
    of: Option<Value>,
    expected_rev: Option<i64>,
    // D236: decline and duplicate close the task, so a live claim guards
    // them exactly as it guards `task.cancel`.
    actor: Option<String>,
    force_claim: bool,
}

fn parse_triage(p: &Value) -> Result<TriageParams, ApiError> {
    let target = ref_param(p)?.clone();
    let action = req_str(p, "action")?;
    if !Engine::TRIAGE_ACTIONS.contains(&action.as_str()) {
        return Err(ApiError::bad_request(format!(
            "action must be one of {} (got {action:?})",
            Engine::TRIAGE_ACTIONS.join(", ")
        )));
    }
    let reason = opt_str_nonempty(p, "reason")?;
    if reason.is_some() && action != "decline" {
        return Err(ApiError::bad_request(
            "`reason` goes with action `decline`; nothing was changed",
        ));
    }
    let of = p.get("of").filter(|v| !v.is_null()).cloned();
    refuse_misplaced_of(&action, of.as_ref())?;
    Ok(TriageParams {
        target,
        action,
        reason,
        of,
        expected_rev: opt_i64(p, "expected_rev")?,
        actor: opt_str_nonempty(p, "actor")?,
        force_claim: opt_bool(p, "force_claim")?.unwrap_or(false),
    })
}

/// `of` names the task a duplicate repeats: required there, refused elsewhere.
fn refuse_misplaced_of(action: &str, of: Option<&Value>) -> Result<(), ApiError> {
    match (action, of) {
        ("duplicate", None) => {
            return Err(ApiError::bad_request(
                "action `duplicate` needs `of`: the task this one repeats",
            ))
        }
        ("accept" | "decline", Some(_)) => {
            return Err(ApiError::bad_request(
                "`of` goes with action `duplicate`; nothing was changed",
            ))
        }
        _ => {}
    }
    Ok(())
}

fn refuse_unless_proposal(task: &Task) -> Result<(), ApiError> {
    if task.status != Status::Triage {
        return Err(ApiError::conflict(format!(
            "#{} is {}, not in triage: only a proposal can be accepted, declined or marked \
             a duplicate",
            task.short_id,
            task.status_text()
        )));
    }
    Ok(())
}

impl Engine {
    pub(crate) const TRIAGE_ACTIONS: [&'static str; 3] = ["accept", "decline", "duplicate"];

    /// `task.triage` — settle a proposal (D238). Params: `ref`, `action`
    /// (`accept`, `decline` or `duplicate`), `reason` (decline only: kept as a
    /// note), `of` (duplicate only: the task it repeats), `expected_rev`.
    ///
    /// `accept` stores `pending`, so the computed backlog still applies to a
    /// future `wait`/`scheduled`, and records an `accept` event that `undo`
    /// takes back. `decline` writes the reason note, then the `cancel` event,
    /// so `undo` puts the proposal back in triage. `duplicate` cancels it,
    /// moves its live notes to the original (each an `annotation.move`, D211),
    /// and links it to the original with `duplicates`; that link's event is
    /// written last, and `undo` refuses it by name rather than take back half.
    /// A task not in triage is a `conflict`.
    pub fn task_triage(&self, p: &Value) -> Result<Value, ApiError> {
        let params = parse_triage(p)?;
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, &params.target)?;
        guard_rev(params.expected_rev, &task)?;
        refuse_unless_proposal(&task)?;
        let original = self.duplicate_original(&tx, &task, params.of.as_ref())?;
        let actor = params.actor.as_deref();
        let claim = match params.action.as_str() {
            "accept" => None,
            _ => Some(claim_close_guard(&tx, &task, actor, params.force_claim)?),
        };
        let ts = now();
        let (moved, unblocked) = if let Some(claim) = &claim {
            let closing = Closing {
                reason: params.reason.as_deref(),
                original: original.as_ref(),
                claim,
            };
            close_proposal(&tx, &task, &closing, &ts)?
        } else {
            tx.execute(
                "UPDATE tasks SET status='pending', rev=?1, modified=?2 WHERE id=?3",
                params![task.rev + 1, ts, task.id],
            )?;
            insert_event(
                &tx,
                Entity::Task,
                &task.id,
                "accept",
                &json!({ "from": Status::Triage.as_str() }),
            )?;
            (0, Vec::new())
        };
        let after = self.resolve_ref_value_on(&tx, &json!(task.id))?;
        tx.commit()?;
        let mut out = json!({
            "short_id": task.short_id,
            "title": task.title,
            "action": params.action,
            "status": after.status_text(),
            "_rev": after.rev,
            "unblocked": unblocked,
        });
        if let Some(o) = &original {
            out["of"] = json!({ "short_id": o.short_id, "title": o.title });
            out["moved_annotations"] = json!(moved);
        }
        Ok(out)
    }

    /// The task a `duplicate` names in `of`, never the proposal itself.
    fn duplicate_original(
        &self,
        tx: &Transaction,
        task: &Task,
        of: Option<&Value>,
    ) -> Result<Option<Task>, ApiError> {
        let Some(r) = of else {
            return Ok(None);
        };
        let o = self.resolve_ref_value_on(tx, r)?;
        if o.id == task.id {
            return Err(ApiError::conflict(format!(
                "#{} cannot be a duplicate of itself — name the task it repeats in `of`",
                task.short_id
            )));
        }
        Ok(Some(o))
    }
}
