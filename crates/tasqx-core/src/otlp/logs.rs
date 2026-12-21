//! One OTLP log export turned into samples, by each tool's own rules.

use serde_json::Value;

use super::attributes::{attr_str, attr_u64, nanos_to_rfc3339, read_unix_nanos};
use crate::tokens::UsageSample;

#[cfg(test)]
mod tests;

/// One raw per-request sample lifted from an OTLP export, before any task
/// attribution: the four-way [`UsageSample`] plus the correlation facts the
/// buffer needs to match it to a task later (`session_id`) and the tool that
/// emitted it. The engine writes these straight into `otlp_samples`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtlpSample {
    /// Which tool emitted the record (`claude-code`, `gemini-cli`, `codex`), as
    /// `tool_of` resolved it from the event's attribute namespace. Captured here
    /// because that namespace is the only place an exporter names itself, and it
    /// becomes the stored measurement's `tool` when the completing agent supplied
    /// no `client` of its own.
    pub tool: String,
    /// The correlating session/conversation id, from whichever of `SESSION_KEYS`
    /// this tool spells it with. `None` when the record carried none: such a
    /// sample is still buffered but can never be matched to a task — attribution
    /// looks the buffer up by session id alone — so it simply ages out under the
    /// retention prune.
    pub session_id: Option<String>,
    /// The timestamped four-way counts, already mapped onto tasqx's schema by the
    /// per-tool rules in `sample_from_record` (Codex's cached subset subtracted
    /// out of input, Gemini's thought tokens folded into output). That mapping
    /// mirrors the transcript parsers exactly, so a telemetry sample and a
    /// log-parsed one are directly comparable — which is what lets attribution
    /// choose either source for a task without changing what the numbers mean.
    pub sample: UsageSample,
}

// ---- OTLP/HTTP JSON -> UsageSample (pure, per-tool) -------------------------

/// The tool label stored for an OTLP export, keyed off the namespace prefix of
/// the event name (`claude_code…`, `gemini_cli…`, `codex…`, which
/// `sample_from_record` reads from the record body or the `event.name`
/// attribute). `None` for a namespace tasqx does not recognize — that record is
/// skipped rather than bucketed under a guessed tool, because a mislabelled
/// sample lands in some other tool's cost total where nothing downstream can
/// tell it from a real reading, and a missing sample is the cheaper failure.
///
/// The per-tool token arithmetic — Codex's `cached_input_tokens` being a SUBSET
/// of `input_tokens`, Gemini's thought tokens billing as output — is applied by
/// `sample_from_record`, which matches on the label returned here.
fn tool_of(event: &str) -> Option<&'static str> {
    if event.starts_with("claude_code") {
        Some("claude-code")
    } else if event.starts_with("gemini_cli") {
        Some("gemini-cli")
    } else if event.starts_with("codex") {
        Some("codex")
    } else {
        None
    }
}

/// The result of walking one OTLP export: the samples worth buffering, plus
/// how many records were recognized as coming from a known tool but could not
/// be turned into a sample (#222) — the count `dispatch` reports back to the
/// exporter as `rejectedLogRecords`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct LogsOutcome {
    /// Every record turned into a bufferable [`OtlpSample`].
    pub samples: Vec<OtlpSample>,
    /// Records recognized as coming from a known tool but dropped anyway —
    /// no usable timestamp, or no token counts at all.
    pub rejected: usize,
}

/// Extract every recognizable per-request sample from an OTLP/HTTP `LogsData`
/// JSON document. Walks `resourceLogs[].scopeLogs[].logRecords[]`, tolerating
/// missing levels. An unrecognized tool namespace is version tolerance
/// (`otlp.rs` docs) and never counts as rejected; a record from a KNOWN tool with
/// no usable timestamp or no token counts at all is a real, reportable drop.
/// Nothing here can panic on hostile input.
pub(crate) fn samples_from_otlp_logs(root: &Value) -> LogsOutcome {
    let mut out = LogsOutcome::default();
    let resource_logs = root.get("resourceLogs").and_then(Value::as_array);
    for rl in resource_logs.into_iter().flatten() {
        let scope_logs = rl.get("scopeLogs").and_then(Value::as_array);
        for sl in scope_logs.into_iter().flatten() {
            let records = sl.get("logRecords").and_then(Value::as_array);
            for record in records.into_iter().flatten() {
                match sample_from_record(record) {
                    RecordOutcome::Sample(sample) => out.samples.push(sample),
                    RecordOutcome::UnrecognizedTool => {}
                    RecordOutcome::Rejected => out.rejected += 1,
                }
            }
        }
    }
    out
}

