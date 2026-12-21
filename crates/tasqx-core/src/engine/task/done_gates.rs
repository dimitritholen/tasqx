//! What holds a completion back, and what it records of the gates it went past.

use super::dependencies::OpenBlocker;
use super::done::MergeDone;
use super::refusal::article_for_status;
use super::*;

impl Engine {
    pub(super) fn merge_done_gate(
        &self,
        tx: &Connection,
        task: &Task,
        pin: Option<&str>,
    ) -> Result<Option<MergeDone>, ApiError> {
        if !matches!(
            task.status,
            Status::Pending | Status::Active | Status::Backlog
        ) {
            return Ok(Some(MergeDone::NotOpen(task.status)));
        }
        let held = self.merge_hold_back(tx, &task.id)?;
        if !held.is_empty() {
            return Ok(Some(MergeDone::Held(held)));
        }
        let pinned: i64 = tx.query_row(
            "SELECT COUNT(*) FROM annotations WHERE id = ?1 AND task_id = ?2 \
             AND removed IS NULL",
            params![pin, task.id],
            |r| r.get(0),
        )?;
        if pinned == 0 {
            return Ok(Some(MergeDone::NeedsNote));
        }
        Ok(None)
    }

    pub(super) fn done_status_gate(task: &Task, merging: bool) -> Result<(), ApiError> {
        match task.status {
            Status::Pending | Status::Active => {}
            Status::Backlog if merging => {}
            Status::Triage => return Err(Self::triage_refusal(task, "complete")),
            Status::Backlog => {
                return Err(ApiError::conflict(format!(
                    "cannot complete a backlog task (only pending|active -> done){}",
                    Self::backlog_escape_hint(task, crate::clock::now())
                )));
            }
            other => {
                return Err(ApiError::conflict(format!(
                    "cannot complete {} {} task (only pending|active -> done)",
                    article_for_status(other),
                    other.as_str()
                )));
            }
        }
        Ok(())
    }

    pub(super) fn pass_checks(
        tx: &Connection,
        task: &Task,
        checks_passed: &[String],
        evidence: Option<&str>,
        ts: &str,
    ) -> Result<Vec<Value>, ApiError> {
        // D138. Refused WHOLE rather than half-applied: a completion that
        // marked what it could and reported an error about the rest would
        // leave the caller unable to tell which happened, and this is inside
        // the same transaction as the completion, so the refusal takes the
        // completion with it.
        // D215: what each proven criterion held before, for `undo`.
        let mut checks_before: Vec<Value> = Vec::new();
        for named in checks_passed {
            // D291: a 1-based position, as `check.set` takes it, names the
            // check without its id; anything else is an id.
            let resolved;
            let id = match named.parse::<i64>() {
                Ok(n) if n >= 1 && named.bytes().all(|c| c.is_ascii_digit()) => {
                    resolved =
                        relationships::check_id_on(tx, task, relationships::CheckRef::Position(n))?;
                    &resolved
                }
                _ => named,
            };
            let prior: Option<(String, Option<String>)> = tx
                .query_row(
                    "SELECT state, evidence FROM checks WHERE id = ?1 AND task_id = ?2",
                    params![id, task.id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((state, ev)) = prior {
                checks_before.push(json!({ "id": id, "state": state, "evidence": ev }));
            }
            let changed = tx.execute(
                "UPDATE checks SET state = 'passed', evidence = COALESCE(?1, evidence), \
                 modified = ?2 WHERE id = ?3 AND task_id = ?4",
                params![evidence, ts, id, task.id],
            )?;
            if changed == 0 {
                return Err(relationships::no_such_check(tx, task, id)?);
            }
        }
        Ok(checks_before)
    }

    /// What holds a merged task back (D239), worded for its note: the checks
    /// that have not passed, then the open blockers. Empty when nothing does.
    pub(in crate::engine) fn merge_hold_back(
        &self,
        tx: &Connection,
        task_id: &str,
    ) -> Result<String, ApiError> {
        let mut unmet: Vec<String> = Vec::new();
        {
            let mut stmt = tx.prepare(
                "SELECT state, body FROM checks WHERE task_id = ?1 AND state <> 'passed' \
                 ORDER BY position",
            )?;
            let rows = stmt.query_map(params![task_id], |r| {
                Ok(format!(
                    "{} \"{}\"",
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?
                ))
            })?;
            for row in rows {
                unmet.push(row?);
            }
        }
        let blockers: Vec<String> = self
            .open_blockers(task_id)?
            .iter()
            .map(|b| format!("#{}", b.short_id))
            .collect();
        let mut why = Vec::new();
        if !unmet.is_empty() {
            let noun = if unmet.len() == 1 { "check" } else { "checks" };
            why.push(format!(
                "{} {noun} not passed: {}",
                unmet.len(),
                unmet.join("; ")
            ));
        }
        if !blockers.is_empty() {
            why.push(format!("blocked by {}", blockers.join(", ")));
        }
        Ok(why.join("; "))
    }
}

/// The overrides a `done` event records: the open blockers `force` went
/// past, whose live claim it went past (D236), and the `tool` and `model` the
/// caller named. One rule, not two: what the caller named is on the event
/// whether or not a measurement was written beside it. The measurement is
/// the fact about spend; the event is the audit of the call. They can differ
/// — the measurement's `tool` falls back to `client` and this does not — and
/// that is not drift to reconcile: this key records what was said, the
/// measurement records what was concluded.
pub(super) fn stamp_done_overrides(
    done_payload: &mut Value,
    blockers: &[OpenBlocker],
    claim_forced: Option<&str>,
    named: [(&str, &Option<String>); 2],
) {
    if !blockers.is_empty() {
        done_payload["forced"] = json!(true);
        done_payload["blocked_by"] = json!(blockers.iter().map(|b| b.short_id).collect::<Vec<_>>());
    }
    if let Some(by) = claim_forced {
        done_payload["claim_forced"] = json!(by);
    }
    for (key, value) in named {
        if let Some(v) = value {
            done_payload[key] = json!(v);
        }
    }
}

/// Refuse to complete `task` while any of `blockers` is still open; `force`
/// is the caller's way past it, checked by the caller.
pub(super) fn refuse_open_blockers(task: &Task, blockers: &[OpenBlocker]) -> Result<(), ApiError> {
    if blockers.is_empty() {
        return Ok(());
    }
    let named = blockers
        .iter()
        .map(|b| format!("#{} ({})", b.short_id, b.status))
        .collect::<Vec<_>>()
        .join(", ");
    Err(ApiError::conflict(format!(
        "cannot complete #{}: blocked by {named}; force:true (or --force) completes it \
         anyway and records the override",
        task.short_id
    )))
}
