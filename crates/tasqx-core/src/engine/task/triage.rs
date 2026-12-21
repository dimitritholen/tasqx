//! `task.triage`: accept, decline or merge away a proposal (D238).

use super::claim_state::claim_close_guard;
use super::refusal::guard_rev;
use super::*;

impl Engine {
    /// The three ways out of triage (D238), each one call.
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
        let target = ref_param(p)?.clone();
        let action = req_str(p, "action")?;
        if !Self::TRIAGE_ACTIONS.contains(&action.as_str()) {
            return Err(ApiError::bad_request(format!(
                "action must be one of {} (got {action:?})",
                Self::TRIAGE_ACTIONS.join(", ")
            )));
        }
        let reason = opt_str_nonempty(p, "reason")?;
        if reason.is_some() && action != "decline" {
            return Err(ApiError::bad_request(
                "`reason` goes with action `decline`; nothing was changed",
            ));
        }
        let of = p.get("of").filter(|v| !v.is_null()).cloned();
        match (action.as_str(), &of) {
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
        let expected_rev = opt_i64(p, "expected_rev")?;
        // D236: decline and duplicate close the task, so a live claim guards
        // them exactly as it guards `task.cancel`.
        let actor = opt_str_nonempty(p, "actor")?;
        let force_claim = opt_bool(p, "force_claim")?.unwrap_or(false);

        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_value_on(&tx, &target)?;
        guard_rev(expected_rev, &task)?;
        if task.status != Status::Triage {
            return Err(ApiError::conflict(format!(
                "#{} is {}, not in triage: only a proposal can be accepted, declined or marked \
                 a duplicate",
                task.short_id,
                task.status_text()
            )));
        }
        let original = match &of {
            Some(r) => {
                let o = self.resolve_ref_value_on(&tx, r)?;
                if o.id == task.id {
                    return Err(ApiError::conflict(format!(
                        "#{} cannot be a duplicate of itself — name the task it repeats in `of`",
                        task.short_id
                    )));
                }
                Some(o)
            }
            None => None,
        };
        let closed = if action == "accept" {
            None
        } else {
            Some(claim_close_guard(
                &tx,
                &task,
                actor.as_deref(),
                force_claim,
            )?)
        };

        let ts = now();
        let mut rev = task.rev;
        let mut moved = 0usize;
        if action == "accept" {
            rev += 1;
            tx.execute(
                "UPDATE tasks SET status='pending', rev=?1, modified=?2 WHERE id=?3",
                params![rev, ts, task.id],
            )?;
            insert_event(
                &tx,
                Entity::Task,
                &task.id,
                "accept",
                &json!({ "from": Status::Triage.as_str() }),
            )?;
        } else {
            if let Some(body) = &reason {
                let note = crate::clock::uuid_v7().to_string();
                tx.execute(
                    "INSERT INTO annotations (id, task_id, body, created) VALUES (?1, ?2, ?3, ?4)",
                    params![note, task.id, body, ts],
                )?;
                insert_event(
                    &tx,
                    Entity::Task,
                    &task.id,
                    "annotation.add",
                    &json!({ "id": note, "body": body }),
                )?;
                rev += 1;
            }
            rev += 1;
            tx.execute(
                "UPDATE tasks SET status='cancelled', rev=?1, modified=?2 WHERE id=?3",
                params![rev, ts, task.id],
            )?;
            let mut payload = json!({ "from": Status::Triage.as_str() });
            if let Some(o) = &original {
                payload["duplicate_of"] = json!(o.id);
            }
            // D236: the claim this ends, so `undo` of a decline puts it back.
            if let Some(c) = &closed {
                if let Some((by, until)) = &c.stored {
                    payload["claim"] = json!({ "holder": by, "expires": until });
                }
                if let Some(by) = &c.forced {
                    payload["claim_forced"] = json!(by);
                }
            }
            insert_event(&tx, Entity::Task, &task.id, "cancel", &payload)?;
        }
        if let Some(o) = &original {
            let notes: Vec<String> = {
                let mut stmt = tx.prepare(
                    "SELECT id FROM annotations WHERE task_id = ?1 AND removed IS NULL ORDER BY id",
                )?;
                let rows = stmt.query_map(params![task.id], |r| r.get::<_, String>(0))?;
                rows.collect::<Result<_, _>>()?
            };
            for note in &notes {
                tx.execute(
                    "UPDATE annotations SET task_id = ?1 WHERE id = ?2",
                    params![o.id, note],
                )?;
                insert_event(
                    &tx,
                    Entity::Task,
                    &o.id,
                    "annotation.move",
                    &json!({ "id": note, "from": task.id, "to": o.id }),
                )?;
            }
            moved = notes.len();
            if moved > 0 {
                tx.execute(
                    "UPDATE tasks SET rev = rev + ?1, modified = ?2 WHERE id = ?3",
                    params![moved as i64, ts, o.id],
                )?;
                rev += moved as i64;
                tx.execute("UPDATE tasks SET rev=?1 WHERE id=?2", params![rev, task.id])?;
            }
            // The work that waited on the proposal now waits on the task it
            // repeats: each `depends_on` edge is re-pointed at the original,
            // as a `dependency.remove` and `dependency.add` on the dependent,
            // unless the new edge would close a cycle (or point a task at
            // itself), in which case the edge is only dropped.
            let dependents: Vec<(String, i64)> = {
                let mut stmt = tx.prepare(
                    "SELECT t.id, t.rev FROM dependencies d JOIN tasks t ON t.id = d.task_id \
                     WHERE d.depends_on_id = ?1 ORDER BY t.short_id",
                )?;
                let rows = stmt.query_map(params![task.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<Result<_, _>>()?
            };
            for (dep_id, dep_rev) in dependents {
                tx.execute(
                    "DELETE FROM dependencies WHERE task_id = ?1 AND depends_on_id = ?2",
                    params![dep_id, task.id],
                )?;
                insert_event(
                    &tx,
                    Entity::Task,
                    &dep_id,
                    "dependency.remove",
                    &json!({ "depends_on": task.id }),
                )?;
                let mut bump = 1i64;
                if dep_id != o.id && !super::reaches(&tx, &o.id, &dep_id)? {
                    tx.execute(
                        "INSERT OR IGNORE INTO dependencies (task_id, depends_on_id) \
                         VALUES (?1, ?2)",
                        params![dep_id, o.id],
                    )?;
                    insert_event(
                        &tx,
                        Entity::Task,
                        &dep_id,
                        "dependency.add",
                        &json!({ "depends_on": o.id }),
                    )?;
                    bump += 1;
                }
                tx.execute(
                    "UPDATE tasks SET rev = ?1, modified = ?2 WHERE id = ?3",
                    params![dep_rev + bump, ts, dep_id],
                )?;
            }
            super::graph::link_tasks(&tx, &task.id, &o.id, "duplicates", &ts)?;
            // The newest event, always — even when the link was already there
            // — so `undo` refuses the duplicate whole instead of taking back
            // only its cancel.
            insert_event(
                &tx,
                Entity::Task,
                &task.id,
                "duplicate",
                &json!({ "of": o.id, "moved": moved }),
            )?;
        }
        // A proposal can block other work; closing it releases them (D11).
        let unblocked = if action == "accept" {
            Vec::new()
        } else {
            Self::compute_unblocked(&tx, &task.id)?
        };
        let after = self.resolve_ref_value_on(&tx, &json!(task.id))?;
        tx.commit()?;

        let mut out = json!({
            "short_id": task.short_id,
            "title": task.title,
            "action": action,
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
}
