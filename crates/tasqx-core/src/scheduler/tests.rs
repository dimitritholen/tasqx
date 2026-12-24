//! What the reminder heap holds, and the order it gives it back in.

use super::*;
use serde_json::Value;

impl ReminderScheduler {
    fn len(&self) -> usize {
        self.heap.len()
    }

    fn is_empty(&self) -> bool {
        self.heap.is_empty()
    }
}

fn ts(s: &str) -> Timestamp {
    s.parse().unwrap()
}

/// A task with `due` + `remind`, added through the real API.
fn add(engine: &Engine, title: &str, due: Option<&str>, remind: &str) -> i64 {
    let mut p = json!({ "title": title, "remind": remind });
    if let Some(d) = due {
        p["due"] = json!(d);
    }
    let r = engine.task_add(&p).unwrap();
    r.get("short_id").and_then(Value::as_i64).unwrap()
}

#[test]
fn rebuild_resolves_relative_offsets_against_due() {
    let e = Engine::open_in_memory().unwrap();
    add(&e, "ship it", Some("2026-07-20T17:00:00Z"), "-1h");
    let s = ReminderScheduler::rebuild(&e).unwrap();
    assert_eq!(s.len(), 1);
    assert_eq!(s.peek_at().unwrap(), ts("2026-07-20T16:00:00Z"));
}

#[test]
fn heap_orders_soonest_first_regardless_of_insert_order() {
    let e = Engine::open_in_memory().unwrap();
    // Added latest-first; the heap must still surface the soonest.
    add(&e, "late", Some("2026-07-25T17:00:00Z"), "-1h");
    add(&e, "early", Some("2026-07-20T17:00:00Z"), "-1h");
    add(&e, "middle", Some("2026-07-22T17:00:00Z"), "-1h");
    let mut s = ReminderScheduler::rebuild(&e).unwrap();
    assert_eq!(s.peek_at().unwrap(), ts("2026-07-20T16:00:00Z"));
    let ripe = s.pop_ripe(ts("2026-09-01T00:00:00Z"));
    let titles: Vec<&str> = ripe.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(
        titles,
        vec!["early", "middle", "late"],
        "chronological order"
    );
}

/// Reminders sharing one instant pop in `short_id` order whichever way they
/// went in; without the tie-break in `Ord` the heap order is arbitrary (#75).
#[test]
fn reminders_at_one_instant_pop_in_short_id_order() {
    let at = ts("2026-07-20T16:00:00Z");
    let pending = |short_id: i64| Pending {
        task_id: format!("id-{short_id}"),
        short_id,
        title: format!("t{short_id}"),
        due: None,
        at,
        ripe: at,
    };
    for order in [[1, 2, 3, 4, 5], [5, 4, 3, 2, 1], [3, 5, 1, 4, 2]] {
        let mut s = ReminderScheduler::new();
        for id in order {
            s.heap.push(Reverse(pending(id)));
        }
        let ids: Vec<i64> = s.pop_ripe(at).iter().map(|p| p.short_id).collect();
        assert_eq!(ids, vec![1, 2, 3, 4, 5], "inserted as {order:?}");
    }
}

#[test]
fn pop_ripe_is_driven_entirely_by_the_injected_now() {
    let e = Engine::open_in_memory().unwrap();
    add(&e, "ship it", Some("2026-07-20T17:00:00Z"), "-1h"); // ripens 16:00Z
    let mut s = ReminderScheduler::rebuild(&e).unwrap();

    // A second early: not ripe.
    assert!(s.pop_ripe(ts("2026-07-20T15:59:59Z")).is_empty());
    assert_eq!(s.len(), 1, "a non-ripe reminder stays on the heap");

    // Exactly at the instant: ripe (boundary is inclusive).
    let ripe = s.pop_ripe(ts("2026-07-20T16:00:00Z"));
    assert_eq!(ripe.len(), 1);
    assert_eq!(ripe[0].title, "ship it");
    assert!(s.is_empty(), "a popped reminder leaves the heap");
}

