//! Async token attribution (DESIGN.md §10, backlog #17).
//!
//! When a task is completed, the daemon reconstructs the tokens spent during the
//! task's time window by parsing the AI tool's own local transcript, and stores
//! them as a *measured* (`source=log-parse`) `token_usage` row — asynchronously,
//! after `task.done` commits, so the completion itself never blocks on a
//! multi-second JSONL parse and never touches the client's `expected_rev`.
//!
//! This module is the pure/testable half: it turns a task's correlation metadata
//! plus a window into a [`AttributionResult`], and knows how to select a per-tool
//! parser ([`parser_for`]), which files to read, and how confident to be. The
//! daemon (`daemon::token_attribution::attribution_tick`) owns the thread, the clock, the engine
//! lock discipline, and the retry policy; the idempotent *write* lives in
//! `engine::tokens` ([`crate::engine::Engine::token_attribute`]). The event log
//! is the dedupe record, exactly like reminders: a `tokens.attributed` event
//! means "this task is done being attributed", so unknown-client and zero-sample
//! tasks terminate (they still get the marker) and catch-up after downtime is
//! free.
//!
//! ## Confidence rule (stored on every measurement)
//!  * [`crate::tokens::CONFIDENCE_HIGH`] — an explicit `transcript_path` was
//!    parsed *and* a session id correlated the completion to that transcript.
//!  * [`crate::tokens::CONFIDENCE_MEDIUM`] — an explicit `transcript_path` was
//!    parsed, but no session id was supplied.
//!  * [`crate::tokens::CONFIDENCE_LOW`] — no path was supplied, so the transcript
//!    was *discovered* by scanning the tool's default roots (best-effort; it may
//!    find nothing, which is a legitimate zero-sample result).
//!
//! ## Discovery is best-effort
//! Without a `transcript_path` there is no reliable anchor from a task to a
//! specific session file. We scan the tool's default roots, bounded, and for
//! Codex narrow to the file whose `session_meta.id` matches the correlation
//! `session_id` when one is known. No task `cwd` is captured today, so cwd-based
//! matching is not available; discovery therefore stays low-confidence and may
//! legitimately attribute nothing.

mod compute;
mod correlation;
mod discovery;
mod done_scan;
mod event_log;
mod locate;
mod parser;
mod pending;
mod recompute;
mod result;
mod sessions;
mod sources;
#[cfg(test)]
pub(crate) mod tests;
mod window;
mod window_scan;

pub(crate) use discovery::locate_candidates;
pub(crate) use event_log::consumed_sample_ids_by_task;
pub use locate::LocatedNeighbour;
pub(crate) use parser::{parser_for, Parser};
pub use pending::{pending_with_sessions, FallbackSession, PendingAttribution};
pub(crate) use recompute::{locate_backfill, recompute_measurement};
pub use result::{attribute_one, AttributionResult};
pub use sessions::compute_attribution_sessions;
pub(crate) use window_scan::WindowScan;
