//! A reminder fires once, and neither a failed write nor a late task loses it.

use std::sync::atomic::AtomicUsize;
use std::sync::Mutex;

use jiff::Timestamp;
use serde_json::{json, Value};

use super::*;
use crate::daemon::tests::shared;
use crate::scheduler::Pending;

fn ts(s: &str) -> Timestamp {
    s.parse().unwrap()
}

/// Records deliveries, so a test asserts on the notification surface itself
/// rather than on internal bookkeeping.
#[derive(Default)]
struct Collecting(Mutex<Vec<i64>>);

impl Notifier for Collecting {
    fn notify(&self, n: &crate::notify::Notification) {
        lock_recover(&self.0).push(n.short_id);
    }
}

impl Collecting {
    fn fired(&self) -> Vec<i64> {
        lock_recover(&self.0).clone()
    }
}

fn add(sh: &Shared, title: &str, due: &str, remind: &str) -> i64 {
    let g = lock_recover(&sh.engine);
    let r = g
        .task_add(&json!({ "title": title, "due": due, "remind": remind }))
        .unwrap();
    r.get("short_id").and_then(Value::as_i64).unwrap()
}

/// New York and Lima both begin the 7th of March 2026 at 05:00Z, and New York is
/// an hour ahead by the 9th. A heap made in the one sends too early in the other.
#[test]
fn a_change_of_zone_with_the_same_midnight_moves_the_reminder() {
    use crate::datetime::local_day::{local_date, local_midnight, pinned};

    let sh = shared(Engine::open_in_memory().unwrap());
    let id = add(&sh, "in advance", "2026-03-09T23:59:59Z", "-2d");
    let notifier = Collecting::default();
    let mut sched = ReminderScheduler::new();
    let (mut zone, mut seen) = (None, -1);
    let mut tick = |now: &str| {
        seen = trusted(&mut zone, seen);
        let errors = &mut ErrorTransition::default();
        let fire = &scheduler::fire_one;
        seen = reminder_tick(&sh, &mut sched, seen, ts(now), &notifier, fire, errors).unwrap();
        notifier.fired()
    };

    let before = "2026-03-08T03:59:58Z";
    pinned::set("EST5EDT,M3.2.0,M11.1.0");
    let midnight = local_midnight(local_date(ts(before)));
    assert!(tick(before).is_empty());
    pinned::set("<-05>5");
    assert_eq!(local_midnight(local_date(ts(before))), midnight);
    assert!(
        tick("2026-03-08T03:59:59Z").is_empty(),
        "New York's instant"
    );
    assert_eq!(tick("2026-03-08T04:59:59Z"), [id], "Lima's");
}

/// The type can only key by task if the call site hands it the task. This
/// pins the wiring: one tick with two failing reminders must leave two
/// separately-suppressed subjects, not one slot they overwrite in turn.
#[test]
fn reminder_failures_are_tracked_per_task() {
    let sh = shared(Engine::open_in_memory().unwrap());
    let first = add(&sh, "ship it", "2026-07-20T17:00:00Z", "-1h");
    let second = add(&sh, "pay rent", "2026-07-20T17:00:00Z", "-1h");
    let notifier = Collecting::default();
    let mut sched = ReminderScheduler::new();
    let mut fire_errors = ErrorTransition::default();
    let now = ts("2026-07-20T16:00:00Z");
    let always_fails =
        |_: &Engine, _: &Pending| -> Result<bool, ApiError> { Err(ApiError::internal("busy")) };

    let seen = reminder_tick(
        &sh,
        &mut sched,
        -1,
        now,
        &notifier,
        &always_fails,
        &mut fire_errors,
    )
    .unwrap();
    assert_eq!(seen, -1, "both failures force a rebuild");
    let mut subjects: Vec<i64> = fire_errors.current.keys().copied().collect();
    subjects.sort_unstable();
    assert_eq!(
        subjects,
        vec![first, second],
        "each failing task must own its suppression slot"
    );

    // Second tick, same two failures: both are now repeats and stay quiet.
    reminder_tick(
        &sh,
        &mut sched,
        seen,
        now,
        &notifier,
        &always_fails,
        &mut fire_errors,
    )
    .unwrap();
    for id in [first, second] {
        assert!(
            !fire_errors.enter(id, &format!("could not record reminder for #{id}: busy")),
            "#{id} must still be suppressed after a second identical tick"
        );
    }
}

