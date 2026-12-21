//! The writes of a recompute: replace, locate, downgrade.

use super::classify::RecomputeAction;
use super::stored::StoredLogParse;
use super::*;
use crate::attribution::locate_backfill;
use crate::tokens::{CONFIDENCE_HIGH, CONFIDENCE_LOW, SOURCE_LOG_PARSE};

/// The previous state of every row a `channel_conflict` or `downgraded` write
/// is about to touch — the id, the confidence it carried, and its counts —
/// so the `tokens.attributed` marker that write appends is not the one place
/// in the store that forgets what it changed (#220). The `recomputed` arm
/// needs none of this: it already records the fresh row's own id and totals.
fn removed_measurements(rows: &[StoredLogParse]) -> Vec<Value> {
    rows.iter()
        .map(|r| {
            json!({
                "id": r.id,
                "tool": r.tool,
                "confidence": r.confidence,
                "input_tokens": r.input,
                "output_tokens": r.output,
                "cache_read_tokens": r.cache_read,
                "cache_creation_tokens": r.cache_creation,
            })
        })
        .collect()
}

/// A `TokenTotals` bucket (`u64`) clamped into the `i64` column it is stored
/// in — the same saturating cast `classify_task`'s own `clamp` closure
/// applies to a `RecomputedMeasurement`'s totals, factored out so the D188
/// backfill path (`token_recompute`'s `locate` arm) does not repeat it.
pub(super) fn clamp_u64(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

impl Engine {
    /// One D188 `locate` candidate of [`Self::token_recompute`]: its report
    /// entry and the spend it adds to the `after` total. A located window's
    /// sample ids join `claims`, and are written unless `dry_run`.
    pub(super) fn recompute_locate_one(
        &self,
        scan: &WindowScan,
        task_id: &str,
        short_id: i64,
        claims: &mut HashSet<String>,
        dry_run: bool,
    ) -> Result<(Value, i64), ApiError> {
        match locate_backfill(scan, task_id, &short_id.to_string(), claims) {
            Ok(rc) => {
                let usage = NewTokenUsage {
                    tool: rc.tool.clone().unwrap_or_default(),
                    source: SOURCE_LOG_PARSE.to_string(),
                    model: None,
                    input_tokens: clamp_u64(rc.totals.input),
                    output_tokens: clamp_u64(rc.totals.output),
                    cache_read_tokens: clamp_u64(rc.totals.cache_read),
                    cache_creation_tokens: clamp_u64(rc.totals.cache_creation),
                    total_tokens: 0,
                    confidence: CONFIDENCE_HIGH.to_string(),
                    extra: None,
                };
                let after = buckets(
                    usage.input_tokens,
                    usage.output_tokens,
                    usage.cache_read_tokens,
                    usage.cache_creation_tokens,
                );
                let after_total = usage
                    .input_tokens
                    .saturating_add(usage.output_tokens)
                    .saturating_add(usage.cache_read_tokens)
                    .saturating_add(usage.cache_creation_tokens);
                // Re-earned ids contest every later task in this pass,
                // exactly like a `classify_task` recompute's.
                claims.extend(rc.sample_ids.iter().cloned());
                if !dry_run {
                    self.recompute_locate(task_id, &usage, rc.samples, &rc.sample_ids)?;
                }
                let entry = json!({
                    "task": short_id,
                    "action": "locate",
                    "before": buckets(0, 0, 0, 0),
                    "after": after,
                });
                Ok((entry, after_total))
            }
            Err(reason) => {
                let entry = json!({
                    "task": short_id,
                    "action": "skipped",
                    "before": buckets(0, 0, 0, 0),
                    "after": Value::Null,
                    "reason": reason,
                });
                Ok((entry, 0))
            }
        }
    }

    /// Write one classified task's recompute through this module's own doors.
    pub(super) fn apply_recompute(
        &self,
        task_id: &str,
        action: RecomputeAction,
        rows: &[StoredLogParse],
    ) -> Result<(), ApiError> {
        match action {
            RecomputeAction::ChannelConflict => {
                self.recompute_replace(
                    task_id,
                    "channel_conflict",
                    None,
                    0,
                    &[],
                    &removed_measurements(rows),
                )?;
            }
            RecomputeAction::Recomputed {
                usage,
                samples,
                sample_ids,
            } => {
                self.recompute_replace(task_id, "recomputed", usage, samples, &sample_ids, &[])?;
            }
            RecomputeAction::Unchanged => {}
            RecomputeAction::Downgraded => {
                self.recompute_downgrade(task_id, &removed_measurements(rows))?;
            }
        }
        Ok(())
    }

    /// The recompute's row-replacing write door: inside ONE IMMEDIATE
    /// transaction, delete the task's log-parse rows, insert the recomputed
    /// survivor (when there is one), and append the recompute's
    /// `tokens.attributed` marker — the mutation's one event, carrying the
    /// recomputed `sample_ids` so pre-upgrade claims are backfilled. The old
    /// marker stays in the append-only log as provenance. Deliberately NOT
    /// [`Engine::token_attribute`]: that door's idempotency guard no-ops on
    /// every already-attributed task, and its one-event shape belongs to the
    /// live tick.
    ///
    /// `removed` (#220) is the pre-image of the rows this call is about to
    /// delete with no replacement — the `channel_conflict` arm's own case,
    /// since a fresh `usage` already answers the same question on the
    /// `recomputed` arm. Empty there, so its payload is unchanged.
    fn recompute_replace(
        &self,
        task_id: &str,
        action: &str,
        usage: Option<NewTokenUsage>,
        samples: usize,
        sample_ids: &[String],
        removed: &[Value],
    ) -> Result<(), ApiError> {
        let tx = self.begin_mutation()?;
        tx.execute(
            "DELETE FROM token_usage WHERE task_id = ?1 AND source = ?2",
            params![task_id, SOURCE_LOG_PARSE],
        )?;
        let mut payload = json!({ "recompute": true, "action": action, "samples": samples });
        if let Some(usage) = &usage {
            let measurement = record_token_usage(&tx, task_id, usage)?;
            payload["source"] = json!(usage.source);
            payload["tool"] = json!(usage.tool);
            payload["confidence"] = json!(usage.confidence);
            payload["totals"] = json!({
                "input_tokens": usage.input_tokens,
                "output_tokens": usage.output_tokens,
                "cache_read_tokens": usage.cache_read_tokens,
                "cache_creation_tokens": usage.cache_creation_tokens,
            });
            payload["measurement"] = measurement.get("id").cloned().unwrap_or(Value::Null);
        }
        if !sample_ids.is_empty() {
            payload["sample_ids"] = json!(sample_ids);
        }
        if !removed.is_empty() {
            payload["measurements"] = json!(removed);
        }
        insert_event(&tx, Entity::Task, task_id, "tokens.attributed", &payload)?;
        tx.commit()
    }

    /// The D188 backfill's write door (#817): insert the located `HIGH`
    /// measurement and append its own `tokens.attributed` marker, in one
    /// IMMEDIATE transaction. Unlike [`Engine::recompute_replace`] this never
    /// deletes: a `locate` candidate carries no log-parse row of its own by
    /// construction (`token_recompute` only calls this for a task absent from
    /// `stored`), so there is nothing to replace — only append. The task's
    /// self-report row is untouched, kept for audit exactly as D188 already
    /// keeps a superseded self-report on the live path.
    fn recompute_locate(
        &self,
        task_id: &str,
        usage: &NewTokenUsage,
        samples: usize,
        sample_ids: &[String],
    ) -> Result<(), ApiError> {
        let tx = self.begin_mutation()?;
        let measurement = record_token_usage(&tx, task_id, usage)?;
        let mut payload = json!({
            "recompute": true,
            "action": "locate",
            "samples": samples,
            "source": usage.source,
            "tool": usage.tool,
            "confidence": usage.confidence,
            "totals": {
                "input_tokens": usage.input_tokens,
                "output_tokens": usage.output_tokens,
                "cache_read_tokens": usage.cache_read_tokens,
                "cache_creation_tokens": usage.cache_creation_tokens,
            },
            "measurement": measurement.get("id").cloned().unwrap_or(Value::Null),
        });
        if !sample_ids.is_empty() {
            payload["sample_ids"] = json!(sample_ids);
        }
        insert_event(&tx, Entity::Task, task_id, "tokens.attributed", &payload)?;
        tx.commit()
    }

    /// The recompute's keep-but-distrust write door: strip the task's
    /// log-parse rows to `confidence=low` (counts untouched) and append the
    /// downgrade marker, in one transaction. No `sample_ids` here — an
    /// unreadable transcript is exactly the case where they cannot be
    /// re-derived; the task's OLD markers keep whatever claims they held.
    ///
    /// `measurements` (#220) is [`removed_measurements`] over the rows this
    /// call strips — the id and the confidence EACH ONE carried before this
    /// write, so the event names what changed instead of just that something
    /// did. Nothing is deleted here (the rows survive, only their confidence
    /// moves), but `--apply` is still a one-way door: `undo` refuses
    /// `tokens.attributed`, so an operator who disagrees with a downgrade
    /// needs this payload's ids to act on it at all — with them in hand,
    /// `token.remove` retracts the row outright, or a fresh `token.add`
    /// re-banks it at the confidence they believe is right.
    fn recompute_downgrade(&self, task_id: &str, measurements: &[Value]) -> Result<(), ApiError> {
        let tx = self.begin_mutation()?;
        tx.execute(
            "UPDATE token_usage SET confidence = ?1 WHERE task_id = ?2 AND source = ?3",
            params![CONFIDENCE_LOW, task_id, SOURCE_LOG_PARSE],
        )?;
        insert_event(
            &tx,
            Entity::Task,
            task_id,
            "tokens.attributed",
            &json!({
                "recompute": true,
                "action": "downgraded",
                "confidence": CONFIDENCE_LOW,
                "measurements": measurements,
            }),
        )?;
        tx.commit()
    }
}