#[test]
fn unanchored_and_finished_tasks_are_not_scheduled() {
    let e = Engine::open_in_memory().unwrap();
    // `task.add`/`task.modify` refuse an offset remind with no `due` to
    // anchor it (tasqx audit #142) — the shape this arm exists to guard
    // is now unreachable through the API, only through a route that
    // predates the guard: an older store, or `store.import`, which does
    // not run the same cross-field check `task.add` does. A direct
    // column write stands in for that here, the same way
    // `store_with_an_unrecognized_status` (reports/summary_tests.rs) stands in
    // for a status value no current writer can produce either.
    add(&e, "no due", Some("2026-07-20T17:00:00Z"), "-1h");
    e.conn()
        .execute("UPDATE tasks SET due = NULL WHERE title = 'no due'", [])
        .unwrap();
    // Absolute remind, but the task gets completed -> nothing to remind about.
    let done = add(
        &e,
        "finished",
        Some("2026-07-20T17:00:00Z"),
        "2026-07-19T08:00:00Z",
    );
    e.task_done(&json!({ "ref": done })).unwrap();
    assert_eq!(ReminderScheduler::rebuild(&e).unwrap().len(), 0);
}

/// The inclusion side of `rebuild`'s status filter. Every guard here was
/// exclusion-only — `unanchored_and_finished_tasks_are_not_scheduled` seeds
/// a `done` task, and the `add` helper always produces `pending` — so no
/// test ever gave a `backlog` task a reminder. Narrowing the generated
/// `IN (…)` list to drop `'backlog'` therefore left the whole suite green
/// while every reminder on a waiting or scheduled task silently stopped
/// firing, which is indistinguishable from never having set one.
///
/// `backlog` is exactly the status where a reminder matters most: the task
/// is parked until a future date, so the reminder is the only thing that
/// will bring it back to your attention.
#[test]
fn a_backlog_task_still_gets_its_reminder_scheduled() {
    let e = Engine::open_in_memory().unwrap();
    // `wait` in the future parks the task in `backlog`.
    let r = e
        .task_add(&json!({
            "title": "parked but due later",
            "wait": "2999-01-01T00:00:00Z",
            "remind": "2026-07-19T08:00:00Z",
        }))
        .unwrap();
    assert_eq!(r["status"], "backlog", "fixture must actually be backlog");

    let s = ReminderScheduler::rebuild(&e).unwrap();
    assert_eq!(
        s.len(),
        1,
        "a backlog task's reminder must still be scheduled"
    );
    assert_eq!(s.peek_at().unwrap(), ts("2026-07-19T08:00:00Z"));
}

#[test]
fn absolute_reminder_schedules_without_a_due() {
    let e = Engine::open_in_memory().unwrap();
    add(&e, "standalone", None, "2026-07-19T08:00:00Z");
    let s = ReminderScheduler::rebuild(&e).unwrap();
    assert_eq!(s.len(), 1);
    assert_eq!(s.peek_at().unwrap(), ts("2026-07-19T08:00:00Z"));
}

