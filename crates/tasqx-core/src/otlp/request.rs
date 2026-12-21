//! The answer to one parsed request, and the hint a wrong exporter gets once.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::logs::samples_from_otlp_logs;
use crate::engine::Engine;
use crate::http::HttpRequest;
use crate::log::Logger;

#[cfg(test)]
mod tests;

/// The OTLP/HTTP success body when nothing was dropped. An empty
/// `partialSuccess` means "accepted, nothing rejected" — the response every
/// OTLP exporter expects on a 200.
const PARTIAL_SUCCESS: &str = r#"{"partialSuccess":{}}"#;

/// Route one parsed request. Only POST reaches here (non-POST is rejected in
/// `read_http_request`). `/v1/logs` and `/v1/metrics` are accepted; only logs
/// are parsed (see `otlp.rs`). Any other path is `404`.
pub(super) fn dispatch(
    req: &HttpRequest,
    engine: &Arc<Mutex<Engine>>,
    log: &ReceiverLog,
) -> (u16, String) {
    // Strip a query string; OTLP exporters do not use one, but be lenient.
    let path = req.path.split(['?', '#']).next().unwrap_or(&req.path);
    if path != "/v1/logs" && path != "/v1/metrics" {
        return (404, "not found".to_string());
    }
    // #236.6: `http/protobuf` is OTel's default protocol — what an exporter
    // sends if it follows generic OpenTelemetry docs rather than tasqx's own
    // (which says JSON). This receiver is JSON-only and always was; a body
    // declared `application/x-protobuf` can never parse as JSON, so today
    // that already 400s — this only replaces the bare "invalid json" with the
    // one diagnostic that actually gets a misconfigured exporter fixed. Any
    // OTHER declared content type (including none) is unchanged: version
    // tolerance for the JSON shape itself is still the prime directive.
    if req.content_type.as_deref() == Some("application/x-protobuf") {
        log.protobuf_rejected();
        return (
            415,
            "this receiver accepts OTLP/HTTP+JSON; set \
             OTEL_EXPORTER_OTLP_PROTOCOL=http/json"
                .to_string(),
        );
    }
    // A body that is not valid JSON is a genuine client error: 400. A body that
    // is valid JSON but an unknown shape yields zero samples and still succeeds
    // (version tolerance) — an old/new tool schema must not read as a failure.
    let Ok(root) = serde_json::from_slice::<Value>(&req.body) else {
        return (400, "invalid json".to_string());
    };
    let outcome = samples_from_otlp_logs(&root);
    if !outcome.samples.is_empty() {
        // The guard is gone before the sink is called: a sink must never run
        // under the engine mutex every request needs (task #88).
        let ingested = engine
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .otlp_ingest(&outcome.samples);
        if let Err(e) = ingested {
            // A store fault here must not fail the export (the exporter would
            // retry the same batch forever); log and still answer 200.
            log.logger
                .log("daemon", &format!("OTLP ingest failed: {}", e.message));
        }
    }
    // #222: a record recognized as coming from a known tool but missing a
    // usable timestamp or any token counts used to vanish behind an unqualified
    // `{"partialSuccess":{}}` — the same body a fully healthy export gets. Per
    // the OTLP/HTTP partial-success contract, a dropped record is named in
    // `rejectedLogRecords` (plus a human-readable `errorMessage`), which is
    // what an exporter's own diagnostics read; an unrecognized tool namespace
    // is version tolerance (`otlp.rs` docs) and is deliberately NOT counted here.
    if outcome.rejected == 0 {
        (200, PARTIAL_SUCCESS.to_string())
    } else {
        (
            200,
            json!({
                "partialSuccess": {
                    "rejectedLogRecords": outcome.rejected,
                    "errorMessage": format!(
                        "tasqx: {} of {} log record(s) recognized but missing a usable \
                         timestamp or token-count attributes; dropped",
                        outcome.rejected,
                        outcome.rejected + outcome.samples.len(),
                    ),
                }
            })
            .to_string(),
        )
    }
}

/// One receiver's diagnostics: its sink, and whether it has already logged
/// the protobuf 415 hint, so a retry-storming exporter (the exact failure
/// mode being diagnosed) produces one line, not one per request.
///
/// Per receiver, not per process (task #88): each receiver has its own sink,
/// and a second daemon embedded in the same process owes its sink the hint
/// even after the first has logged it. A daemon restart is still the natural
/// point to see the line again, which is also when it is most useful.
pub(super) struct ReceiverLog {
    logger: Arc<dyn Logger>,
    protobuf_hint_logged: AtomicBool,
}

impl ReceiverLog {
    pub(super) fn new(logger: Arc<dyn Logger>) -> Self {
        ReceiverLog {
            logger,
            protobuf_hint_logged: AtomicBool::new(false),
        }
    }

    /// Log the misconfigured-exporter hint the first time this receiver
    /// refuses a protobuf export, and stay quiet on every repeat — an
    /// exporter that got a 415 typically retries the identical request, and
    /// the point is for an operator's daemon log to show ONE actionable line,
    /// not a flood.
    fn protobuf_rejected(&self) {
        // Claimed before the call, so two concurrent 415s log one hint, and
        // released again when the sink did not take it: a hint the sink lost
        // is owed on the next rejection (task #88).
        if self
            .protobuf_hint_logged
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let taken = crate::log::deliver(
            &*self.logger,
            "daemon",
            "OTLP receiver rejected a application/x-protobuf export — \
             this receiver accepts OTLP/HTTP+JSON only \
             (set OTEL_EXPORTER_OTLP_PROTOCOL=http/json)",
        );
        if !taken {
            self.protobuf_hint_logged.store(false, Ordering::Release);
        }
    }
}
