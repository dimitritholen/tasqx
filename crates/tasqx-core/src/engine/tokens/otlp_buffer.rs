//! The buffer of received OTLP samples: in, out, and `otlp.status`.

use rusqlite::Row;

use super::*;
use crate::otlp::OtlpSample;
use crate::tokens::SOURCE_OTEL;

#[cfg(test)]
mod tests;

/// How long a buffered OTLP sample is kept before opportunistic pruning (#18).
/// The buffer is a short-lived staging area between telemetry arriving and a task
/// completing; a task is normally attributed within seconds of `task.done`, so
/// 30 days is generous headroom that still bounds the table for a daemon that
/// runs for months. Pruning runs inside every ingest, so no separate sweeper
/// thread is needed.
const OTLP_RETENTION_SECS: i64 = 30 * 24 * 60 * 60;

/// The `otlp_samples` column list the INSERT in `otlp_ingest` and the SELECT
/// in `otlp_samples_for_session` share, kept in step with
/// [`usage_sample_from_row`] the way [`TOKEN_COLS`] pairs with
/// [`measurement_from_row`].
const OTLP_COLS: &str = "id, session_id, tool, ts, model, input_tokens, output_tokens, \
     cache_read_tokens, cache_creation_tokens, created";

/// Map an [`OTLP_COLS`] row into the emitting tool and its usage sample.
fn usage_sample_from_row(row: &Row) -> rusqlite::Result<(String, crate::tokens::UsageSample)> {
    Ok((
        row.get::<_, String>(2)?,
        crate::tokens::UsageSample {
            id: None,
            ts: row.get::<_, String>(3)?,
            model: row.get::<_, Option<String>>(4)?,
            input_tokens: row.get::<_, i64>(5)?.max(0) as u64,
            output_tokens: row.get::<_, i64>(6)?.max(0) as u64,
            cache_read_tokens: row.get::<_, i64>(7)?.max(0) as u64,
            cache_creation_tokens: row.get::<_, i64>(8)?.max(0) as u64,
        },
    ))
}

impl Engine {
    // ---- otlp buffer (local OTLP receiver, #18) ------------------------------

    /// Buffer raw per-request OTLP samples received over the opt-in telemetry
    /// channel (#18). These are NOT attributed to any task yet — they are matched
    /// to a task later by `session_id` + time window — so unlike every other
    /// mutation here there is deliberately **no** task event and **no** `rev`
    /// bump: nothing about a task changed, only the staging buffer grew. The
    /// IMMEDIATE transaction is still taken to serialize the write and to fold the
    /// opportunistic retention prune into the same commit; there is no entity to
    /// read-back because a raw append correlates to no task.
    ///
    /// Returns the number of rows actually inserted — which, since #221, can
    /// be fewer than `samples.len()` when the batch replays a record already
    /// buffered.
    pub(crate) fn otlp_ingest(&self, samples: &[OtlpSample]) -> Result<usize, ApiError> {
        if samples.is_empty() {
            return Ok(0);
        }
        let created = now();
        let tx = self.begin_mutation()?;
        let mut inserted = 0usize;
        for s in samples {
            // Client-supplied counts can exceed i64 in theory; clamp rather than
            // fail the whole export on one absurd row (the export is best-effort).
            let clamp = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
            let input = clamp(s.sample.input_tokens);
            let output = clamp(s.sample.output_tokens);
            let cache_read = clamp(s.sample.cache_read_tokens);
            let cache_creation = clamp(s.sample.cache_creation_tokens);
            // #221: the row's id is derived from the record's own natural
            // identity (timestamp + session + tool + the four counts) rather
            // than minted fresh, so a replayed export — which `otlp.rs`'s
            // own header notes is a KNOWN condition ("/v1/metrics answers 200
            // so an exporter configured for both does not retry-storm") —
            // computes the SAME id and `INSERT OR IGNORE` makes the replay
            // free instead of a second row. Two samples that genuinely differ
            // in even one count are different spends and get different ids;
            // model is deliberately excluded from the key, matching the
            // suggested natural key, since it never varies for one physical
            // request the way a retried export's counts do not either.
            let natural_key = format!(
                "{}\u{1}{}\u{1}{}\u{1}{}\u{1}{}\u{1}{}\u{1}{}",
                s.session_id.as_deref().unwrap_or(""),
                s.tool,
                s.sample.ts,
                input,
                output,
                cache_read,
                cache_creation,
            );
            let id = Uuid::new_v5(&Uuid::NAMESPACE_URL, natural_key.as_bytes()).to_string();
            let rows = tx.execute(
                &format!(
                    "INSERT OR IGNORE INTO otlp_samples ({OTLP_COLS}) \
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"
                ),
                params![
                    id,
                    s.session_id,
                    s.tool,
                    s.sample.ts,
                    s.sample.model,
                    input,
                    output,
                    cache_read,
                    cache_creation,
                    created,
                ],
            )?;
            inserted += rows;
        }
        // Opportunistic retention prune, in the same transaction. An unresolvable
        // cutoff (clock underflow) yields "" and deletes nothing — never a panic.
        let cutoff = crate::clock::now()
            .checked_sub(jiff::SignedDuration::from_secs(OTLP_RETENTION_SECS))
            .map(|t| t.to_string())
            .unwrap_or_default();
        tx.execute(
            "DELETE FROM otlp_samples WHERE created < ?1",
            params![cutoff],
        )?;
        tx.commit()?;
        Ok(inserted)
    }