/// Why [`sample_from_record`] did not yield a buffered sample. The distinction
/// that matters is whether the *tool* was recognized: an unrecognized
/// namespace is a future/foreign schema tasqx has never been taught (version
/// tolerance — must not read as a failure), while a recognized tool that
/// still can't be turned into a sample (no timestamp, no token counts at all)
/// is a genuine drop the exporter's own diagnostics should hear about.
enum RecordOutcome {
    Sample(OtlpSample),
    UnrecognizedTool,
    Rejected,
}

/// Map one OTLP log record onto a [`RecordOutcome`].
fn sample_from_record(record: &Value) -> RecordOutcome {
    let attrs = record.get("attributes").and_then(Value::as_array);

    // The event name lives in the record body for Claude Code / Codex, and in an
    // `event.name` attribute for Gemini CLI — accept either.
    let Some(event) = record
        .get("body")
        .and_then(|b| b.get("stringValue"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| attr_str(attrs, "event.name"))
    else {
        // No event name at all: there is no namespace to recognize, so this is
        // an unrecognizable shape rather than a known tool's malformed record.
        return RecordOutcome::UnrecognizedTool;
    };
    let Some(tool) = tool_of(&event) else {
        return RecordOutcome::UnrecognizedTool;
    };

    // From here the tool is known, so anything that stops this record from
    // becoming a sample is a reportable rejection, not silent tolerance.

    // Timestamp: nanoseconds since the epoch, as a JSON string or number. Fall
    // back to the observed time. A record with no usable time is unbucketable.
    let Some(ts) = read_unix_nanos(record, "timeUnixNano")
        .or_else(|| read_unix_nanos(record, "observedTimeUnixNano"))
        .and_then(nanos_to_rfc3339)
    else {
        return RecordOutcome::Rejected;
    };

    let (input, output, cache_read, cache_creation) = match tool {
        "codex" => {
            // Codex: `cached_input_tokens` is a *subset* of `input_tokens`, and
            // there is no cache-creation concept — mirror the file parser so the
            // four-field schema stays comparable across tools.
            let raw_input = attr_u64(attrs, "input_tokens");
            let cached = attr_u64(attrs, "cached_input_tokens");
            (
                raw_input.saturating_sub(cached),
                attr_u64(attrs, "output_tokens"),
                cached,
                0,
            )
        }
        "gemini-cli" => {
            // Gemini: thought tokens are billed as output; cached taken as-is
            // (not subtracted); no cache-creation counter. Mirrors the file parser.
            let output = attr_u64(attrs, "output_token_count")
                .saturating_add(attr_u64(attrs, "thoughts_token_count"));
            (
                attr_u64(attrs, "input_token_count"),
                output,
                attr_u64(attrs, "cached_content_token_count"),
                0,
            )
        }
        _ => {
            // Claude Code: four disjoint counters, taken as-is (its cache fields
            // are separate from input, exactly like its transcript usage block).
            (
                attr_u64(attrs, "input_tokens"),
                attr_u64(attrs, "output_tokens"),
                attr_u64(attrs, "cache_read_tokens"),
                attr_u64(attrs, "cache_creation_tokens"),
            )
        }
    };

    // A record with no tokens at all is a known tool's export that carried no
    // usage attributes (#222's exact repro) — a genuine drop, not noise from
    // an unrecognized shape, so it is rejected rather than silently skipped.
    if input == 0 && output == 0 && cache_read == 0 && cache_creation == 0 {
        return RecordOutcome::Rejected;
    }

    let session_id = SESSION_KEYS.iter().find_map(|k| attr_str(attrs, k));
    let model = MODEL_KEYS.iter().find_map(|k| attr_str(attrs, k));

    RecordOutcome::Sample(OtlpSample {
        tool: tool.to_string(),
        session_id,
        sample: UsageSample {
            id: None,
            ts,
            model,
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: cache_read,
            cache_creation_tokens: cache_creation,
        },
    })
}

/// Attribute keys that carry a task-correlating session/conversation id, tried
/// in order. Each tool spells it differently (`session.id`, Codex's
/// `conversation.id`), so the receiver accepts the union rather than one shape.
const SESSION_KEYS: [&str; 4] = [
    "session.id",
    "session_id",
    "conversation.id",
    "conversation_id",
];

/// Attribute keys that name the model, tried in order.
const MODEL_KEYS: [&str; 2] = ["model", "gen_ai.request.model"];
