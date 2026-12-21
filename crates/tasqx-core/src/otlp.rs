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

mod attributes;
mod logs;
mod receiver;
mod request;
#[cfg(test)]
mod tests;

pub use logs::OtlpSample;
pub(crate) use receiver::run_receiver;
