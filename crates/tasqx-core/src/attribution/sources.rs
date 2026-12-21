//! What each source says about one task: the self-report, the buffered
//! telemetry and the transcript. Also how long an unusable one is tried again.

use std::path::{Path, PathBuf};

use jiff::Timestamp;

use super::discovery::discover_samples;
use super::locate::foreign_windows_with_located;
use super::parser::normalize_tool_name;
use super::window::totals_in_window_refusing;
use super::{parser_for, AttributionResult, LocatedNeighbour, Parser, PendingAttribution};
use crate::error::ApiError;
use crate::tokens::{UsageSample, CONFIDENCE_HIGH, SOURCE_LOG_PARSE, SOURCE_OTEL};

#[cfg(test)]
mod tests;

/// How long after completion an explicit `transcript_path` that cannot be turned
/// into samples — absent, or present but unreadable — keeps being retried before
/// the task terminates with an empty marker. Transcripts are flushed
/// asynchronously and lag the completion hook, so a brief retry is correct — but
/// a path that is still unusable a full day later never will be (deleted,
/// rotated, wrong path, a directory, or owned by another user), and retrying it
/// forever keeps re-parsing it for the life of the daemon.
const TRANSCRIPT_GIVE_UP_SECS: i64 = 24 * 60 * 60;

pub(super) fn self_reported_attribution(
    pa: &PendingAttribution,
    neighbours: &[LocatedNeighbour],
    tool: String,
    now: Timestamp,
    located_transcripts: Vec<PathBuf>,
) -> Result<AttributionResult, ApiError> {
    // A self-report stays authoritative unless a transcript recording
    // this task's OWN call was just located — D188 supersedes it only
    // with that specific evidence, never with a window-overlap guess.
    // OTLP and blind discovery are both guesses, so a self-reported task
    // with no located transcript still terminates here exactly as before.
    if located_transcripts.is_empty() {
        return Ok(AttributionResult::empty(tool));
    }
    let Some(parser) = pa.client.as_deref().and_then(parser_for) else {
        return Ok(AttributionResult::empty(tool));
    };
    let mut samples = Vec::new();
    for f in &located_transcripts {
        if let Ok(mut s) = parser.samples_from_file(f) {
            samples.append(&mut s);
        }
    }
    let (totals, n, contested, sample_ids, model) = totals_in_window_refusing(
        &samples,
        &pa.window_start,
        &pa.window_end,
        &foreign_windows_with_located(&pa.foreign_windows, neighbours, &located_transcripts),
        &pa.consumed_sample_ids,
    );
    if n == 0 && contested > 0 && !transcript_gave_up(now, &pa.window_end) {
        return Err(ApiError::internal(format!(
            "usage in window is contested: located transcript for #{}",
            pa.short_id
        )));
    }
    let found = totals.total() > 0;
    if !found && !transcript_gave_up(now, &pa.window_end) {
        return Err(ApiError::internal(format!(
            "no usage in window yet: located transcript for #{}",
            pa.short_id
        )));
    }
    Ok(AttributionResult {
        totals,
        samples: n,
        tool,
        source: SOURCE_LOG_PARSE,
        confidence: CONFIDENCE_HIGH,
        found,
        sample_ids,
        model,
        otel_disagreement: None,
    })
}

pub(super) fn otlp_attribution(
    pa: &PendingAttribution,
    now: Timestamp,
) -> Result<Option<AttributionResult>, ApiError> {
    if !pa.otel_samples.is_empty() {
        let (totals, n, contested, sample_ids, model) = totals_in_window_refusing(
            &pa.otel_samples,
            &pa.window_start,
            &pa.window_end,
            &pa.foreign_windows,
            &pa.consumed_sample_ids,
        );
        if totals.total() > 0 {
            let otel_tool = normalize_tool_name(
                &pa.client
                    .clone()
                    .or_else(|| pa.otel_tool.clone())
                    .unwrap_or_default(),
            );
            return Ok(Some(AttributionResult {
                totals,
                samples: n,
                tool: otel_tool,
                source: SOURCE_OTEL,
                confidence: CONFIDENCE_HIGH,
                found: true,
                sample_ids,
                model,
                otel_disagreement: None,
            }));
        } else if n == 0 && contested > 0 && !transcript_gave_up(now, &pa.window_end) {
            // D50 symmetry: telemetry whose every in-window sample is claimed
            // by another task's window is contested, banked for no one — and
            // stays TRANSIENT on the shared give-up deadline, exactly like a
            // contested transcript. Falling through here would reach the
            // terminal empty paths and turn the contest into a permanent
            // zero.
            return Err(ApiError::internal(format!(
                "otlp usage in window is contested: session {}",
                pa.session_id.as_deref().unwrap_or_default()
            )));
        }
    }
    Ok(None)
}

