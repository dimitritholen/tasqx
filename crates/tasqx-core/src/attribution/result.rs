//! What one attribution found, how far to trust it, and the call that stores it.

use serde_json::json;

use super::PendingAttribution;
use crate::engine::Engine;
use crate::error::ApiError;
use crate::tokens::{
    TokenTotals, CONFIDENCE_HIGH, CONFIDENCE_LOW, CONFIDENCE_MEDIUM, SOURCE_LOG_PARSE,
};

/// The confidence to stamp on a measurement, per the confidence rule in
/// `attribution.rs`.
/// `session_correlated` means a supplied session id was *verified* against the
/// parsed transcript (not merely that some id was present); HIGH is earned only
/// when the explicit path was parsed AND that correlation actually held.
pub(super) fn confidence_for(
    transcript_path_parsed: bool,
    session_correlated: bool,
) -> &'static str {
    match (transcript_path_parsed, session_correlated) {
        (true, true) => CONFIDENCE_HIGH,
        (true, false) => CONFIDENCE_MEDIUM,
        (false, _) => CONFIDENCE_LOW,
    }
}

/// The outcome of attributing one task: the four-way totals, how many samples
/// landed in the window, the tool name to store, and the confidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttributionResult {
    /// The four token buckets summed over the in-window samples. Kept four-way to
    /// the last hop (research rule #5): cache tokens cost a fraction of fresh ones
    /// and every tool defines them differently, so blending them into one number
    /// would destroy exactly what a cost report needs.
    pub totals: TokenTotals,
    /// How many samples landed *inside* the window — not how many the transcript
    /// or the buffer held. It is evidence for how [`totals`](Self::totals) was
    /// reached and is written only into the `tokens.attributed` event payload; the
    /// `token_usage` row has no such column.
    pub samples: usize,
    /// The tool label to store on the measurement: the completion's `client`,
    /// falling back on the telemetry path to the tool that emitted the buffered
    /// samples when the completion named none, and empty when neither is known.
    /// Free-form, unlike [`source`](Self::source) and
    /// [`confidence`](Self::confidence), which are closed vocabularies.
    pub tool: String,
    /// Where these tokens came from: `SOURCE_OTEL` when buffered telemetry won,
    /// `SOURCE_LOG_PARSE` otherwise. Stored on the measurement so a report can
    /// tell the two trust stories apart forever.
    pub source: &'static str,
    /// How much to trust these numbers, one of [`crate::tokens::TOKEN_CONFIDENCE`]
    /// and always one of the three constants named in the confidence rule in
    /// `attribution.rs`. It grades *how the samples were found* — explicit path versus
    /// discovery, session id verified or not — never how large or plausible the
    /// totals are.
    pub confidence: &'static str,
    /// True when the window held real spend (total > 0), so a `token_usage` row
    /// should be written. When false only the terminating `tokens.attributed`
    /// marker is written.
    pub found: bool,
    /// The ids of the samples summed into [`totals`](Self::totals), for the
    /// samples that carried one. Persisted in the `tokens.attributed` payload
    /// so later ticks can refuse these samples by identity, whatever their
    /// re-parsed stamps then say. Empty when no counted sample had an id.
    pub sample_ids: Vec<String>,
    /// The model every counted sample agreed on (#213) — `None` when no
    /// counted sample named one, or when they disagreed. A model is the one
    /// field that can ever turn four counts into money, and it must never be
    /// claimed beyond what the evidence actually said.
    pub model: Option<String>,
    /// D111: set when the OTLP buffer ALSO held a non-empty in-window result
    /// for this task but log-parse won anyway (the more complete source, D50
    /// precedent) — the OTLP total that was passed over, so the disagreement
    /// is visible on the measurement rather than silently discarded. `None`
    /// in the ordinary case: no OTLP data, or OTLP was the only source with
    /// data (unchanged from before D111).
    pub otel_disagreement: Option<u64>,
}

impl AttributionResult {
    /// A terminating "nothing to store" result (unknown client, or discovery
    /// found nothing). Still gets a `tokens.attributed` marker so the task never
    /// re-enters the pending set.
    pub(super) fn empty(tool: String) -> Self {
        AttributionResult {
            totals: TokenTotals::default(),
            samples: 0,
            tool,
            source: SOURCE_LOG_PARSE,
            confidence: CONFIDENCE_LOW,
            found: false,
            sample_ids: Vec::new(),
            model: None,
            otel_disagreement: None,
        }
    }
}

/// Production write seam: turn one computed result into the idempotent
/// `Engine::token_attribute` call. Kept here (not in the daemon) so the exact
/// param shape lives next to the code that builds it.
pub fn attribute_one(
    engine: &Engine,
    pa: &PendingAttribution,
    result: &AttributionResult,
) -> Result<bool, ApiError> {
    engine.token_attribute(&json!({
        "ref": pa.short_id,
        "source": result.source,
        "tool": result.tool,
        "model": result.model,
        "confidence": result.confidence,
        "samples": result.samples,
        "sample_ids": result.sample_ids,
        "input_tokens": result.totals.input,
        "output_tokens": result.totals.output,
        "cache_read_tokens": result.totals.cache_read,
        "cache_creation_tokens": result.totals.cache_creation,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confidence_follows_the_documented_rule() {
        assert_eq!(confidence_for(true, true), CONFIDENCE_HIGH);
        assert_eq!(confidence_for(true, false), CONFIDENCE_MEDIUM);
        assert_eq!(confidence_for(false, true), CONFIDENCE_LOW);
        assert_eq!(confidence_for(false, false), CONFIDENCE_LOW);
    }
}
