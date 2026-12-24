//! The reminder thread (DESIGN.md §9): what is ripe is recorded and notified.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use super::error_transition::ErrorTransition;
use super::events::{max_event_rowid, pump};
use super::lock_recover;
use super::shared::{report_fatal, Shared};
use crate::datetime::local_day::Zone;
use crate::engine::Engine;
use crate::error::ApiError;
use crate::notify::Notifier;
use crate::scheduler::{self, ReminderScheduler};

/// Reminder scheduler tick. Reminders are human-scale, so ~200 ms of latency is
/// imperceptible while keeping the idle thread essentially free.
const REMINDER_TICK_MS: u64 = 200;

/// The daemon's reminder thread: own the min-heap, the clock, and the notifier.
///
/// Heap maintenance is **rebuild-on-change**, keyed off the same append-only
/// `events` rowid the push path watermarks against. When the max rowid moves,
/// *something* changed a task — a new `remind`, a moved `due`, a completion —
/// and the heap is rebuilt from the store (two queries). That satisfies §9's
/// "updated on every event notification" while keeping exactly one code path
/// that can construct the heap: incremental patching would need to re-derive
/// per-event which task changed and how, for no measurable gain at this scale,
/// and would be a second source of truth to drift.
///
/// External writes are covered for free — the rowid moves regardless of which
/// process wrote it, so a `remind` set by a one-shot CLI lands on the heap
/// within a tick without the daemon knowing that path exists.
///
/// This is the one place a clock is read: [`ReminderScheduler::pop_ripe`] takes
/// `now` as an argument, so the ripeness decision itself stays pure and testable.
pub(super) fn reminder_loop(sh: Shared, notifier: Arc<dyn Notifier>, shutdown: Arc<AtomicBool>) {
    // -1 can't be a real rowid, so the first tick always rebuilds.
    let mut seen_rowid: i64 = -1;
    let mut sched = ReminderScheduler::new();
    let mut fire_errors = ErrorTransition::default();
    let mut zone = None;

    while !shutdown.load(Ordering::Relaxed) {
        let now = crate::clock::now();
        seen_rowid = trusted(&mut zone, seen_rowid);
        match reminder_tick(
            &sh,
            &mut sched,
            seen_rowid,
            now,
            &*notifier,
            &scheduler::fire_one,
            &mut fire_errors,
        ) {
            Ok(next) => seen_rowid = next,
            Err(e) => {
                report_fatal(&sh, "reminder scheduler", &e);
                return;
            }
        }
        // Republish what the heap is holding, for the idle-shutdown check (D5)
        // in the accept loop. Written after the tick, so a reminder that just
        // fired is already gone from it and cannot keep the daemon alive
        // forever by looking permanently imminent.
        *lock_recover(&sh.next_reminder) = sched.peek_at();

        // Sleep in small steps so shutdown stays responsive.
        for _ in 0..(REMINDER_TICK_MS / 50).max(1) {
            if shutdown.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
}

/// The watermark the heap still answers to. A date without a time goes off by the
/// zone here (D377), so after a change of zone every instant in the heap may be
/// wrong and it is built again (`-1`). Not by when today begins: two zones can
/// share a midnight and part before the reminder.
fn trusted(zone: &mut Option<Zone>, seen_rowid: i64) -> i64 {
    let here = Some(Zone::here());
    if *zone == here {
        return seen_rowid;
    }
    *zone = here;
    -1
}

/// How a ripe reminder is recorded. Only ever [`scheduler::fire_one`] in
/// production; the indirection exists so tests can inject a failing write and
/// pin the recovery behaviour of the error path, which is otherwise reachable
/// only through disk/lock faults that cannot be provoked from a test.
type FireFn = dyn Fn(&Engine, &scheduler::Pending) -> Result<bool, ApiError> + Send + Sync;

/// One tick of [`reminder_loop`]: rebuild if the log moved, fire what is ripe.
/// Returns the watermark to carry into the next tick. `now` is injected, so a
/// test drives ripeness by argument and never sleeps.
///
/// **The returned watermark may only ever be a rowid the heap was actually built
/// from** (or `-1`, meaning "rebuild unconditionally next tick"). Advancing it to
/// a rowid read at any *later* point silently swallows writes the heap never saw:
/// an external `task.add` committing during the fire/notify window would be
/// marked seen without being scheduled, and its reminder would never fire. That
/// is why there is no post-fire adoption of `max_event_rowid` here — the daemon's
/// own `reminded` rows do cost one extra rebuild on the next tick, but a rebuild
/// is two queries and is idempotent (`rebuild` filters already-reminded pairs via
/// `reminded_keys`), so re-seeing our own writes can never re-fire anything.
fn reminder_tick(
    sh: &Shared,
    sched: &mut ReminderScheduler,
    seen_rowid: i64,
    now: jiff::Timestamp,
    notifier: &dyn Notifier,
    fire: &FireFn,
    fire_errors: &mut ErrorTransition,
) -> Result<i64, ApiError> {
    let mut seen = seen_rowid;

    // 1. Rebuild if the event log moved (start, or any task change).
    let cur = {
        let g = lock_recover(&sh.engine);
        max_event_rowid(&g)?
    };
    if cur != seen {
        let rebuilt = {
            let g = lock_recover(&sh.engine);
            ReminderScheduler::rebuild(&g)
        }?;
        *sched = rebuilt;
        seen = cur;
    }

    // 2. Fire everything ripe. The engine lock is held only for the event
    //    write and released before notifying — a D-Bus/WinRT call can block
    //    for a long time and must never serialize other clients.
    let ripe = sched.pop_ripe(now);
    let mut fired_any = false;
    // One pass over the ripe set is one tick for log-throttling purposes: a task
    // that does not report a failure below has recovered, per task, without any
    // other task's success speaking for it.
    fire_errors.begin_tick();
    for p in &ripe {
        let fired = {
            let g = lock_recover(&sh.engine);
            fire(&g, p)
        };
        match fired {
            // Deduped (already reminded) => do NOT notify. Recovery needs no
            // call: not reporting a failure for this task in this tick *is* the
            // recovery signal, and it cannot speak for any other task.
            Ok(fired) => {
                if fired {
                    fired_any = true;
                    notifier.notify(&scheduler::notification_for(p));
                }
            }
            Err(e) => {
                fire_errors.report(
                    p.short_id,
                    format!(
                        "could not record reminder for #{}: {}",
                        p.short_id, e.message
                    ),
                    &*sh.logger,
                );
                // `pop_ripe` already took this entry off the heap and the failed
                // write left no event behind, so the watermark would otherwise
                // still match and the next tick would skip the rebuild — dropping
                // the reminder forever. Invalidate instead: the store is the
                // source of truth and will re-schedule it (or filter it, if the
                // write did land after all).
                seen = -1;
            }
        }
    }
    // Push the `reminded` rows to subscribers immediately rather than waiting
    // for the poller — this is the headless verification surface (§9).
    if fired_any {
        pump(sh)?;
    }
    Ok(seen)
}

#[cfg(test)]
mod tests;