/// What log-parse measures from: the samples, whether a named transcript
/// was parsed, whether its session is verified, and the foreign windows.
type LogParseInput = (Vec<UsageSample>, bool, bool, Vec<(String, String)>);

pub(super) fn log_parse_samples(
    pa: &PendingAttribution,
    parser: Parser,
    neighbours: &[LocatedNeighbour],
    locate: bool,
    now: Timestamp,
    locate_by_call: impl Fn() -> Vec<PathBuf>,
) -> Result<Option<LogParseInput>, ApiError> {
    Ok(Some(match pa.transcript_path.as_deref() {
        Some(path) if !path.is_empty() => {
            let file = Path::new(path);
            if !file.exists() {
                // A transcript that has not been flushed yet is transient, not
                // "no data": retry on a later tick rather than writing a wrong
                // zero-sample marker that would suppress the real numbers — but
                // only until the completion is old enough that the file is
                // never coming, then terminate so the task leaves the queue.
                if transcript_gave_up(now, &pa.window_end) {
                    return Ok(None);
                }
                return Err(ApiError::internal(format!(
                    "transcript not available yet: {path}"
                )));
            }
            let samples = match parser.samples_from_file(file) {
                Ok(samples) => samples,
                // Present but unreadable — a directory at that path, a
                // root-owned session file, a torn read of a file being written.
                // A read that failed once may succeed on the next tick, so this
                // is transient exactly like the absent case above and gets the
                // SAME deadline: without it the read fails identically on every
                // retry for the life of the daemon while the task never
                // terminates.
                Err(e) => {
                    if transcript_gave_up(now, &pa.window_end) {
                        return Ok(None);
                    }
                    return Err(e);
                }
            };
            // HIGH is earned only when the supplied session id is *verified*
            // against this transcript, not merely present: a stale or wrong id
            // must not masquerade as a high-trust correlation.
            let correlated = pa
                .session_id
                .as_deref()
                .filter(|s| !s.is_empty())
                .is_some_and(|sid| parser.session_matches(file, sid));
            (samples, true, correlated, pa.foreign_windows.clone())
        }
        // No explicit path: a session located by its own start/done call
        // (D188) is graded exactly like an explicit path whose session id
        // verified — HIGH — and gets the same "not found yet"/"contested"
        // retry as a named source, rather than discovery's one-shot terminal
        // doctrine. Nothing was located: fall back to today's window-overlap
        // discovery, which stays LOW.
        _ => {
            let located = locate_by_call();
            if located.is_empty() {
                let wanted: Vec<&str> = pa
                    .session_id
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .into_iter()
                    .collect();
                (
                    discover_samples(parser, &wanted, locate),
                    false,
                    false,
                    pa.foreign_windows.clone(),
                )
            } else {
                let mut samples = Vec::new();
                for f in &located {
                    if let Ok(mut s) = parser.samples_from_file(f) {
                        samples.append(&mut s);
                    }
                }
                let foreign =
                    foreign_windows_with_located(&pa.foreign_windows, neighbours, &located);
                (samples, true, true, foreign)
            }
        }
    }))
}

/// Whether an unusable explicit transcript — absent, or present but unreadable —
/// has been retried long enough to give up: true once `now` is more than
/// [`TRANSCRIPT_GIVE_UP_SECS`] past the completion instant. A `window_end` that
/// does not parse has no age to wait out, so it gives up at once.
pub(super) fn transcript_gave_up(now: Timestamp, window_end: &str) -> bool {
    match window_end.parse::<Timestamp>() {
        Ok(end) => now.duration_since(end).as_secs() > TRANSCRIPT_GIVE_UP_SECS,
        Err(_) => true,
    }
}
