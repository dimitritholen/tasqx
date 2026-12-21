//! The write of the async attribution: one measurement and the marker that
//! closes the task.

use super::*;
use crate::tokens::{
    require_confidence, require_source, CONFIDENCE_HIGH, SOURCE_LOG_PARSE, SOURCE_SELF_REPORT,
};

/// Upper bound on the `sample_ids` array [`Engine::token_attribute`] accepts.
/// The array lands verbatim in the `tokens.attributed` event payload and is
/// re-parsed on every pending-set build, so an unbounded one becomes a
/// permanent per-tick tax on the daemon. No real transcript window approaches
/// this (the store's biggest banked window held 41 samples); anything past it
/// is a caller error, not data.
const MAX_SAMPLE_IDS: usize = 4096;

/// True when this task's latest completion has already been attributed — the
/// async attribution dedupe record (the `already_reminded` precedent). A task is
/// attributed only when a `tokens.attributed` event exists *after* its most
/// recent `done` (rowid strictly greater), so a reopen + re-complete (which
/// appends a fresh `done` past the old marker, the log being append-only) is
/// re-attributed instead of being suppressed by the stale marker. Takes a
/// `&Connection` so it runs on the open `Transaction` (which derefs to
/// `Connection`), letting [`Engine::token_attribute`] re-check inside its own
/// write lock.
pub(super) fn has_attributed_event(conn: &Connection, task_id: &str) -> Result<bool, ApiError> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM events \
         WHERE entity_id = ?1 AND op = 'tokens.attributed' AND rowid > COALESCE( \
             (SELECT MAX(rowid) FROM events WHERE entity_id = ?1 AND op = 'done'), 0)",
        params![task_id],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

impl Engine {
    // ---- token.attribute (async attribution engine, #17) --------------------

