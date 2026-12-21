//! The measurement of one task or one session: which of its sources wins.

use std::path::PathBuf;

use jiff::Timestamp;

use super::locate::locate_transcripts_by_task_call;
use super::parser::normalize_tool_name;
use super::result::confidence_for;
use super::sources::{
    log_parse_samples, otlp_attribution, self_reported_attribution, transcript_gave_up,
};
use super::window::totals_in_window_refusing;
use super::{parser_for, AttributionResult, LocatedNeighbour, PendingAttribution};
use crate::error::ApiError;
use crate::tokens::SOURCE_LOG_PARSE;

#[cfg(test)]
mod tests;

/// The measurement of one task, or of one D247 fallback session when
/// `locate` is false: such a session is never located by call.
pub(super) fn compute_one(
    pa: &PendingAttribution,
    neighbours: &[LocatedNeighbour],
    locate: bool,
    now: Timestamp,
) -> Result<AttributionResult, ApiError> {
    let tool = normalize_tool_name(&pa.client.clone().unwrap_or_default());

    // A completion that already self-reported its spend (#13) is the
    // authoritative measurement for this task — a `token_usage` row was written
    // atomically with `task.done`. Reconstructing a second measurement (from the
    // OTLP buffer or a transcript) for the same window would double-count the
    // identical tokens in every roll-up. Terminate with a marker only, before the
    // telemetry and log-parse paths below, so neither can re-measure it.
    // D188 amends D50: without an explicit `transcript_path`, try to LOCATE the
    // session file(s) that recorded THIS task's own start/done call before
    // deciding a self-report is final. Only meaningful when there is no
    // explicit path (that is already the strongest anchor) and only
    // implemented for Claude Code today (`tokens::claude_code::{session_files,
    // contains_task_call}`); every other parser gets an empty result here and
    // falls back to today's rules untouched.
    //
    // Lazy (a closure, not a value computed up front): it walks the tool's
    // real default roots, and every caller that never actually reaches a use
    // of it — a self-reported task's early return below is the only OTHER one
    // that would have needed it, and OTLP or an explicit path both settle the
    // question first in every other branch — must not pay for, or risk, that
    // walk at all.
    let locate_by_call = || -> Vec<PathBuf> {
        pa.transcript_path
            .as_deref()
            .filter(|s| !s.is_empty())
            .is_none()
            .then(|| pa.client.as_deref().and_then(parser_for))
            .filter(|_| locate)
            .flatten()
            .map(|parser| {
                locate_transcripts_by_task_call(
                    parser,
                    &pa.short_id.to_string(),
                    &pa.task_id,
                    &pa.window_start,
                    &pa.window_end,
                )
            })
            .unwrap_or_default()
    };

    if pa.self_reported {
        return self_reported_attribution(pa, neighbours, tool, now, locate_by_call());
    }

    // Buffered OTLP telemetry (#18) is per-request, timestamped, and needs no
    // file I/O, so it is measured first. The D50 refusal applies here too:
    // OTLP samples are keyed by session, so two tasks with overlapping windows
    // over one session would double-count identically to the log-parse case.
    // Contested telemetry banks for no one.
    //
    // D111: a non-empty OTLP result no longer returns immediately. It used to
    // — "non-empty" was standing in for "complete", which it is not: a single
    // stray buffered sample outranked a full transcript for the same window.
    // The result is stashed instead, and log-parse below still runs; the two
    // are reconciled once both are known (see the tail of this function).
    let mut otel_result: Option<AttributionResult> = otlp_attribution(pa, now)?; // taken (not cloned) below

    // No NAMED transcript to compare against: without an explicit
    // `transcript_path`, log-parse falls back to `discover_samples`'s root
    // scan, which the module documents as a heuristic, non-deterministic
    // guess (`recompute_measurement`'s doc: "a root scan is not re-runnable
    // deterministically"). D111's "log-parse is the more complete source"
    // reasoning rests on comparing OTLP against a KNOWN, correlated
    // transcript (#79/D50's precedent, and the ticket's own repro: "a
    // complete transcript exists for the same window") — it does not extend
    // to preferring an unscoped filesystem scan over a session-verified OTLP
    // buffer. So a non-empty OTLP result still wins immediately, exactly as
    // before D111, whenever there is no explicit path to compare it to.
    if pa
        .transcript_path
        .as_deref()
        .filter(|s| !s.is_empty())
        .is_none()
    {
        if let Some(otel) = otel_result.take() {
            return Ok(otel);
        }
    }

    // No client, or a client tasqx has no parser for: log-parse cannot run at
    // all, so OTLP — if it found anything — is the only source with data and
    // still wins (D111 only changes the case where both sources have data).
    let Some(parser) = pa.client.as_deref().and_then(parser_for) else {
        return Ok(otel_result.unwrap_or_else(|| AttributionResult::empty(tool)));
    };

    let Some((samples, transcript_parsed, session_correlated, foreign_windows)) =
        log_parse_samples(pa, parser, neighbours, locate, now, locate_by_call)?
    else {
        return Ok(otel_result.unwrap_or_else(|| AttributionResult::empty(tool)));
    };

    let (totals, n, contested, sample_ids, model) = totals_in_window_refusing(
        &samples,
        &pa.window_start,
        &pa.window_end,
        &foreign_windows,
        &pa.consumed_sample_ids,
    );
    let found = totals.total() > 0;

    // D50: the window held samples, but every one is also claimed by at least
    // one other task's window — contested, banked for no one. Transient on the
    // SAME give-up deadline as the empty-window case below: transcript
    // timestamps are non-monotonic mid-write, so an uncontested line can still
    // arrive, and a terminal marker would permanently suppress it. The distinct
    // message keeps daemon stderr diagnosable ("contested" versus "no usage").
    //
    // Explicit-transcript path ONLY (`transcript_parsed`): discovery keeps its
    // deliberate terminal-on-first-tick doctrine — an empty discovery result
    // means "no candidate carried anything", and a contested one means the
    // same spend is already spoken for; neither has a named file to wait on,
    // so retrying for 24h would keep the task in the pending set for no gain.
    // (Contested TELEMETRY stays transient via the OTLP arm above.)
    if transcript_parsed && n == 0 && contested > 0 && !transcript_gave_up(now, &pa.window_end) {
        return Err(ApiError::internal(format!(
            "usage in window is contested: {}",
            pa.transcript_path.as_deref().unwrap_or_default()
        )));
    }

    // #73: an EXPLICIT transcript that parsed but holds nothing in the window is
    // "not yet", not "nothing". `tasqx done` runs inside the agent turn whose
    // usage it wants to count, and that turn's usage line is not written until the
    // turn ends — so for any task living entirely inside one turn, this is the
    // normal state at the only moment we look, not an edge case. Storing `found:
    // false` here made `has_attributed_event` terminal on a zero the real numbers
    // could never replace; in the field two of five tasks were lost that way
    // inside a single 500 ms tick.
    //
    // Same deadline as absent and unreadable, and for the same reason: a task
    // that genuinely cost nothing must still leave the pending set, or it is
    // retried forever. Only the explicit-path branch qualifies —
    // `transcript_parsed` is false for discovery, which has no named file to wait
    // on and whose empty result means "no candidate carried anything".
    if transcript_parsed && !found && !transcript_gave_up(now, &pa.window_end) {
        return Err(ApiError::internal(format!(
            "no usage in window yet: {}",
            pa.transcript_path.as_deref().unwrap_or_default()
        )));
    }

    let log_parse_result = AttributionResult {
        totals,
        samples: n,
        tool,
        source: SOURCE_LOG_PARSE,
        confidence: confidence_for(transcript_parsed, session_correlated),
        found,
        sample_ids,
        model,
        otel_disagreement: None,
    };

    // D111: log-parse is the more complete source (D50 precedent — see #79),
    // so it wins whenever it found anything, even though OTLP also found
    // something for this window. The OTLP total is not silently discarded:
    // it rides along as `otel_disagreement` so the daemon can surface it.
    // When log-parse found nothing — contested, empty, or gave up — OTLP is
    // the only source left standing and still wins, exactly as before D111.
    match otel_result {
        Some(otel) if log_parse_result.found => Ok(AttributionResult {
            otel_disagreement: Some(otel.totals.total()),
            ..log_parse_result
        }),
        Some(otel) if !log_parse_result.found => Ok(otel),
        _ => Ok(log_parse_result),
    }
}