/// A failed write must not consume the reminder. `pop_ripe` has already taken
/// the entry off the heap, and a fire that fails leaves no event behind — so
/// if the tick still reported "nothing changed", the next tick would skip the
/// rebuild and the reminder would be lost forever, in neither the heap nor the
/// store's reminded set. It must be retried instead.
#[test]
fn a_failed_fire_is_retried_on_the_next_tick_rather_than_dropped() {
    let sh = shared(Engine::open_in_memory().unwrap());
    let id = add(&sh, "ship it", "2026-07-20T17:00:00Z", "-1h"); // ripens 16:00Z
    let notifier = Collecting::default();
    let mut sched = ReminderScheduler::new();
    let mut fire_errors = ErrorTransition::default();
    let now = ts("2026-07-20T16:00:00Z");

    // Tick 1: the write fails the way a disk error / busy-timeout would —
    // no event row is written, so the event rowid does NOT move.
    let calls = AtomicUsize::new(0);
    let flaky = move |e: &Engine, p: &Pending| -> Result<bool, ApiError> {
        if calls.fetch_add(1, Ordering::Relaxed) == 0 {
            return Err(ApiError::internal("disk I/O error"));
        }
        scheduler::fire_one(e, p)
    };
    let seen = reminder_tick(
        &sh,
        &mut sched,
        -1,
        now,
        &notifier,
        &flaky,
        &mut fire_errors,
    )
    .unwrap();
    assert!(
        notifier.fired().is_empty(),
        "a failed write must not notify"
    );
    assert_eq!(
        seen, -1,
        "a failed fire must force the next tick to rebuild"
    );

    // Tick 2: nothing external happened. The reminder must still come back.
    let seen = reminder_tick(
        &sh,
        &mut sched,
        seen,
        now,
        &notifier,
        &flaky,
        &mut fire_errors,
    )
    .unwrap();
    assert_eq!(
        notifier.fired(),
        vec![id],
        "the reminder must fire after a retry"
    );
    assert_ne!(seen, -1, "a clean tick re-establishes the watermark");
}

/// The watermark may only ever advance to a rowid the heap was actually built
/// from. Adopting the max rowid *after* firing swallows any write that landed
/// during the fire/notify window: that task is marked seen without ever being
/// scheduled, so its reminder never fires. The fire closure below commits
/// exactly in that window — which is what a client dispatch thread does.
#[test]
fn a_write_landing_during_the_fire_window_is_still_scheduled() {
    let sh = shared(Engine::open_in_memory().unwrap());
    add(&sh, "ship it", "2026-07-20T17:00:00Z", "-1h"); // ripens 16:00Z
    let notifier = Collecting::default();
    let mut sched = ReminderScheduler::new();
    let mut fire_errors = ErrorTransition::default();
    let now = ts("2026-07-20T16:00:00Z");

    // Fires for real, then — still inside the tick, exactly as a concurrent
    // client would — commits a brand-new task whose reminder is already ripe.
    // This task was never on the heap the tick was built from.
    let injected = AtomicUsize::new(0);
    let racing = move |e: &Engine, p: &Pending| -> Result<bool, ApiError> {
        let out = scheduler::fire_one(e, p);
        if injected.fetch_add(1, Ordering::Relaxed) == 0 {
            e.task_add(&json!({
                "title": "pay rent",
                "due": "2026-07-20T17:00:00Z",
                "remind": "-2h",
            }))
            .unwrap();
        }
        out
    };
    let seen = reminder_tick(
        &sh,
        &mut sched,
        -1,
        now,
        &notifier,
        &racing,
        &mut fire_errors,
    )
    .unwrap();

    // The tick must NOT claim to have seen the racing write.
    let cur = {
        let g = lock_recover(&sh.engine);
        max_event_rowid(&g).unwrap()
    };
    assert_ne!(
        seen, cur,
        "must not adopt a rowid the heap was never built from"
    );

    // Next tick: "pay rent" (ripe at 15:00Z) must be picked up and fire.
    reminder_tick(
        &sh,
        &mut sched,
        seen,
        now,
        &notifier,
        &scheduler::fire_one,
        &mut fire_errors,
    )
    .unwrap();
    let fired = notifier.fired();
    assert!(
        fired.contains(&2),
        "a reminder created during the fire window must still fire, got {fired:?}",
    );
}
