//! Opt-in local OTLP/HTTP receiver (backlog #18, DESIGN.md §10).
//!
//! The three big coding CLIs (Claude Code, Gemini CLI, Codex) can be pointed at
//! an OpenTelemetry endpoint to emit per-request token telemetry with timestamps
//! — higher fidelity than parsing their transcript files after the fact. This
//! module is that endpoint: a `std::net::TcpListener` on `127.0.0.1:<port>`,
//! supervised by the daemon exactly like the attribution thread, that ingests
//! OTLP/HTTP **JSON** exports and buffers the samples for the attribution engine
//! (#17) to prefer over log-parsing.
//!
//! ## Deliberately runtime-free (DESIGN §2)
//! OTLP-over-gRPC would drag in tonic + tokio, contradicting the daemon's
//! tokio-free design. OTLP-over-HTTP with a JSON payload needs neither: this is
//! a hand-rolled, minimal HTTP/1.1 POST reader ([`crate::http`]: request line, headers,
//! `Content-Length` body) over a blocking `TcpStream`, capped like the daemon's
//! frame reader so a client can never make it buffer unbounded input. No `http`
//! crate, no async.
//!
//! ## Version tolerance is the prime directive
//! Every tool's OTLP schema is an undocumented internal that changes without
//! notice, and each uses its own attribute namespace (`claude_code.*`,
//! `gemini_cli.*`, `codex.*`) — there is no universal shape. So parsing is
//! best-effort: an unknown record is skipped, a missing field defaults to 0, and
//! a body that is not valid JSON is a `400` — never a panic and never a crashed
//! thread.
//!
//! ## Scope (what this does and does NOT build)
//! Implemented: the `/v1/logs` OTLP/HTTP+JSON path, which carries the full
//! per-request token breakdown for all three tools. The `/v1/metrics` path is
//! *accepted* (a `200` so an exporter configured for both does not retry-storm)
//! but not parsed — the metric form (`claude_code.token.usage` &c.) splits one
//! request across four single-valued points and adds nothing the log events do
//! not already carry. That deliberate cut is noted in the task hand-off.
//!
//! ## Pointing the tools at the receiver (opt-in, both sides)
//! Enable the receiver first: `[otlp] enabled = true` in tasqx's `config.toml`
//! (optional `[otlp] port`, default 4318). Then configure each tool to export
//! OTLP/HTTP **JSON** logs to `http://127.0.0.1:4318` — the tasqx receiver only
//! reads the `/v1/logs` path, so the endpoint must be the base URL (the exporter
//! appends `/v1/logs` itself):
//!
//! * **Claude Code** — env:
//!   `CLAUDE_CODE_ENABLE_TELEMETRY=1`, `OTEL_LOGS_EXPORTER=otlp`,
//!   `OTEL_EXPORTER_OTLP_PROTOCOL=http/json`,
//!   `OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:4318`.
//! * **Gemini CLI** — enable telemetry with an OTLP target and the same
//!   `OTEL_EXPORTER_OTLP_PROTOCOL=http/json` +
//!   `OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:4318` (its `telemetry.outfile`
//!   and an OTLP endpoint are mutually exclusive per session).
//! * **Codex** — the `[otel]` table in `~/.codex/config.toml`: an `otlp-http`
//!   exporter with `protocol = "json"` and
//!   `endpoint = "http://127.0.0.1:4318"`.
//!
//! Because both the receiver and each tool's exporter are off by default, no
//! telemetry leaves the machine unless the user turns both on.
//!
//! ## Trust model
//! The receiver binds `127.0.0.1` only (never `0.0.0.0`), so nothing off the
//! machine can reach it. There is no authentication: any *local* process can
//! POST a forged export and inject arbitrary token counts, which would land as
//! `source=otel` measurements. This is an accepted trade-off — a local attacker
//! already runs as the user — but it is the reason the receiver is opt-in and
//! localhost-bound, and why `otel` measurements are only as trustworthy as the
//! processes on the machine. Do not expose the port beyond loopback.

use std::io;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::daemon::Admission;
use crate::engine::Engine;
use crate::http::{
    prepare_stream, read_http_request, write_response, DeadlineReader, HttpError, HttpRequest,
    REQUEST_DEADLINE,
};
use crate::log::Logger;
use crate::tokens::UsageSample;

