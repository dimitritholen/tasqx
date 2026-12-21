//! `token.add`: a measurement a caller reports.

use super::*;
use crate::tokens::{require_confidence, require_source, CONFIDENCE_HIGH, SOURCE_SELF_REPORT};

/// The `token_usage.extra` value one `token_add` idempotency key encodes to
/// (#221). JSON-wrapped, not the bare key, so the free-form `extra` column
/// stays extensible for whatever a later write door needs beside this one
/// without the two ever colliding on a bare string.
fn idempotency_extra(key: &str) -> String {
    json!({ "idempotency_key": key }).to_string()
}

impl Engine {
    // ---- token.add -----------------------------------------------------------

    /// Record one AI token measurement against a task.
    ///
    /// Deliberately does NOT bump the task's `rev` or `modified` — the
    /// `reminder_fire` precedent. A measurement is a fact about tokens already
    /// spent, not an edit to the task, and the writers of the later phases run
    /// *asynchronously after* completion (daemon attribution, OTLP receiver):
    /// a rev bump from one of those would spuriously break a client's
    /// `expected_rev` on a task the client never touched.
    pub fn token_add(&self, p: &Value) -> Result<Value, ApiError> {
        // D167: every missing required field in one refusal, `ref` first so
        // the list reads in the order every other task verb names them. One
        // per round trip taught a caller building the envelope by hand its
        // four required fields in four failed calls.
        require_all(p, &["ref", "tool", "source", "confidence"])?;
        let _ = ref_param(p)?;
        let source = req_str(p, "source")?;
        require_source(&source)?;
        let confidence = req_str(p, "confidence")?;
        require_confidence(&confidence)?;
        // #216 / D50: confidence describes verifiability, not preference — an
        // unverified claim does not become more checkable by being preferred,
        // and the trust hierarchy lives in `source`. The done-time self-report
        // path (`task.done`) never exposes `confidence` at all and forces
        // `medium` unconditionally; a self-report through this door must not
        // reach a trust tier that path can never claim. `medium` and `low`
        // stay open — a caller marking its own estimate as LESS trustworthy
        // than the default is not the inversion this refuses.
        if source == SOURCE_SELF_REPORT && confidence == CONFIDENCE_HIGH {
            return Err(ApiError::bad_request(
                "a self-report cannot claim confidence \"high\" — confidence describes \
                 verifiability, not preference, and an unverified claim is not made more \
                 checkable by being preferred (D50); send \"medium\" or \"low\""
                    .to_string(),
            ));
        }
        // #221: an optional caller-supplied idempotency key. Any MCP or HTTP
        // timeout the client retries otherwise doubles the ticket's recorded
        // cost, silently and with no way to remove either row — the
        // self-report twin of the OTLP replay this same finding named on the
        // telemetry side.
        let idempotency_key = opt_str_nonempty(p, "idempotency_key")?;
        let extra = idempotency_key.as_deref().map(idempotency_extra);
        let total_tokens = opt_token_count(p, "total_tokens")?;
        refuse_total_beside_split(
            total_tokens,
            [
                opt_token_count(p, "input_tokens")?,
                opt_token_count(p, "output_tokens")?,
                opt_token_count(p, "cache_read_tokens")?,
                opt_token_count(p, "cache_creation_tokens")?,
            ],
        )?;
        let usage = NewTokenUsage {
            tool: req_str(p, "tool")?,
            source,
            model: opt_str_nonempty(p, "model")?,
            input_tokens: opt_token_count(p, "input_tokens")?.unwrap_or(0),
            output_tokens: opt_token_count(p, "output_tokens")?.unwrap_or(0),
            cache_read_tokens: opt_token_count(p, "cache_read_tokens")?.unwrap_or(0),
            cache_creation_tokens: opt_token_count(p, "cache_creation_tokens")?.unwrap_or(0),
            total_tokens: total_tokens.unwrap_or(0),
            confidence,
            extra,
        };

        let tx = self.begin_mutation()?;
        let task = self.resolve_ref_on(&tx, p)?;

        // #221: a replay of the SAME idempotency key on the SAME task returns
        // the measurement that key already banked, unchanged — ahead of the
        // #208 check below, deliberately: the write this call would have made
        // already happened, so nothing about the store's current state (an
        // attribution that ran since, say) changes what a repeat of a past
        // success should answer.
        if let Some(marker) = &usage.extra {
            if let Some(existing) = tx
                .query_row(
                    &format!(
                        "SELECT {TOKEN_COLS} FROM token_usage WHERE task_id = ?1 AND extra = ?2 \
                         LIMIT 1"
                    ),
                    params![task.id, marker],
                    |r| measurement_from_row(r, 0),
                )
                .optional()?
            {
                return Ok(json!({ "short_id": task.short_id, "measurement": existing }));
            }
        }

        // #208 / D50, amended by D188: "one task never mixes channels" no
        // longer means "never two rows" — it means every roll-up drops a
        // self-report a HIGH row superseded (`rollup_measurements`). A HIGH existing
        // measurement (a located or session-verified transcript, or OTLP) is
        // never outranked by a self-report, so the self-report landing beside
        // it cannot double the ledger and is allowed through, kept for audit.
        // A non-HIGH existing measurement — a low-confidence discovery guess —
        // is still refused: THAT one really would have nothing above it and
        // would be silently doubled. Gated on `has_attributed_event` (not
        // merely "does a non-self-report row exist"): an empty
        // `tokens.attributed` marker — unknown client, or a window that
        // turned out to hold nothing — records no row, so there is nothing
        // for a self-report to conflict with.
        if usage.source == SOURCE_SELF_REPORT && has_attributed_event(&tx, &task.id)? {
            if let Some(existing) = tx
                .query_row(
                    &format!(
                        "SELECT {TOKEN_COLS} FROM token_usage \
                         WHERE task_id = ?1 AND source != ?2 ORDER BY id LIMIT 1"
                    ),
                    params![task.id, SOURCE_SELF_REPORT],
                    |r| measurement_from_row(r, 0),
                )
                .optional()?
            {
                let existing_source = existing["source"].as_str().unwrap_or_default();
                let (input, output) = (&existing["input_tokens"], &existing["output_tokens"]);
                let (cache_read, cache_creation) = (
                    &existing["cache_read_tokens"],
                    &existing["cache_creation_tokens"],
                );
                if existing["confidence"] != CONFIDENCE_HIGH {
                    return Err(ApiError::conflict(format!(
                        "task already carries a {existing_source} measurement from the \
                         automated attribution pipeline ({input} in / {output} out / \
                         {cache_read} cacheR / {cache_creation} cacheW tokens) — a self-report \
                         here would double the ledger; use `tokens.recompute` or remove the \
                         existing measurement first"
                    )));
                }
            }
        }

        let measurement = record_token_usage(&tx, &task.id, &usage)?;
        insert_event(&tx, Entity::Task, &task.id, "token.add", &measurement)?;
        tx.commit()?;

        Ok(json!({ "short_id": task.short_id, "measurement": measurement }))
    }
}