    /// Buffered OTLP samples for one session, oldest first, with the tool that
    /// emitted the first of them. Read during the attribution pending-set build
    /// (a cheap indexed query, safe under the short engine lock) so the compute
    /// step can prefer telemetry over log-parsing without any file I/O. An empty
    /// or missing session id never matches, so it returns nothing.
    pub(crate) fn otlp_samples_for_session(
        &self,
        session_id: &str,
    ) -> Result<(Vec<crate::tokens::UsageSample>, Option<String>), ApiError> {
        if session_id.is_empty() {
            return Ok((Vec::new(), None));
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {OTLP_COLS} FROM otlp_samples WHERE session_id = ?1 ORDER BY ts, id"
        ))?;
        let rows = stmt.query_map(params![session_id], usage_sample_from_row)?;
        let mut samples = Vec::new();
        let mut tool = None;
        for r in rows {
            let (t, s) = r?;
            if tool.is_none() {
                tool = Some(t);
            }
            samples.push(s);
        }
        Ok((samples, tool))
    }

    /// `otlp.status` (#222): the only surface that answers "is telemetry
    /// reaching tasqx" — before this, the answer required opening the SQLite
    /// file directly. `received` is every buffered row still inside the
    /// `OTLP_RETENTION_SECS` window; `attributed` is how many of those turned
    /// into a `source=otel` measurement; `orphaned` is the rest — rows nothing
    /// will ever attribute (no session id, a contested window, or a task that
    /// never completed) and that the retention prune is the only thing that
    /// will eventually clear. `last_seen` is the newest sample's timestamp, or
    /// `None` on an empty buffer, so a misconfigured exporter that stopped
    /// sending is visible as a stale clock rather than silence indistinguishable
    /// from "never configured".
    ///
    /// `orphaned` is `received.saturating_sub(attributed)` rather than a second
    /// query some other way to reconcile the two counts: `otlp_samples` and
    /// `token_usage` are never joined (a sample carries no `task_id`, see the
    /// schema comment in storage/schema.rs), so there is no query that could count
    /// "this specific sample was attributed" — only how many of each exist.
    pub fn otlp_status(&self) -> Result<Value, ApiError> {
        let received: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM otlp_samples", [], |r| r.get(0))?;
        let attributed: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM token_usage WHERE source = ?1",
            params![SOURCE_OTEL],
            |r| r.get(0),
        )?;
        let last_seen: Option<String> =
            self.conn
                .query_row("SELECT MAX(ts) FROM otlp_samples", [], |r| r.get(0))?;
        Ok(json!({
            "received": received,
            "attributed": attributed,
            "orphaned": received.saturating_sub(attributed),
            "last_seen": last_seen,
        }))
    }
}