/// Hard cap on an OTLP request body, mirroring `daemon::frame::MAX_FRAME_BYTES`: a
/// client that declares a huge `Content-Length` (or streams forever) must never
/// make the receiver allocate without bound. Real OTLP exports are a few KiB.
const MAX_BODY_BYTES: usize = 1 << 20;

/// Nonblocking-accept step, matching the attribution/reminder loops' 50 ms
/// shutdown-responsiveness discipline.
const ACCEPT_STEP: Duration = Duration::from_millis(50);

/// Connections served at once, each on its own thread. Past this a new peer
/// gets a 503, so a flood of connections cannot exhaust threads.
const MAX_CONNECTIONS: usize = 16;

/// The OTLP/HTTP success body when nothing was dropped. An empty
/// `partialSuccess` means "accepted, nothing rejected" — the response every
/// OTLP exporter expects on a 200.
const PARTIAL_SUCCESS: &str = r#"{"partialSuccess":{}}"#;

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

// ---- receiver thread --------------------------------------------------------

/// Bind `127.0.0.1:<port>` and serve OTLP/HTTP until `shutdown` is set. Spawned
/// by `daemon::serve_with_options` only when `[otlp] enabled` (opt-in, off by
/// default). Blocking; runs on its own supervised thread.
///
/// A bind failure (port already in use) is logged and the thread simply exits —
/// the OTLP receiver is an auxiliary, opt-in feature and must never take the rest
/// of the daemon down with it (unlike the store-backed attribution/reminder
/// threads, whose failures are genuinely fatal).
///
/// `activity` is the daemon's D5 idle clock input: every accepted peer stamps
/// it with the current [`Instant`]. Without it the accept loop has no way to
/// tell a busy receiver from a silent one — an OTLP client holds no daemon
/// connection and no subscription — and the only thing D5 could then ask is
/// whether the port is *configured*, which is true forever and pins the daemon
/// open for good. See `daemon::idle::telemetry_since_idle_began`.
pub(crate) fn run_receiver(
    engine: Arc<Mutex<Engine>>,
    port: u16,
    shutdown: Arc<AtomicBool>,
    activity: Arc<Mutex<Option<Instant>>>,
    logger: Arc<dyn Logger>,
) {
    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
        Ok(l) => l,
        Err(e) => {
            logger.log(
                "daemon",
                &format!("OTLP receiver disabled — cannot bind 127.0.0.1:{port}: {e}"),
            );
            return;
        }
    };
    if let Err(e) = listener.set_nonblocking(true) {
        logger.log("daemon", &format!("OTLP receiver disabled — {e}"));
        return;
    }
    logger.log(
        "daemon",
        &format!("OTLP receiver on http://127.0.0.1:{port}/v1/logs"),
    );
    accept_loop(&listener, &engine, &shutdown, &activity, &logger);
}

/// The nonblocking accept loop, split from [`run_receiver`] so a test can drive
/// it against an ephemeral, already-bound listener. `listener` must already be
/// set nonblocking. Returns when `shutdown` is set. Each accepted peer is
/// served on its own thread under a `daemon::Admission` permit, so a slow
/// exporter holds only its own connection; past [`MAX_CONNECTIONS`] a peer
/// gets a 503.
fn accept_loop(
    listener: &TcpListener,
    engine: &Arc<Mutex<Engine>>,
    shutdown: &Arc<AtomicBool>,
    activity: &Mutex<Option<Instant>>,
    logger: &Arc<dyn Logger>,
) {
    let admission = Arc::new(Admission::new(MAX_CONNECTIONS));
    let log = Arc::new(ReceiverLog::new(logger.clone()));
    while !shutdown.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _addr)) => {
                // Stamped on ACCEPT rather than after a successful parse: a
                // peer that connects and then dribbles a 1 MiB body is using
                // the receiver for as long as it takes, and a daemon that
                // walked out on it mid-export would drop the export with no
                // error anywhere. The stamp is what D5 reads, so the cheap
                // failure direction — call a malformed request "activity" —
                // is the one that keeps a running daemon running.
                *activity.lock().unwrap_or_else(|p| p.into_inner()) = Some(Instant::now());
                if let Some(permit) = admission.try_acquire() {
                    let engine = engine.clone();
                    let log = log.clone();
                    crate::log::spawn(move || {
                        handle_connection(stream, &engine, &log);
                        drop(permit);
                    });
                } else {
                    admission.note_rejection("OTLP receiver", &**logger);
                    prepare_stream(&stream);
                    write_response(&stream, 503, &[], b"too many connections");
                }
            }
            // No pending connection: sleep one step and re-check shutdown.
            Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(ACCEPT_STEP),
            // A transient accept error must not spin the thread hot; step and retry.
            Err(_) => thread::sleep(ACCEPT_STEP),
        }
    }
}

