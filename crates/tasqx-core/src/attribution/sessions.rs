//! One task's measurement over every session it was worked in (D247).

use jiff::Timestamp;

use super::compute::compute_one;
use super::parser::normalize_tool_name;
use super::{
    parser_for, AttributionResult, FallbackSession, LocatedNeighbour, Parser, PendingAttribution,
};
use crate::error::ApiError;
use crate::tokens::{
    TokenTotals, CONFIDENCE_HIGH, CONFIDENCE_LOW, CONFIDENCE_MEDIUM, SOURCE_LOG_PARSE,
};

#[cfg(test)]
mod tests;

/// Compute the attribution for one pending task from `pending_with_sessions`.
/// Does file I/O and MUST run with no engine lock held.
///
/// Returns `Err` only for a *transient* condition — an explicit `transcript_path`
/// that is not present yet (transcripts are written asynchronously and lag the
/// completion hook, research doc), one that is present but could not be read this
/// time, or a window whose every in-window sample is contested by another task's
/// window (D50 — banked for no one). The daemon treats that as a retry, never a
/// fatal error and never a stored marker. An unknown client or a discovery scan that finds nothing is
/// `Ok` with `found == false`: those terminate. So does EITHER transcript
/// failure — absent or unreadable — once the completion is more than
/// `TRANSCRIPT_GIVE_UP_SECS` old (`now` is used only for that cutoff): the two
/// share one deadline, because an unreadable path (a directory, a root-owned
/// file) repeats forever just as reliably as an absent one. A `window_end`
/// that does not parse gives up at once, see `transcript_gave_up`.
///
/// `neighbours` is `pa`'s [`LocatedNeighbour`] set from `pending_with_sessions`.
/// `sessions` is non-empty only for a `done` that carried no correlation and
/// fell back to the sessions on the task's starts (D247). Each session is
/// measured on its own, with its own client's parser and contested only by the
/// tasks sharing it, and the results are summed. A session is never located by
/// call: a plain `tasqx done` run from some other agent's shell would locate
/// that agent's transcript instead.
pub fn compute_attribution_sessions(
    pa: &PendingAttribution,
    neighbours: &[LocatedNeighbour],
    sessions: &[FallbackSession],
    now: Timestamp,
) -> Result<AttributionResult, ApiError> {
    if sessions.is_empty() {
        return compute_one(pa, neighbours, true, now);
    }
    let mut out =
        AttributionResult::empty(normalize_tool_name(&pa.client.clone().unwrap_or_default()));
    let mut unscoped_read: Vec<Parser> = Vec::new();
    let mut unscoped_otel: Vec<(Parser, AttributionResult)> = Vec::new();
    let mut unscoped_logs: Vec<(Parser, AttributionResult)> = Vec::new();
    for session in sessions {
        // Gemini and Copilot discovery cannot narrow to a session: every
        // session would read the same logs, so only the first one does. The
        // later ones still read their own buffered telemetry.
        let parser = session.client.as_deref().and_then(parser_for);
        let unscoped = parser.filter(|p| !matches!(p, Parser::ClaudeCode | Parser::Codex));
        let read_before = unscoped.is_some_and(|p| unscoped_read.contains(&p));
        // A neighbour naming this session's transcript by path alone reads
        // the same samples (#4191).
        let mut foreign_windows = session.foreign_windows.clone();
        foreign_windows.extend(
            neighbours
                .iter()
                .filter(|n| {
                    parser
                        .zip(n.canon_path.as_deref())
                        .is_some_and(|(p, path)| p.session_matches(path, &session.session_id))
                })
                .map(|n| n.window.clone()),
        );
        let one = PendingAttribution {
            client: session.client.clone().filter(|_| !read_before),
            session_id: Some(session.session_id.clone()),
            otel_samples: session.otel_samples.clone(),
            otel_tool: session.otel_tool.clone(),
            foreign_windows,
            ..pa.clone()
        };
        let result = compute_one(&one, &[], false, now)?;
        match unscoped {
            // Telemetry answers before discovery runs; only a log-parse result read the logs.
            Some(p) if result.source == SOURCE_LOG_PARSE => {
                unscoped_read.push(p);
                if result.found {
                    unscoped_logs.push((p, result));
                }
            }
            Some(p) if result.found => unscoped_otel.push((p, result)),
            _ => out = merge_results(out, result),
        }
    }
    // #4191: an unscoped tool's logs hold every session's spend, its telemetry
    // included, so they replace that tool's telemetry rather than add to it,
    // but only when they hold at least as much: a discovery that missed a file
    // (the cap, an unreadable one) must not lose the telemetry for good. The
    // telemetry they replace is kept as the passed-over total (D111).
    for (p, logs) in unscoped_logs {
        let (held, rest) = unscoped_otel.into_iter().partition(|(q, _)| *q == p);
        unscoped_otel = rest;
        let held: Vec<(Parser, AttributionResult)> = held;
        let held_total: u64 = held.iter().map(|(_, o)| o.totals.total()).sum();
        if logs.totals.total() >= held_total {
            let passed_over = (held_total > 0).then_some(held_total);
            out = merge_results(
                out,
                AttributionResult {
                    otel_disagreement: passed_over,
                    ..logs
                },
            );
        } else {
            for (_, otel) in held {
                out = merge_results(out, otel);
            }
        }
    }
    for (_, otel) in unscoped_otel {
        out = merge_results(out, otel);
    }
    Ok(out)
}

/// Two sessions' results as one measurement (D247): a side that found nothing
/// adds nothing. Otherwise counts and sample ids add up, the tool reads
/// `a+b` when they differ, the confidence is the lower one, a model and a
/// source are kept only when both agree (log-parse otherwise), and the
/// passed-over telemetry totals add up.
fn merge_results(a: AttributionResult, b: AttributionResult) -> AttributionResult {
    if !b.found {
        return a;
    }
    if !a.found {
        return b;
    }
    let rank = |c: &str| {
        [CONFIDENCE_LOW, CONFIDENCE_MEDIUM, CONFIDENCE_HIGH]
            .iter()
            .position(|k| *k == c)
    };
    AttributionResult {
        totals: TokenTotals {
            input: a.totals.input.saturating_add(b.totals.input),
            output: a.totals.output.saturating_add(b.totals.output),
            cache_read: a.totals.cache_read.saturating_add(b.totals.cache_read),
            cache_creation: a
                .totals
                .cache_creation
                .saturating_add(b.totals.cache_creation),
            unsplit: a.totals.unsplit.saturating_add(b.totals.unsplit),
        },
        samples: a.samples + b.samples,
        tool: if a.tool.split('+').any(|t| t == b.tool) {
            a.tool
        } else {
            format!("{}+{}", a.tool, b.tool)
        },
        source: if a.source == b.source {
            a.source
        } else {
            SOURCE_LOG_PARSE
        },
        confidence: if rank(a.confidence) <= rank(b.confidence) {
            a.confidence
        } else {
            b.confidence
        },
        found: true,
        sample_ids: [a.sample_ids, b.sample_ids].concat(),
        model: if a.model == b.model { a.model } else { None },
        otel_disagreement: match (a.otel_disagreement, b.otel_disagreement) {
            (None, None) => None,
            (x, y) => Some(x.unwrap_or(0).saturating_add(y.unwrap_or(0))),
        },
    }
}
