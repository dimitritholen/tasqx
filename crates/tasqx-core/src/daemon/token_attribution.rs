//! The token-attribution thread (DESIGN.md §10): finished tasks get their measured
//! tokens.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use super::error_transition::ErrorTransition;
use super::events::{max_event_rowid, pump, rebuild_due_after};
use super::lock_recover;
use super::shared::{report_fatal, Shared};
use crate::attribution;
use crate::engine::Engine;
use crate::error::ApiError;

/// Token-attribution tick (#17). Attribution is post-hoc bookkeeping, not
/// interactive, so a slower cadence than reminders keeps the idle thread cheap.
const ATTRIBUTION_TICK_MS: u64 = 500;

/// The first wait before a task whose attribution failed transiently (a
/// transcript that has not flushed yet) is tried again. Each further failure
/// doubles it, up to [`ATTRIBUTION_RETRY_MAX_SECS`].
const ATTRIBUTION_RETRY_FIRST_SECS: i64 = 1;

/// The longest wait between two tries of one waiting task.
const ATTRIBUTION_RETRY_MAX_SECS: i64 = 30;

/// How one attribution is recorded. Only ever [`attribution::attribute_one`] in
/// production; the indirection mirrors `FireFn` so a test can inject a failing
/// write and pin the retry path (otherwise reachable only through disk/lock
/// faults that cannot be provoked from a test).
type AttributeFn = dyn Fn(
        &Engine,
        &attribution::PendingAttribution,
        &attribution::AttributionResult,
    ) -> Result<bool, ApiError>
    + Send
    + Sync;

