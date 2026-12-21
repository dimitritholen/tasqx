//! The queue of completed tasks that still wait for their measurement, built
//! from the store.

use std::collections::HashSet;

use super::done_scan::correlated_done_scan;
use super::{consumed_sample_ids_by_task, parser_for, LocatedNeighbour, Parser, WindowScan};
use crate::engine::Engine;
use crate::error::ApiError;
use crate::tokens::UsageSample;

#[cfg(test)]
mod tests;

/// One task awaiting attribution: everything the engine needs to reconstruct its
/// token window, built from the store (the `done` event's correlation plus the
/// `start`/`created` window) and carried out of the engine lock so the transcript
/// parse runs unlocked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAttribution {
    /// The task's store id (`tasks.id` / `events.entity_id`), the key every query
    /// in [`pending_with_sessions`] joins on and the id the `tokens.attributed`
    /// marker is written against. Nothing downstream of the build reads it — the
    /// write addresses the task by [`short_id`](Self::short_id) — so it is
    /// effectively the entry's identity for tests and debugging.
    pub task_id: String,
    /// The user-facing `#n`. This is what the write path actually resolves the
    /// task by (`attribute_one` passes it as `ref`), and what the daemon's
    /// per-task error throttle is keyed on, so one task failing forever cannot
    /// suppress another task's log line.
    pub short_id: i64,
    /// Window start (RFC3339): the earliest `start` event's `interval_started`,
    /// falling back to the task's `created` when it was completed without ever
    /// being timed.
    pub window_start: String,
    /// Window end (RFC3339): the completion instant from the `done` event.
    pub window_end: String,
    /// The completing tool as `"<name> <version>"`, either passed on `task.done`
    /// or filled in from the MCP `clientInfo` handshake (#12). Free-form by
    /// design — new coding agents ship faster than tasqx releases — which is why
    /// `parser_for` matches a lowercased substring instead of a fixed set, and
    /// why this doubles as the `tool` label stored on the measurement. `None`
    /// means the completion carried one of the *other* correlation keys but no
    /// tool label. A `done` with none of the three takes the latest `client`
    /// of the starts whose session ids it fell back to (D247).
    pub client: Option<String>,
    /// Absolute path to the tool's session transcript, as supplied on `task.done`.
    /// Its presence picks the whole strategy: an explicit path is parsed directly
    /// (MEDIUM, or HIGH once the session id verifies) and an unusable one is
    /// *retried* until `TRANSCRIPT_GIVE_UP_SECS`, whereas `None` falls back to
    /// best-effort discovery, which is always LOW and may legitimately find
    /// nothing.
    pub transcript_path: Option<String>,
    /// The agent's session/conversation id from the `done` event. It does two
    /// separate jobs: it is what `Engine::otlp_samples_for_session` looked the
    /// buffered telemetry up by when building this entry, and it is
    /// what must *verify* against the parsed transcript for the measurement to
    /// earn `CONFIDENCE_HIGH` — a present but unverifiable id stays MEDIUM.
    /// Without an explicit path it also narrows Claude Code and Codex
    /// discovery to that session's transcript (D247).
    pub session_id: Option<String>,
    /// Buffered OTLP samples (#18) whose `session_id` matched this task's, read
    /// from the store during the pending-set build. When non-empty and in-window,
    /// they are preferred over log-parsing (source `otel`), so a task is measured
    /// from EITHER telemetry OR a transcript, never both.
    pub otel_samples: Vec<UsageSample>,
    /// The tool that emitted the buffered OTLP samples, used only to label the
    /// stored measurement when the completion carried no `client`.
    pub otel_tool: Option<String>,
    /// True when this task already self-reported its token spend — either on
    /// `task.done` (#13: a `token_usage` row written in the SAME transaction and
    /// echoed as the done payload's `tokens` key) or via a later `token.add`
    /// with `source=self-report` (D50: one task never mixes channels). That
    /// self-report is the authoritative measurement for the task, so async
    /// attribution must NOT
    /// reconstruct a second measurement for the same window — doing so would
    /// double-count identical spend in every report. Such a task is still carried
    /// through the pending set so it receives a terminating `tokens.attributed`
    /// marker, but with no measurement.
    pub self_reported: bool,
    /// The `(window_start, window_end)` pair of every OTHER task that shares
    /// this task's sample source — an equal non-null `transcript_path` in the
    /// done payload, or an equal non-null `session_id` (D50). A sample inside
    /// this task's window that also falls inside any of these is *contested*
    /// and banked for no one (via the refusal rule in `totals_in_window_refusing`).
    ///
    /// Built from a scan of ALL correlated `done` events in the store —
    /// including tasks attributed on an earlier tick. Co-pending entries alone
    /// would be race-dependent: a task attributed last tick has left the queue,
    /// but its window still claims the same samples.
    pub foreign_windows: Vec<(String, String)>,
    /// The union of sample ids already consumed by ALL other tasks in the
    /// store, read from their `tokens.attributed` payloads. A banked decision
    /// is final: a sample whose id is in here is contested no matter where its
    /// re-parsed stamp currently lands, because the Claude Code parser keeps
    /// the LAST occurrence's timestamp for a deduped message id and a
    /// mid-write re-emission can move that stamp across a window edge between
    /// ticks.
    ///
    /// Unlike [`foreign_windows`](Self::foreign_windows) this is NOT joined
    /// through `shares_sample_source` (D50 Decision 2): that join re-derives
    /// source identity from the live filesystem, so a claim banked under a
    /// spelling that stops resolving (dangling symlink deleted between ticks)
    /// would silently dissolve. Identity contest is exact — message ids are
    /// unique per API response — so global is strictly safer.
    pub consumed_sample_ids: HashSet<String>,
}