#[test]
fn fire_one_writes_a_reminded_event_and_is_idempotent() {
    let e = Engine::open_in_memory().unwrap();
    add(&e, "ship it", Some("2026-07-20T17:00:00Z"), "-1h");
    let mut s = ReminderScheduler::rebuild(&e).unwrap();
    let ripe = s.pop_ripe(ts("2026-07-20T16:00:00Z"));
    assert_eq!(ripe.len(), 1);

    assert!(fire_one(&e, &ripe[0]).unwrap(), "first fire delivers");
    // The event log is the dedupe record AND the headless verification surface.
    let evts = e.event_list(&json!({ "entity": "task" })).unwrap();
    let reminded: Vec<&Value> = evts["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v.get("op") == Some(&json!("reminded")))
        .collect();
    assert_eq!(reminded.len(), 1, "exactly one reminded event");

    // Firing the same (task, instant) again is a no-op — no second event.
    assert!(!fire_one(&e, &ripe[0]).unwrap(), "second fire is deduped");
    let evts = e.event_list(&json!({ "entity": "task" })).unwrap();
    let n = evts["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v.get("op") == Some(&json!("reminded")))
        .count();
    assert_eq!(n, 1, "dedupe must not append a second reminded event");
}

#[test]
fn restart_does_not_refire_an_already_reminded_reminder() {
    let e = Engine::open_in_memory().unwrap();
    add(&e, "ship it", Some("2026-07-20T17:00:00Z"), "-1h");

    // First "run": ripe and fired.
    let mut s = ReminderScheduler::rebuild(&e).unwrap();
    let ripe = s.pop_ripe(ts("2026-07-20T16:00:00Z"));
    assert!(fire_one(&e, &ripe[0]).unwrap());

    // Restart: rebuild from the same store. The reminder is in the past and
    // still unfired-looking by timestamp alone — only the `reminded` event
    // keeps it off the heap.
    let s2 = ReminderScheduler::rebuild(&e).unwrap();
    assert!(
        s2.is_empty(),
        "a restart must not re-schedule a fired reminder"
    );
}

#[test]
fn a_reminder_missed_while_down_still_fires_once_on_restart() {
    let e = Engine::open_in_memory().unwrap();
    add(&e, "missed me", Some("2026-07-20T17:00:00Z"), "-1h");
    // Nothing fired it yet; the daemon starts long after the instant passed.
    let mut s = ReminderScheduler::rebuild(&e).unwrap();
    assert_eq!(s.len(), 1, "a past-due unfired reminder is still scheduled");
    let ripe = s.pop_ripe(ts("2026-08-01T00:00:00Z"));
    assert_eq!(ripe.len(), 1);
    assert!(fire_one(&e, &ripe[0]).unwrap(), "it fires once, late");
}

#[test]
fn moving_due_moves_a_relative_reminder_to_a_new_instant_that_fires_again() {
    let e = Engine::open_in_memory().unwrap();
    let id = add(&e, "ship it", Some("2026-07-20T17:00:00Z"), "-1h");

    let mut s = ReminderScheduler::rebuild(&e).unwrap();
    let ripe = s.pop_ripe(ts("2026-07-20T16:00:00Z"));
    assert!(fire_one(&e, &ripe[0]).unwrap());

    // Push `due` out a day: the offset is symbolic, so the reminder follows
    // it to a genuinely new instant — which is a new reminder, not a re-fire.
    e.task_modify(&json!({ "ref": id, "set": { "due": "2026-07-21T17:00:00Z" } }))
        .unwrap();
    let mut s2 = ReminderScheduler::rebuild(&e).unwrap();
    assert_eq!(s2.len(), 1, "the moved reminder is scheduled again");
    assert_eq!(s2.peek_at().unwrap(), ts("2026-07-21T16:00:00Z"));
    let ripe2 = s2.pop_ripe(ts("2026-07-21T16:00:00Z"));
    assert!(
        fire_one(&e, &ripe2[0]).unwrap(),
        "a new instant fires on its own merit"
    );
}

#[test]
fn notification_carries_short_id_title_and_due() {
    let e = Engine::open_in_memory().unwrap();
    let id = add(&e, "ship it", Some("2026-07-20T17:00:00Z"), "-1h");
    let mut s = ReminderScheduler::rebuild(&e).unwrap();
    let ripe = s.pop_ripe(ts("2026-07-20T16:00:00Z"));
    let n = notification_for(&ripe[0]);
    assert_eq!(n.short_id, id);
    assert_eq!(n.title, "ship it");
    assert_eq!(n.body, "due 2026-07-20T17:00:00Z");
}