/// The daemon's token-attribution thread (#17): watch the event log for
/// completions, reconstruct each task's tokens from the AI tool's transcript,
/// and store them as measured `token_usage` rows.
///
/// Sibling of `reminder_loop`, and deliberately the same shape: a cursor over
/// the append-only `events` rowid, a rebuild-on-change pending set derived from
/// the store (so a task completed while no daemon ran is caught up for free on
/// the next tick, exactly like a reminder missed while down), and its own
/// clock. It keeps its OWN cursor — never `Shared.watermark`, which gates the
/// broadcast dedupe — following `reminder_tick`'s "only adopt a rowid you
/// built from" invariant.
pub(super) fn attribution_loop(sh: Shared, shutdown: Arc<AtomicBool>) {
    // -1 can't be a real rowid, so the first tick always rebuilds — this is the
    // catch-up-on-start scan over the whole store (§10).
    let mut seen_rowid: i64 = -1;
    let mut errors = ErrorTransition::default();
    let mut retries = HashMap::new();

    while !shutdown.load(Ordering::Relaxed) {
        match attribution_tick(
            &sh,
            seen_rowid,
            crate::clock::now(),
            &attribution::attribute_one,
            &mut errors,
            &mut retries,
        ) {
            Ok(next) => seen_rowid = next,
            // A tick returns Err ONLY for a genuinely fatal store fault (the
            // event-rowid read, the pending query, or the pump). A missing or
            // drifted transcript is transient and handled per-task inside the
            // tick — it must NEVER reach report_fatal, or a routine
            // rotated/renamed transcript would take the whole daemon down.
            Err(e) => {
                report_fatal(&sh, "token attribution", &e);
                return;
            }
        }

        // Sleep in small steps so shutdown stays responsive.
        for _ in 0..(ATTRIBUTION_TICK_MS / 50).max(1) {
            if shutdown.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
}

/// The log message for one tick's batch of newly-banked measurements (#218),
/// or `None` when the tick measured nothing (an all-attributed store, or a
/// tick that only wrote empty terminating markers).
fn attribution_summary_line(count: usize, tokens: u64, any_low_confidence: bool) -> Option<String> {
    if count == 0 {
        return None;
    }
    let plural = if count == 1 { "" } else { "s" };
    let confidence_note = if any_low_confidence {
        ", confidence low"
    } else {
        ""
    };
    Some(format!(
        "attributed {count} completion{plural} ({tokens} tokens{confidence_note})"
    ))
}

/// One tick of [`attribution_loop`]: if a `done` landed, rebuild the pending
/// set from the store, parse each task's transcript OFF the engine lock, and
/// write the result through the idempotent [`Engine::token_attribute`] under a
/// short lock. Returns the watermark to carry into the next tick.
///
/// `now` is injected (matching the `reminder_tick` seam) and used only to
/// decide when an absent explicit transcript has been retried long enough to
/// give up; the attribution window itself is reconstructed entirely from event
/// timestamps.
///
/// The returned watermark obeys the same invariant as `reminder_tick`: it may
/// only be a rowid the pending set was actually built from, or one past which
/// no `done` or `import` row has landed since such a build (D276). A transient
/// per-task failure (a not-yet-flushed transcript, a failed write) leaves no
/// `tokens.attributed` row, so the task stays pending; `retries` holds, per
/// task and completion, when to try it again and the wait after that. After a
/// build every pending task is banked or waiting in `retries`. A new candidate
/// comes from a new `done` row (`correlated_done_scan` reads candidates from
/// `done` rows alone, and an import copies them in under the same op) or from
/// a committed import, which can add the task row a logged `done` names or
/// fold a recurrence's copies into one ([`rebuild_due_after`]). So a tick
/// rebuilds when either landed past the watermark or a retry is due, and
/// otherwise reads only the new rows; it parses only the pending tasks
/// that are not waiting out a retry.
fn attribution_tick(
    sh: &Shared,
    seen_rowid: i64,
    now: jiff::Timestamp,
    attribute: &AttributeFn,
    errors: &mut ErrorTransition,
    retries: &mut HashMap<(String, String), (jiff::Timestamp, i64)>,
) -> Result<i64, ApiError> {
    let retry_due = retries.values().any(|(due, _)| *due <= now);
    let (cur, rebuild) = {
        let g = lock_recover(&sh.engine);
        let cur = max_event_rowid(&g)?;
        // D276: only a `done` or an `import` row changes who is a candidate,
        // so when none landed past the watermark the last build still holds —
        // a range read over the new rows instead of the full scan under this
        // lock.
        let rebuild = seen_rowid < 0 || (cur != seen_rowid && rebuild_due_after(&g, seen_rowid)?);
        (cur, rebuild)
    };
    if !rebuild && !retry_due {
        return Ok(cur);
    }

    // Build the pending set under a SHORT lock, then release it: transcripts can
    // be large and must never be parsed while holding the engine mutex.
    let pending = {
        let g = lock_recover(&sh.engine);
        attribution::pending_with_sessions(&g)?
    };
    retries.retain(|(task, end), _| {
        pending
            .iter()
            .any(|(pa, _, _)| &pa.task_id == task && &pa.window_end == end)
    });

    let mut wrote_any = false;
    // #218: how many of this tick's writes carried real spend, their summed
    // total, and whether any leaned on the lowest-trust confidence — the
    // makings of the one-line summary `attribution_summary_line` renders
    // below, so a first-run backlog is announced instead of banked in
    // silence.
    let mut measured_count = 0usize;
    let mut measured_tokens: u64 = 0;
    let mut measured_low_confidence = false;
    // One pass over the pending set is one tick for log-throttling purposes, the
    // same contract `reminder_tick` uses: every message below embeds the task's
    // short_id, so a throttle keyed on one global string would see two failing
    // tasks alternate and count every line as a transition.
    errors.begin_tick();
    for (pa, neighbours, sessions) in &pending {
        if retries
            .get(&(pa.task_id.clone(), pa.window_end.clone()))
            .is_some_and(|(due, _)| *due > now)
        {
            errors.carry(pa.short_id);
            continue;
        }
        // Heavy transcript parse, OFF the lock.
        let result = match attribution::compute_attribution_sessions(pa, neighbours, sessions, now)
        {
            Ok(r) => r,
            Err(e) => {
                errors.report(
                    pa.short_id,
                    format!(
                        "could not read transcript for #{}: {}",
                        pa.short_id, e.message
                    ),
                    &*sh.logger,
                );
                back_off(retries, pa, now);
                continue;
            }
        };
        // Re-lock briefly to write via the idempotent method.
        let written = {
            let g = lock_recover(&sh.engine);
            attribute(&g, pa, &result)
        };
        match written {
            // Recovery needs no call: not reporting a failure for this task in
            // this tick *is* the recovery signal, and — unlike the old global
            // `recovered()` — one task's success cannot re-arm another task's
            // suppressed log line.
            Ok(did_write) => {
                if did_write {
                    wrote_any = true;
                    if result.found {
                        measured_count += 1;
                        measured_tokens = measured_tokens.saturating_add(result.totals.total());
                        if result.confidence == crate::tokens::CONFIDENCE_LOW {
                            measured_low_confidence = true;
                        }
                        // D111: OTLP also held a non-empty result for this
                        // window, but log-parse (the more complete source)
                        // won — surface the disagreement rather than
                        // discarding it silently.
                        if let Some(otel_total) = result.otel_disagreement {
                            sh.logger.log(
                                "daemon",
                                &format!(
                                    "note: #{} log-parse ({} tokens) disagreed with \
                                     buffered OTLP ({} tokens) for the same window; log-parse won",
                                    pa.short_id,
                                    result.totals.total(),
                                    otel_total
                                ),
                            );
                        }
                    }
                }
            }
            Err(e) => {
                errors.report(
                    pa.short_id,
                    format!(
                        "could not record token attribution for #{}: {}",
                        pa.short_id, e.message
                    ),
                    &*sh.logger,
                );
                back_off(retries, pa, now);
            }
        }
    }

    if let Some(line) =
        attribution_summary_line(measured_count, measured_tokens, measured_low_confidence)
    {
        sh.logger.log("daemon", &line);
    }

    // Push `tokens.attributed` rows to subscribers immediately (the headless
    // verification surface, mirroring the reminder path).
    if wrote_any {
        pump(sh)?;
    }

    Ok(cur)
}

/// Schedule `pa`'s next try after a transient failure: [`ATTRIBUTION_RETRY_FIRST_SECS`]
/// after the first, then twice the previous wait, up to [`ATTRIBUTION_RETRY_MAX_SECS`].
fn back_off(
    retries: &mut HashMap<(String, String), (jiff::Timestamp, i64)>,
    pa: &attribution::PendingAttribution,
    now: jiff::Timestamp,
) {
    let key = (pa.task_id.clone(), pa.window_end.clone());
    let wait = retries
        .get(&key)
        .map_or(ATTRIBUTION_RETRY_FIRST_SECS, |(_, wait)| {
            (wait * 2).min(ATTRIBUTION_RETRY_MAX_SECS)
        });
    retries.insert(key, (now + jiff::SignedDuration::from_secs(wait), wait));
}

#[cfg(test)]
mod tests;