/// Handle one connection: read the request, ingest any samples, write the
/// response. Blocking with a deadline; any transport error just drops the peer.
fn handle_connection(stream: TcpStream, engine: &Arc<Mutex<Engine>>, log: &ReceiverLog) {
    prepare_stream(&stream);

    // `&TcpStream` implements both Read and Write, so the reader borrows the
    // stream immutably and the response write below takes a second shared borrow.
    // The read side is wrapped in a `DeadlineReader` so the whole request is
    // bounded in wall-clock time (defeating a slow-drip peer the per-read
    // `IO_TIMEOUT` alone cannot catch).
    let (status, body) = {
        let mut reader = io::BufReader::new(DeadlineReader::new(&stream, REQUEST_DEADLINE));
        match read_http_request(&mut reader, MAX_BODY_BYTES, &["POST"]) {
            Ok(req) => dispatch(&req, engine, log),
            Err(HttpError::MethodNotAllowed) => (405, "method not allowed".to_string()),
            Err(HttpError::PayloadTooLarge) => (413, "payload too large".to_string()),
            Err(HttpError::BadRequest) => (400, "bad request".to_string()),
            // The peer closed or timed out mid-request: nothing to answer.
            Err(HttpError::Io) => return,
        }
    };
    write_response(
        &stream,
        status,
        &[("Content-Type", "application/json"), ("Allow", "POST")],
        body.as_bytes(),
    );
}