    /// Idempotently record the tokens the async attribution engine reconstructed
    /// for one completed task, and mark the task attributed.
    ///
    /// Shaped like `scheduler::fire_one` and the reminder precedent: the dedupe
    /// record is an event (`tokens.attributed`), re-checked INSIDE this IMMEDIATE
    /// transaction so a restart, a racing tick, or a redelivery all converge on
    /// exactly one attribution per task. Like `reminder_fire` / `token_add` it
    /// does NOT bump the task's `rev`/`modified` — attribution runs
    /// asynchronously after completion and must never break a client's
    /// `expected_rev` on a task the client never touched.
    ///
    /// Exactly one event is written per call (the one-event-per-mutation
    /// invariant). A `token_usage` measurement row is inserted ONLY when real
    /// spend was found (total > 0); an unknown-client or empty-window task still
    /// gets the marker so it terminates and never re-enters the pending set. The
    /// heavy transcript parse happens in `crate::attribution`, off this lock and
    /// before this call.
    ///
    /// Returns `true` when this call performed the attribution, `false` when it
    /// was already attributed (the idempotent no-op path).
    pub fn token_attribute(&self, p: &Value) -> Result<bool, ApiError> {
        // `ref` first, so an empty call is refused over the same field every
        // other task verb names first.
        let _ = ref_param(p)?;
        let source = req_str(p, "source")?;
        require_source(&source)?;
        let confidence = req_str(p, "confidence")?;
        require_confidence(&confidence)?;
        let tool = req_str(p, "tool")?;
        // #213: the model every sample this measurement consumed agreed on,
        // when [`crate::attribution::attribute_one`] found one — the only
        // field that can ever turn four counts into money, and previously
        // discarded at this exact write site regardless of what the caller
        // computed.
        let model = opt_str_nonempty(p, "model")?;
        let samples = opt_u64(p, "samples")?.unwrap_or(0);
        // The identities of the samples this measurement consumed, when the
        // parser had any (Claude Code message ids). Persisted in the marker
        // payload so later ticks can refuse a consumed sample by id even after
        // a streamed re-emission moves its re-parsed timestamp across a window
        // edge (banked decisions are final; stamps are not).
        //
        // Read through the typed layer (D32), not `p.get(…).and_then(as_array)`.
        // The raw accessor maps a present-but-wrong-typed value onto the same
        // `None` as an absent one, so `sample_ids: "msg-1"` — or an array with a
        // number in it, which the old `filter_map(as_str)` dropped silently —
        // banked the measurement with no ids at all and answered ok. The whole
        // point of persisting them is refusing a re-emitted sample later; ids
        // that vanish on the way in take that refusal with them, and nothing
        // downstream can tell the difference between "the parser had none" and
        // "the caller sent them wrong".
        let sample_ids = opt_str_array(p, "sample_ids")?;
        if sample_ids.len() > MAX_SAMPLE_IDS {
            return Err(ApiError::bad_request(format!(
                "`sample_ids` holds {} entries — send at most {MAX_SAMPLE_IDS} \
                 (no real transcript window approaches that many samples)",
                sample_ids.len()
            )));
        }
        let input = opt_token_count(p, "input_tokens")?.unwrap_or(0);
        let output = opt_token_count(p, "output_tokens")?.unwrap_or(0);
        let cache_read = opt_token_count(p, "cache_read_tokens")?.unwrap_or(0);
        let cache_creation = opt_token_count(p, "cache_creation_tokens")?.unwrap_or(0);
        let total = input
            .saturating_add(output)
            .saturating_add(cache_read)
            .saturating_add(cache_creation);

        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_on(&tx, p)?;

        // Idempotency: a prior tick may already have attributed this task
        // (catch-up scans re-see everything). Re-check inside the write lock so
        // two racing daemons cannot both write a marker.
        if has_attributed_event(&tx, &task.id)? {
            return Ok(false);
        }

        // TOCTOU guard for "one task never mixes channels" (D50), narrowed by
        // D188: the pending set captured `self_reported` under an earlier
        // lock, and the tick then parsed the transcript UNLOCKED — a
        // self-report landing via `token.add` in that gap would otherwise be
        // joined by a log-parse row for the identical spend. A HIGH-confidence
        // measurement is exempt: it is a transcript located by, or verified
        // against, this task's own call, so it supersedes the self-report
        // rather than duplicating it, and every roll-up counts only the
        // higher tier. Anything less than HIGH still suppresses the insert —
        // the self-report stays authoritative, and the terminating marker is
        // written either way: the task IS measured, by one of the two.
        let self_reported_meanwhile =
            source == SOURCE_LOG_PARSE && confidence != CONFIDENCE_HIGH && {
                let n: i64 = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM token_usage \
                     WHERE task_id = ?1 AND source = ?2 LIMIT 1)",
                    params![task.id, SOURCE_SELF_REPORT],
                    |r| r.get(0),
                )?;
                n > 0
            };

        // A measurement row only when there is real spend to record; otherwise
        // just the marker. Either way, exactly one event.
        let payload = if total > 0 && !self_reported_meanwhile {
            let usage = NewTokenUsage {
                tool: tool.clone(),
                source: source.clone(),
                model: model.clone(),
                input_tokens: input,
                output_tokens: output,
                cache_read_tokens: cache_read,
                cache_creation_tokens: cache_creation,
                total_tokens: 0,
                confidence: confidence.clone(),
                extra: None,
            };
            let measurement = record_token_usage(&tx, &task.id, &usage)?;
            let mut payload = json!({
                "source": source,
                "tool": tool,
                "confidence": confidence,
                "samples": samples,
                "totals": {
                    "input_tokens": input,
                    "output_tokens": output,
                    "cache_read_tokens": cache_read,
                    "cache_creation_tokens": cache_creation,
                },
                "measurement": measurement.get("id").cloned().unwrap_or(Value::Null),
            });
            // Only when banking a measurement, and only when there are ids to
            // record: an empty array would say "consumed nothing" as loudly as
            // omission, and every payload byte lives in the event log forever.
            if !sample_ids.is_empty() {
                payload["sample_ids"] = json!(sample_ids);
            }
            payload
        } else {
            json!({ "samples": 0 })
        };
        insert_event(&tx, Entity::Task, &task.id, "tokens.attributed", &payload)?;
        tx.commit()?;

        Ok(true)
    }
}