/// One session a `done` without correlation fell back to (D247), with what
/// measuring it alone needs: its own client, the windows of the tasks that
/// share THIS session, and its buffered telemetry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackSession {
    pub(crate) session_id: String,
    pub(crate) client: Option<String>,
    pub(crate) foreign_windows: Vec<(String, String)>,
    pub(crate) otel_samples: Vec<UsageSample>,
    pub(crate) otel_tool: Option<String>,
}

/// One [`pending_with_sessions`] entry: the pending task, its located
/// neighbours, and its D247 fallback session ids.
pub(crate) type PendingWithSessions = (
    PendingAttribution,
    Vec<LocatedNeighbour>,
    Vec<FallbackSession>,
);

/// The durable pending queue (store-as-queue, reminder precedent): every task
/// with a `done` event carrying correlation (or D247 fallback session ids) and
/// no `tokens.attributed` event yet. Reads the store; call it under a short
/// engine lock and drop the lock before parsing any transcript.
///
/// Catch-up after daemon downtime is free: because the queue is derived from the
/// store on every call, a task completed by a one-shot CLI while no daemon ran is
/// picked up on the next tick exactly like a reminder missed while down.
///
/// Pass each entry to `compute_attribution_sessions`.
pub fn pending_with_sessions(engine: &Engine) -> Result<Vec<PendingWithSessions>, ApiError> {
    let correlated = correlated_done_scan(engine)?;
    if correlated.values().all(|info| info.attributed) {
        return Ok(Vec::new());
    }
    // Feeds `consumed_sample_ids` below, so a sample banked on an earlier tick
    // is refused by identity even after its re-parsed stamp moves out of the
    // banked task's window.
    let consumed_by_task = consumed_sample_ids_by_task(engine)?;
    let scan = WindowScan::finish(engine, correlated)?;

    let mut out = Vec::new();
    for (task_id, info) in scan.correlated.iter() {
        // An `open` entry (#207) exists only to make a still-active task's
        // window visible to `foreign_windows_for`; it has no `done` to
        // attribute and must never become a candidate itself.
        if info.attributed || info.open {
            continue;
        }
        // A candidate with no task row is impossible (the done event references
        // it), but tolerate it rather than panicking a background thread.
        let Some((short_id, created)) = scan.meta.get(task_id).cloned() else {
            continue;
        };
        let window_start = scan.starts.get(task_id).cloned().unwrap_or(created);
        // Buffered OTLP telemetry (#18) for this session, read here under the
        // short engine lock (a cheap indexed query — no file I/O) so the compute
        // step can prefer it over log-parsing. An absent session id matches
        // nothing, which is the common (log-parse-only) case.
        let (otel_samples, otel_tool) = match info.session_id.as_deref() {
            Some(sid) => engine.otlp_samples_for_session(sid)?,
            None => (Vec::new(), None),
        };
        let mut sessions = Vec::new();
        for (session_id, client) in &info.fallback_sessions {
            let (otel_samples, otel_tool) = engine.otlp_samples_for_session(session_id)?;
            sessions.push(FallbackSession {
                session_id: session_id.clone(),
                client: client.clone(),
                foreign_windows: scan.session_windows_for(task_id, session_id),
                otel_samples,
                otel_tool,
            });
        }
        let foreign_windows = scan.foreign_windows_for(task_id);
        // And the sample ids ALL other tasks already consumed: banked by
        // identity, refused by identity — whatever the samples' re-parsed
        // stamps say on this tick. Deliberately GLOBAL, with no
        // `shares_sample_source` join (D50 Decision 2): source identity is
        // re-derived from the live filesystem each build, so a claim joined
        // through it dissolves when the banked spelling stops resolving (a
        // dangling symlink, a deleted transcript) — and a message id is unique
        // per API response, so a byte-copied transcript sharing ids SHOULD be
        // refused as the same spend. Residual, accepted until slice 3: a
        // marker banked before sample ids were persisted carries no claim, so
        // a moved-stamp theft against a pre-upgrade bank is closed only by the
        // full ordered recompute D50 Decision 3 mandates
        // (DESIGN.md §12, D50).
        let consumed_sample_ids: HashSet<String> = consumed_by_task
            .iter()
            .filter(|(other_id, _)| *other_id != task_id)
            .flat_map(|(_, ids)| ids.iter().cloned())
            .collect();
        // Only a task D188 location can reach, or a fallback task whose
        // sessions a neighbour may name by path (#4191), needs its unsourced
        // overlapping neighbours; everyone else skips the per-task window pass.
        let locatable = info.transcript_path.is_none()
            && info.client.as_deref().and_then(parser_for) == Some(Parser::ClaudeCode);
        let located_neighbours = if locatable || !sessions.is_empty() {
            scan.located_neighbours_for(task_id)
        } else {
            Vec::new()
        };
        out.push((
            PendingAttribution {
                task_id: task_id.clone(),
                short_id,
                window_start,
                window_end: info.completed.clone(),
                client: info.client.clone(),
                transcript_path: info.transcript_path.clone(),
                session_id: info.session_id.clone(),
                otel_samples,
                otel_tool,
                self_reported: info.self_reported,
                foreign_windows,
                consumed_sample_ids,
            },
            located_neighbours,
            sessions,
        ));
    }
    // Deterministic order for tests and for stable log lines.
    out.sort_by_key(|(pa, _, _)| pa.short_id);
    Ok(out)
}