/// Route one parsed request. Only POST reaches here (non-POST is rejected in
/// [`read_http_request`]). `/v1/logs` and `/v1/metrics` are accepted; only logs
/// are parsed (see module docs). Any other path is `404`.
fn dispatch(req: &HttpRequest, engine: &Arc<Mutex<Engine>>, log: &ReceiverLog) -> (u16, String) {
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
    // is version tolerance (module docs) and is deliberately NOT counted here.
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
struct ReceiverLog {
    logger: Arc<dyn Logger>,
    protobuf_hint_logged: AtomicBool,
}

impl ReceiverLog {
    fn new(logger: Arc<dyn Logger>) -> Self {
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
/// (module docs) and never counts as rejected; a record from a KNOWN tool with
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

/// Look up an OTLP attribute (an array of `{"key","value"}` objects) and read it
/// as a `u64`. Values arrive as `intValue` (an int64, JSON-encoded as a *string*
/// per proto3, but some emitters send a number), or occasionally `doubleValue`
/// or a numeric `stringValue`. Absent or unreadable => 0.
fn attr_u64(attrs: Option<&Vec<Value>>, key: &str) -> u64 {
    let Some(value) = attr_value(attrs, key) else {
        return 0;
    };
    if let Some(n) = value.get("intValue") {
        return n
            .as_u64()
            .or_else(|| n.as_str().and_then(|s| s.parse().ok()))
            .unwrap_or(0);
    }
    if let Some(d) = value.get("doubleValue").and_then(Value::as_f64) {
        if d.is_finite() && d >= 0.0 {
            return d as u64;
        }
    }
    value
        .get("stringValue")
        .and_then(Value::as_str)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

/// Look up an OTLP attribute and read it as a non-empty string (`stringValue`).
fn attr_str(attrs: Option<&Vec<Value>>, key: &str) -> Option<String> {
    attr_value(attrs, key)?
        .get("stringValue")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// The `value` object of the attribute named `key`, if present.
fn attr_value<'a>(attrs: Option<&'a Vec<Value>>, key: &str) -> Option<&'a Value> {
    attrs?.iter().find_map(|kv| {
        (kv.get("key").and_then(Value::as_str) == Some(key)).then(|| kv.get("value"))?
    })
}

/// Read a `*UnixNano` field (JSON string or number) as nanoseconds.
fn read_unix_nanos(record: &Value, key: &str) -> Option<i128> {
    let v = record.get(key)?;
    if let Some(s) = v.as_str() {
        return s.parse::<i128>().ok();
    }
    v.as_u64()
        .map(i128::from)
        .or_else(|| v.as_i64().map(i128::from))
}

/// Convert epoch nanoseconds to a canonical RFC3339 string, so OTLP sample
/// timestamps compare byte-for-byte with the transcript parsers' (which also go
/// through jiff). Out-of-range values are skipped rather than clamped.
fn nanos_to_rfc3339(nanos: i128) -> Option<String> {
    jiff::Timestamp::from_nanosecond(nanos)
        .ok()
        .map(|t| t.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    // ---- OTLP JSON -> UsageSample, per tool ----

    /// Build a one-record OTLP LogsData document with the given body event name
    /// and attributes (`[(key, AnyValue-json)]`).
    fn logs_doc(event: &str, time_nanos: &str, attrs: &[(&str, &str)]) -> Value {
        let attr_json: Vec<Value> = attrs
            .iter()
            .map(|(k, v)| {
                serde_json::json!({ "key": k, "value": serde_json::from_str::<Value>(v).unwrap() })
            })
            .collect();
        serde_json::json!({
            "resourceLogs": [{
                "scopeLogs": [{
                    "logRecords": [{
                        "timeUnixNano": time_nanos,
                        "body": { "stringValue": event },
                        "attributes": attr_json,
                    }]
                }]
            }]
        })
    }

    #[test]
    fn claude_code_maps_four_disjoint_counters() {
        // 2026-07-24T10:00:00Z == 1_784_887_200 s.
        let doc = logs_doc(
            "claude_code.api_request",
            "1784887200000000000",
            &[
                ("input_tokens", r#"{"intValue":"100"}"#),
                ("output_tokens", r#"{"intValue":"50"}"#),
                ("cache_read_tokens", r#"{"intValue":"30"}"#),
                ("cache_creation_tokens", r#"{"intValue":"7"}"#),
                ("model", r#"{"stringValue":"claude-opus-4-8"}"#),
                ("session.id", r#"{"stringValue":"sess-1"}"#),
            ],
        );
        let s = samples_from_otlp_logs(&doc).samples;
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].tool, "claude-code");
        assert_eq!(s[0].session_id.as_deref(), Some("sess-1"));
        assert_eq!(s[0].sample.input_tokens, 100);
        assert_eq!(s[0].sample.output_tokens, 50);
        assert_eq!(s[0].sample.cache_read_tokens, 30);
        assert_eq!(s[0].sample.cache_creation_tokens, 7);
        assert_eq!(s[0].sample.model.as_deref(), Some("claude-opus-4-8"));
        assert_eq!(s[0].sample.ts, "2026-07-24T10:00:00Z");
    }

    #[test]
    fn gemini_folds_thoughts_into_output_and_keeps_cache_as_is() {
        // Event name in an `event.name` attribute (Gemini's placement), no body.
        let doc = serde_json::json!({
            "resourceLogs": [{ "scopeLogs": [{ "logRecords": [{
                "timeUnixNano": "1774339200000000000",
                "attributes": [
                    { "key": "event.name", "value": { "stringValue": "gemini_cli.api_response" } },
                    { "key": "input_token_count", "value": { "intValue": "200" } },
                    { "key": "output_token_count", "value": { "intValue": "40" } },
                    { "key": "thoughts_token_count", "value": { "intValue": "10" } },
                    { "key": "cached_content_token_count", "value": { "intValue": "5" } }
                ]
            }]}]}]
        });
        let s = samples_from_otlp_logs(&doc).samples;
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].tool, "gemini-cli");
        assert_eq!(s[0].sample.input_tokens, 200);
        // output = output_token_count + thoughts_token_count.
        assert_eq!(s[0].sample.output_tokens, 50);
        // cached taken as-is, not subtracted from input.
        assert_eq!(s[0].sample.cache_read_tokens, 5);
        assert_eq!(s[0].sample.cache_creation_tokens, 0);
    }

    #[test]
    fn codex_subtracts_cached_from_input_and_has_no_cache_creation() {
        let doc = logs_doc(
            "codex.api_request",
            "1774339200000000000",
            &[
                ("input_tokens", r#"{"intValue":"12811"}"#),
                ("cached_input_tokens", r#"{"intValue":"3456"}"#),
                ("output_tokens", r#"{"intValue":"341"}"#),
                ("conversation.id", r#"{"stringValue":"conv-9"}"#),
            ],
        );
        let s = samples_from_otlp_logs(&doc).samples;
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].tool, "codex");
        assert_eq!(s[0].session_id.as_deref(), Some("conv-9"));
        // fresh input = input - cached.
        assert_eq!(s[0].sample.input_tokens, 12811 - 3456);
        assert_eq!(s[0].sample.cache_read_tokens, 3456);
        assert_eq!(s[0].sample.output_tokens, 341);
        assert_eq!(s[0].sample.cache_creation_tokens, 0);
    }

    #[test]
    fn int_values_are_read_from_both_string_and_number_encodings() {
        // proto3 JSON encodes int64 as a string, but some emitters send a bare
        // number — accept both.
        let doc = logs_doc(
            "claude_code.api_request",
            "1774339200000000000",
            &[
                ("input_tokens", r#"{"intValue":123}"#),
                ("output_tokens", r#"{"intValue":"456"}"#),
            ],
        );
        let s = samples_from_otlp_logs(&doc).samples;
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].sample.input_tokens, 123);
        assert_eq!(s[0].sample.output_tokens, 456);
    }

    #[test]
    fn an_unknown_tool_namespace_is_skipped() {
        let doc = logs_doc(
            "some_other_agent.api_request",
            "1774339200000000000",
            &[("input_tokens", r#"{"intValue":"10"}"#)],
        );
        assert!(samples_from_otlp_logs(&doc).samples.is_empty());
    }

    #[test]
    fn an_unknown_tool_namespace_is_not_counted_as_rejected() {
        // Version tolerance (module docs): an unrecognized namespace is a
        // future/foreign tool schema, not a malformed record from a known one —
        // it must not inflate `rejectedLogRecords` on a healthy export.
        let doc = logs_doc(
            "some_other_agent.api_request",
            "1774339200000000000",
            &[("input_tokens", r#"{"intValue":"10"}"#)],
        );
        assert_eq!(rejected_count(&doc), 0);
    }

    #[test]
    fn a_zero_token_record_is_not_buffered() {
        let doc = logs_doc(
            "claude_code.api_request",
            "1774339200000000000",
            &[("input_tokens", r#"{"intValue":"0"}"#)],
        );
        assert!(samples_from_otlp_logs(&doc).samples.is_empty());
    }

    #[test]
    fn a_record_without_a_usable_timestamp_is_skipped() {
        let doc = logs_doc(
            "claude_code.api_request",
            "not-a-number",
            &[("input_tokens", r#"{"intValue":"10"}"#)],
        );
        assert!(samples_from_otlp_logs(&doc).samples.is_empty());
    }

    #[test]
    fn a_totally_unknown_shape_yields_no_samples_rather_than_panicking() {
        // Version tolerance: a document with none of the expected levels.
        let doc = serde_json::json!({ "somethingElse": 42, "resourceLogs": "not-an-array" });
        assert!(samples_from_otlp_logs(&doc).samples.is_empty());
    }

    // ---- #222: a known tool's dropped record must be visible, not silent ----

    fn stderr_log() -> ReceiverLog {
        ReceiverLog::new(Arc::new(crate::log::StderrLogger))
    }

    /// Count how many records `dispatch` would report as `rejectedLogRecords`
    /// for one document, without going through a real socket.
    fn rejected_count(doc: &Value) -> usize {
        let engine = Arc::new(Mutex::new(Engine::open_in_memory().unwrap()));
        let req = HttpRequest {
            method: "POST".to_string(),
            path: "/v1/logs".to_string(),
            body: serde_json::to_vec(doc).unwrap(),
            content_type: None,
            headers: Vec::new(),
        };
        let (status, body) = dispatch(&req, &engine, &stderr_log());
        assert_eq!(status, 200, "a dropped record is still a 200, per OTLP");
        let parsed: Value = serde_json::from_str(&body).expect("valid JSON response");
        parsed["partialSuccess"]["rejectedLogRecords"]
            .as_u64()
            .unwrap_or(0) as usize
    }

    #[test]
    fn a_recognized_tool_record_with_no_usage_attributes_is_reported_rejected() {
        // #222's exact repro: a `claude_code.api_request` record that carries
        // no token-count attributes at all. Before the fix this silently
        // vanished behind an empty `{"partialSuccess":{}}` — indistinguishable
        // from every record actually being accepted.
        let doc = logs_doc(
            "claude_code.api_request",
            "1784887200000000000",
            &[("model", r#"{"stringValue":"x"}"#)],
        );
        assert_eq!(
            rejected_count(&doc),
            1,
            "a known tool's record with no usable token counts must be counted rejected"
        );
    }

    #[test]
    fn a_healthy_export_reports_zero_rejected() {
        let doc = logs_doc(
            "claude_code.api_request",
            "1784887200000000000",
            &[("input_tokens", r#"{"intValue":"10"}"#)],
        );
        assert_eq!(rejected_count(&doc), 0);
    }

    #[test]
    fn a_declared_protobuf_content_type_is_refused_with_a_415_and_a_hint() {
        // Audit repro (#236.6): a genuinely JSON body posted with the OTel
        // default `application/x-protobuf` header used to be parsed and
        // accepted (200 + `partialSuccess`) purely because nothing looked at
        // Content-Type — exactly backwards, since a body this shape can only
        // arrive that way through a misconfigured exporter.
        let engine = Arc::new(Mutex::new(Engine::open_in_memory().unwrap()));
        let req = HttpRequest {
            method: "POST".to_string(),
            path: "/v1/logs".to_string(),
            content_type: Some("application/x-protobuf".to_string()),
            body: b"{}".to_vec(),
            headers: Vec::new(),
        };
        let (status, body) = dispatch(&req, &engine, &stderr_log());
        assert_eq!(status, 415, "a declared protobuf body must be refused");
        assert!(
            body.contains("OTLP/HTTP+JSON"),
            "the message should say what this receiver accepts: {body}"
        );
        assert!(
            body.contains("OTEL_EXPORTER_OTLP_PROTOCOL=http/json"),
            "the message should say how to fix the exporter: {body}"
        );
    }

    #[test]
    fn a_declared_json_content_type_is_unaffected() {
        let engine = Arc::new(Mutex::new(Engine::open_in_memory().unwrap()));
        let req = HttpRequest {
            method: "POST".to_string(),
            path: "/v1/logs".to_string(),
            content_type: Some("application/json".to_string()),
            body: b"{}".to_vec(),
            headers: Vec::new(),
        };
        let (status, _) = dispatch(&req, &engine, &stderr_log());
        assert_eq!(status, 200, "a JSON declaration must parse as always");
    }

    // ---- end-to-end over a real socket ----

    /// Records every line, so a test asserts on what one sink was given.
    #[derive(Default)]
    struct Collecting(Mutex<Vec<String>>);

    impl Logger for Collecting {
        fn log(&self, component: &str, message: &str) {
            self.0
                .lock()
                .unwrap()
                .push(crate::log::format_line(component, message));
        }
    }

    /// POST one `application/x-protobuf` export and read the whole response.
    fn post_protobuf(addr: std::net::SocketAddr) -> String {
        use std::io::Read;
        let mut stream = std::net::TcpStream::connect(addr).expect("connect to receiver");
        stream
            .write_all(
                b"POST /v1/logs HTTP/1.1\r\nContent-Type: application/x-protobuf\r\n\
                  Content-Length: 2\r\nConnection: close\r\n\r\n{}",
            )
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    /// A sink that panics on the first line it is given.
    #[derive(Default)]
    struct FailsOnce {
        failed: AtomicBool,
        seen: Collecting,
    }

    impl Logger for FailsOnce {
        fn log(&self, component: &str, message: &str) {
            assert!(
                self.failed.swap(true, Ordering::Relaxed),
                "the first line fails"
            );
            self.seen.log(component, message);
        }
    }

    /// Codex review of task #88: the once flag latched even when the sink did
    /// not take the hint, so a lost first hint was never said at all.
    #[test]
    fn a_hint_the_sink_did_not_take_is_given_on_the_next_rejection() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral");
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let sink = Arc::new(FailsOnce::default());
        let engine = Arc::new(Mutex::new(Engine::open_in_memory().unwrap()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let activity: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
        let handle = {
            let shutdown = shutdown.clone();
            let logger: Arc<dyn Logger> = sink.clone();
            thread::spawn(move || accept_loop(&listener, &engine, &shutdown, &activity, &logger))
        };
        for _ in 0..3 {
            assert!(post_protobuf(addr).starts_with("HTTP/1.1 415"));
        }
        shutdown.store(true, Ordering::Relaxed);
        handle.join().unwrap();
        let hints = sink.seen.0.lock().unwrap().len();
        assert_eq!(hints, 1, "the lost hint is given once, on the next 415");
    }

    /// Codex review of #367: the protobuf hint was deduplicated for the whole
    /// process, so a second receiver with its own sink never got it once a
    /// first one had logged a 415. Each receiver owes its own sink one hint,
    /// and repeats on the same receiver stay quiet.
    #[test]
    fn each_receiver_gives_its_own_sink_one_protobuf_hint() {
        let shutdown = Arc::new(AtomicBool::new(false));
        let mut receivers = Vec::new();
        for _ in 0..2 {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral");
            listener.set_nonblocking(true).unwrap();
            let addr = listener.local_addr().unwrap();
            let sink = Arc::new(Collecting::default());
            let engine = Arc::new(Mutex::new(Engine::open_in_memory().unwrap()));
            let shutdown = shutdown.clone();
            let activity: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
            let logger: Arc<dyn Logger> = sink.clone();
            let handle = thread::spawn(move || {
                accept_loop(&listener, &engine, &shutdown, &activity, &logger)
            });
            receivers.push((addr, sink, handle));
        }

        for (addr, _, _) in &receivers {
            for _ in 0..2 {
                let response = post_protobuf(*addr);
                assert!(response.starts_with("HTTP/1.1 415"), "{response}");
            }
        }
        shutdown.store(true, Ordering::Relaxed);

        for (n, (_, sink, handle)) in receivers.into_iter().enumerate() {
            handle.join().unwrap();
            let hints: Vec<String> = sink
                .0
                .lock()
                .unwrap()
                .iter()
                .filter(|line| line.contains("rejected a application/x-protobuf export"))
                .cloned()
                .collect();
            assert_eq!(
                hints.len(),
                1,
                "receiver {n} must log the hint once to its own sink, got {hints:?}"
            );
        }
    }

    #[test]
    fn a_slow_connection_does_not_delay_another() {
        use std::io::Read;
        use std::net::TcpStream;

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral");
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let engine = Arc::new(Mutex::new(Engine::open_in_memory().unwrap()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let activity: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
        let handle = {
            let engine = engine.clone();
            let shutdown = shutdown.clone();
            let activity = activity.clone();
            let logger: Arc<dyn Logger> = Arc::new(crate::log::StderrLogger);
            thread::spawn(move || accept_loop(&listener, &engine, &shutdown, &activity, &logger))
        };

        let mut slow = TcpStream::connect(addr).expect("connect slow peer");
        slow.write_all(b"POST /v1/logs HTTP/1.1\r\n").unwrap();
        thread::sleep(ACCEPT_STEP * 3);

        let started = Instant::now();
        let mut fast = TcpStream::connect(addr).expect("connect fast peer");
        fast.write_all(
            b"POST /v1/logs HTTP/1.1\r\nContent-Type: application/json\r\n\
              Content-Length: 2\r\nConnection: close\r\n\r\n{}",
        )
        .unwrap();
        let mut response = String::new();
        fast.read_to_string(&mut response).unwrap();
        let waited = started.elapsed();

        shutdown.store(true, Ordering::Relaxed);
        drop(slow);
        handle.join().unwrap();

        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        assert!(
            waited < Duration::from_secs(2),
            "the fast peer waited {waited:?} behind the slow one"
        );
    }

    #[test]
    fn a_posted_export_is_parsed_and_buffered_then_answered_200() {
        use std::io::Read;
        use std::net::TcpStream;

        // Ephemeral port so parallel test runs never collide; the loop is driven
        // directly (not through the bind path) so we know the address to POST to.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind ephemeral");
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();

        let engine = Arc::new(Mutex::new(Engine::open_in_memory().unwrap()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let activity: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
        let handle = {
            let engine = engine.clone();
            let shutdown = shutdown.clone();
            let activity = activity.clone();
            let logger: Arc<dyn Logger> = Arc::new(crate::log::StderrLogger);
            thread::spawn(move || accept_loop(&listener, &engine, &shutdown, &activity, &logger))
        };

        let body = serde_json::to_string(&logs_doc(
            "claude_code.api_request",
            "1774339200000000000",
            &[
                ("input_tokens", r#"{"intValue":"100"}"#),
                ("output_tokens", r#"{"intValue":"50"}"#),
                ("session.id", r#"{"stringValue":"sess-live"}"#),
            ],
        ))
        .unwrap();
        let headers = format!(
            "POST /v1/logs HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );

        let mut stream = TcpStream::connect(addr).expect("connect to receiver");
        // Deliberately split the request and pause between the halves, longer
        // than one `ACCEPT_STEP`, so the receiver's first read on the BODY is
        // guaranteed to find an EMPTY buffer.
        //
        // Without this pause the test cannot fail. Writing the whole request
        // microseconds after connect, while `accept_loop` polls on a 50 ms
        // step, means every byte is already in the receive buffer by the time
        // `accept` returns, so a single read satisfies the whole request and
        // the socket's blocking mode never matters. That kept this test green
        // over a receiver that was genuinely broken wherever an accepted
        // socket inherits the listener's O_NONBLOCK — macOS AND Windows — a
        // read past the buffered bytes returning WouldBlock, which
        // `read_exact` reports as a 400 on a valid export. Split like this,
        // the test reddens on a nonblocking accepted stream and passes on a
        // blocking one, so deleting the `set_nonblocking(false)` in
        // `handle_connection` is a mutation this guard actually catches —
        // verified by doing exactly that on Windows and watching it fail.
        //
        // WHICH of the two calls below reports the failure depends on buffering,
        // so both carry the explanation. An earlier version of this comment
        // asserted the second WRITE is what fails and put the diagnostic only
        // there; measured on Windows with the `set_nonblocking(false)` deleted,
        // the write SUCCEEDS — the bytes land in the socket buffer of a peer
        // that has already gone — and the failure surfaces on the read, which
        // was then the bare connection-reset errno the comment claimed to have
        // replaced. A comment describing a diagnostic that does not fire is
        // worse than none: the first Darwin run of this guard is exactly when a
        // maintainer needs the explanation, and they would not have got it.
        let split_write = (|| -> std::io::Result<()> {
            stream.write_all(headers.as_bytes())?;
            stream.flush()?;
            thread::sleep(ACCEPT_STEP * 3);
            stream.write_all(body.as_bytes())?;
            stream.flush()
        })();
        assert!(
            split_write.is_ok(),
            "the receiver hung up mid-request instead of waiting for the body — \
             the accepted socket is nonblocking, so a read past the buffered \
             bytes returned WouldBlock and was mistaken for a dead peer: {:?}",
            split_write.unwrap_err()
        );
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap_or_else(|e| {
            panic!(
                "the receiver hung up instead of waiting for the body — the \
                 accepted socket is nonblocking, so a read past the buffered \
                 bytes returned WouldBlock and was mistaken for a dead peer. \
                 This is the arm that fires in practice; see the comment above. \
                 Cause: {e:?}"
            )
        });

        shutdown.store(true, Ordering::Relaxed);
        handle.join().unwrap();

        // The accept loop stamped the activity clock. This is what D5's idle
        // shutdown reads to tell a busy receiver from a silent one; an accept
        // loop that forgot to stamp would leave `[otlp] enabled` unable to hold
        // a daemon open through an export it is in the middle of receiving.
        assert!(
            activity.lock().unwrap().is_some(),
            "an accepted OTLP peer must stamp the D5 activity clock"
        );

        assert!(
            response.starts_with("HTTP/1.1 200"),
            "expected 200, got: {response}"
        );
        assert!(response.contains("partialSuccess"), "{response}");

        // The sample landed in the buffer, correlated by its session id.
        let (samples, tool) = engine
            .lock()
            .unwrap()
            .otlp_samples_for_session("sess-live")
            .unwrap();
        assert_eq!(samples.len(), 1, "the POSTed sample was buffered");
        assert_eq!(samples[0].input_tokens, 100);
        assert_eq!(samples[0].output_tokens, 50);
        assert_eq!(tool.as_deref(), Some("claude-code"));
    }
}
