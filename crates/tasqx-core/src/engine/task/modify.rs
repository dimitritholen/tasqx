//! `task.modify`: change fields of a task.

use super::claim_state::claim_close_guard;
use super::field_rules::{check_dates_not_inverted, check_remind_has_anchor, with_title_warning};
use super::modify_plan::ModifyPlan;
use super::refusal::stale_rev;
use super::*;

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
        // Preserve the public validation order without loading store state:
        // callers have always seen a missing `ref` before errors in `set`.
        let _ = ref_param(p)?;
        let set = req_object(p, "set").map_err(|e| {
            ApiError::bad_request(format!("{} (modify requires a `set` object)", e.message))
        })?;
        if set.is_empty() {
            return Err(ApiError::bad_request(
                "`set` must contain at least one field",
            ));
        }
        let expected_rev = opt_i64(p, "expected_rev")?;
        // D236: who is modifying, and whether a cancel may go past a claim.
        let actor = opt_str_nonempty(p, "actor")?;
        let force_claim = opt_bool(p, "force_claim")?.unwrap_or(false);

        // Store-dependent validation starts only after BEGIN IMMEDIATE. Another
        // process may have changed the row after request parsing but before this
        // lock; the transaction's row is the only authoritative one.
        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_on(&tx, p)?;

        // Optional optimistic concurrency.
        // D32: read through the typed layer. As `.and_then(Value::as_i64)` this
        // guard FAILED OPEN — `expected_rev: "1"` was indistinguishable from no
        // guard at all, so the stale write landed and the caller was told `ok`.
        if let Some(exp) = expected_rev {
            if exp != task.rev {
                // Finding #7 (audit-2026-09): every other refusal in this tool
                // names the mechanism and the next step (`undo`'s conflict is
                // four sentences of it); this one named two numbers. `data`
                // carries the current row so a retry costs one round trip —
                // `set` again with `expected_rev` bumped — not a `show` first.
                return Err(stale_rev(exp, &task));
            }
        }

        // ONE instant for the whole modify (as `task_add` does): every date
        // field in `set` resolves `today`/`tomorrow` against the same clock —
        // per-field reads could resolve `due:"today"` and `wait:"today"` in
        // one call across midnight — and the stored `modified`/urgency pair
        // below derives from it too.
        let now_ts = crate::clock::now();

        let ModifyPlan {
            priority,
            due,
            scheduled,
            wait,
            remind_effective,
            assignments,
            cancelling,
            project_target,
            new_tracked_seconds,
        } = Self::plan_modify(set, &task, now_ts)?;

        // #141/#142: the same cross-field checks `task_add` runs, over the
        // EFFECTIVE post-merge values — so a modify is caught whichever side
        // of either combination it moves: a `due` set past an untouched
        // `wait`, a `wait` set past an untouched `due`, an offset `remind`
        // added with no `due`, or `due` cleared out from under one.
        check_dates_not_inverted(due.as_deref(), scheduled.as_deref(), wait.as_deref())?;
        check_remind_has_anchor(remind_effective.as_deref(), due.as_deref())?;

        // The operation instant, as the stored string — see `task_add`.
        let ts = now_ts.to_string();
        let new_urg = urgency::score_at(priority, due.as_deref(), &task.created, now_ts);
        let new_rev = task.rev + 1;

        if let Some(name) = &project_target {
            require_live_project(&tx, name)?;
        }
        // D215: what every column this call writes held before it, for `undo`.
        // `tracked` and a cancellation of a running task write columns that
        // are not in `assignments`, so they are named here too. First reading
        // wins: the original value, whichever branch writes it first.
        // D236: one read — the check, and the claim the cancellation's write
        // clears, so `undo` can put it back.
        let (claim_forced, ended_claim) = if cancelling {
            let closed = claim_close_guard(&tx, &task, actor.as_deref(), force_claim)?;
            (closed.forced, closed.stored)
        } else {
            (None, None)
        };
        let mut before = serde_json::Map::new();
        let mut wrote: Vec<&str> = assignments.iter().map(|(c, _)| *c).collect();
        if new_tracked_seconds.is_some() {
            wrote.extend(["tracked_seconds", "tracked_adjustment_seconds"]);
        }
        if cancelling && task.status == Status::Active {
            wrote.extend(["active_since", "tracked_seconds"]);
        }
        for col in wrote {
            if !before.contains_key(col) {
                before.insert(col.to_string(), column_json(&tx, &task.id, col)?);
            }
        }
        for (col, val) in &assignments {
            update_column(&tx, &task.id, col, val)?;
        }
        // D98: an explicit correction, applied before the cancel branch below
        // reads a base to add the closing interval onto — so `tracked` and
        // `status:cancelled` in the same call compose (correct, then close)
        // rather than one silently overwriting the other.
        if let Some(secs) = new_tracked_seconds {
            tx.execute(
                // D166: an absolute total replaces whatever the corrections
                // added up to, so there is no adjustment left to report.
                "UPDATE tasks SET tracked_seconds=?1, tracked_adjustment_seconds=0 WHERE id=?2",
                params![secs, task.id],
            )?;
        }
        // tasqx audit #174 (D69 gap): `assignments` already holds the RESOLVED
        // form of every field this call named — `due:"friday"` as its ISO
        // instant, `estimate:"90m"` as `PT90M` — because that is what
        // `update_column` just wrote. The caller sent ambiguous NL text and
        // has had no way to learn what it parsed into short of a second
        // `task.get` round trip. Echoing it back is additive to the frozen
        // result (D56) and mirrors `task.add`'s D85 echo of the same class of
        // caller-can't-predict-the-parse value.
        let resolved_set: Value = Value::Object(
            assignments
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        );
        // Cancelling a running task closes its open interval into tracked time
        // and clears active_since, exactly as task.stop/task.done would.
        if cancelling && task.status == Status::Active {
            let elapsed = seconds_between(task.active_since.as_deref(), now_ts);
            let base = new_tracked_seconds.unwrap_or(task.tracked_seconds);
            tx.execute(
                "UPDATE tasks SET active_since=NULL, tracked_seconds=?1 WHERE id=?2",
                params![base + elapsed, task.id],
            )?;
        }
        tx.execute(
            "UPDATE tasks SET urgency=?1, rev=?2, modified=?3 WHERE id=?4",
            params![new_urg, new_rev, ts, task.id],
        )?;
        insert_event(&tx, Entity::Task, &task.id, "modify", &{
            let mut payload = set.clone();
            payload.insert("before".to_string(), Value::Object(before));
            if let Some(by) = &claim_forced {
                payload.insert("claim_forced".to_string(), json!(by));
            }
            if let Some((by, until)) = &ended_claim {
                payload.insert(
                    "claim".to_string(),
                    json!({ "holder": by, "expires": until }),
                );
            }
            Value::Object(payload)
        })?;
        tx.commit()?;

        let mut out = json!({ "short_id": task.short_id, "_rev": new_rev, "set": resolved_set });
        if let Some(title) = out["set"]["title"].as_str().map(str::to_string) {
            with_title_warning(&mut out, &title);
        }
        Ok(out)
    }
}
