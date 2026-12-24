//! The reminder scheduler (DESIGN.md §9, daemon path).
//!
//! An in-memory **min-heap of upcoming reminder timestamps**, rebuilt from the
//! store on daemon start and whenever an event says a task changed. The daemon
//! owns the thread and the clock; everything here is pure enough to test:
//!
//!  * [`ReminderScheduler::rebuild`] reads the store. It takes **no** `now` —
//!    it loads every *unfired* reminder regardless of when it ripens, so
//!    "what is scheduled" and "what is ripe" stay separate concerns.
//!  * [`ReminderScheduler::pop_ripe`] takes `now` **explicitly**, exactly like
//!    `datetime::parse_when` / `recur::days_to_next`. No hidden clock read sits
//!    anywhere in the ripeness decision, so tests drive time by argument and
//!    never sleep.
//!
//! **A reminder that ripened while the daemon was down still fires**, once, on
//! the next start (§9: "survives sleep by re-checking on wake"). That is what
//! makes dedupe load-bearing rather than decorative.
//!
//! **Dedupe / idempotency** (§9 "a fired reminder writes a `reminded` event so
//! it never double-fires"): the `reminded` event row *is* the dedupe record.
//! `rebuild` filters already-reminded (task, instant) pairs out of the heap in
//! one query, and [`fire_one`] re-checks inside its own transaction — so a
//! restart, a concurrent external writer, and a mid-tick rebuild all converge on
//! exactly one delivery per (task, instant). Keying on the *instant* and not just
//! the task is deliberate: moving `due` moves a relative reminder to a genuinely
//! new instant, which should fire again.

use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;

use jiff::Timestamp;
use serde_json::json;

use crate::datetime::local_day::{clock::time_text, deadline_date, whole_day};
use crate::datetime::parse_ts;
use crate::engine::Engine;
use crate::error::ApiError;
use crate::notify::Notification;
use crate::remind;
use crate::storage::reminded_keys;

/// One scheduled reminder: the task it belongs to plus the instant it ripens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pending {
    /// The task's UUID. Half of the `(task, instant)` dedupe key that makes a
    /// reminder fire exactly once across restarts.
    pub task_id: String,
    /// The task's `short_id`, carried so the notification can name something the
    /// user can act on, and used as the heap's tie-break for determinism.
    pub short_id: i64,
    /// The task title at rebuild time. A snapshot: a title edited after the heap
    /// was built shows the old text until the next rebuild.
    pub title: String,
    /// The task's `due` at rebuild time (carried for the notification body).
    pub due: Option<String>,
    /// The resolved instant as the store spells it: the other half of the key.
    pub at: Timestamp,
    /// When it ripens on the clock here, which for a date without a time depends
    /// on the zone (D377). Never recorded, so a change of zone fires nothing twice.
    pub ripe: Timestamp,
}

/// Ordered by fire instant, then `short_id`. The tie-break is not cosmetic: it
/// makes `pop_ripe` a *deterministic* sequence when several reminders share an
/// instant, which the tests rely on.
impl Ord for Pending {
    fn cmp(&self, other: &Self) -> Ordering {
        self.ripe
            .cmp(&other.ripe)
            .then(self.short_id.cmp(&other.short_id))
    }
}

impl PartialOrd for Pending {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A min-heap of upcoming reminders. `BinaryHeap` is a max-heap, so entries are
/// wrapped in `Reverse` — the root is always the soonest reminder.
#[derive(Default)]
pub struct ReminderScheduler {
    heap: BinaryHeap<Reverse<Pending>>,
}

impl ReminderScheduler {
    /// An empty scheduler (nothing scheduled).
    pub fn new() -> Self {
        ReminderScheduler {
            heap: BinaryHeap::new(),
        }
    }

    /// Rebuild the heap from the store: every live task carrying a `remind`,
    /// minus the (task, instant) pairs already reminded.
    ///
    /// Skipped, by design:
    ///  * `done` / `cancelled` tasks — a finished task has nothing to remind about;
    ///  * relative reminders on a task with no `due` — unanchored, so there is no
    ///    instant to schedule (see [`remind::resolve`]);
    ///  * unparseable specs — a bad row must never wedge the whole scheduler.
    ///
    /// Two queries total, regardless of task count.
    pub fn rebuild(engine: &Engine) -> Result<Self, ApiError> {
        let fired = reminded_keys(engine.conn())?;
        let conn = engine.conn();
        // "Live task" here is exactly `is_open()` — the doc comment above states
        // the rule as "skip done/cancelled", which is the same partition, so this
        // shares the predicate rather than keeping a fourth hand-typed copy.
        // Enum-derived, never caller text — see `Status::sql_in_list`.
        // D238: a proposal is not reminded of; `can_be_overdue` is open minus
        // triage, the same set every overdue count reads.
        let open = crate::types::Status::sql_in_list(crate::types::Status::can_be_overdue);
        let mut stmt = conn.prepare(&format!(
            "SELECT id, short_id, title, due, remind FROM tasks \
             WHERE remind IS NOT NULL AND status IN ({open}) \
             ORDER BY short_id",
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;

        let mut heap = BinaryHeap::new();
        for row in rows {
            let (task_id, short_id, title, due, spec) = row?;
            // An unanchored or unparseable reminder is simply not scheduled.
            let Some(at) = remind::resolve(&spec, due.as_deref()) else {
                continue;
            };
            if fired.contains(&(task_id.clone(), at.to_string())) {
                continue; // already delivered — never fire twice (across restarts).
            }
            let ripe = remind::fires_at(&spec, due.as_deref()).unwrap_or(at);
            heap.push(Reverse(Pending {
                ripe,
                task_id,
                short_id,
                title,
                due,
                at,
            }));
        }
        Ok(ReminderScheduler { heap })
    }

    /// The soonest scheduled instant, if any.
    ///
    /// Not a deadline the loop sleeps to: the daemon ticks on a fixed
    /// `daemon::reminders::REMINDER_TICK_MS` regardless, which is why a reminder can fire
    /// up to one tick late and why that latency is a constant rather than a
    /// property of the heap. What reads it is `daemon::reminders::reminder_loop`, which
    /// republishes it after every tick so the idle-shutdown check (D5) can ask
    /// whether leaving now would strand a delivery.
    pub fn peek_at(&self) -> Option<Timestamp> {
        self.heap.peek().map(|Reverse(p)| p.ripe)
    }

    /// Pop every reminder ripe at `now` (fire instant at or before `now`), in
    /// chronological order. `now` is explicit — this function never reads a clock.
    pub(crate) fn pop_ripe(&mut self, now: Timestamp) -> Vec<Pending> {
        let mut out = Vec::new();
        while let Some(Reverse(p)) = self.heap.peek() {
            if p.ripe > now {
                break; // heap is ordered: nothing behind this is ripe either.
            }
            let _ = p;
            let Reverse(p) = self.heap.pop().expect("peeked, so pop cannot fail");
            out.push(p);
        }
        out
    }
}

/// Fire one reminder: write its `reminded` event, transactionally and
/// idempotently. Returns whether it actually fired (`false` = already reminded,
/// so the caller must NOT notify).
///
/// Thin wrapper over the `reminder.fire` API method, so the daemon path and any
/// future one-shot path go through the identical seam.
pub(crate) fn fire_one(engine: &Engine, p: &Pending) -> Result<bool, ApiError> {
    let res = engine.reminder_fire(&json!({ "ref": p.short_id, "at": p.at.to_string() }))?;
    Ok(res
        .get("fired")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false))
}

/// Build the user-facing notification for a ripe reminder.
pub(crate) fn notification_for(p: &Pending) -> Notification {
    Notification {
        short_id: p.short_id,
        title: p.title.clone(),
        body: p.due.as_deref().map_or_else(String::new, due_text),
    }
}

/// `due Fri 18 Sep 09:00`, on the clock here (D382).
fn due_text(due: &str) -> String {
    let Some(at) = parse_ts(due) else {
        return format!("due {due}");
    };
    let day = deadline_date(at).strftime("%a %-d %b");
    match whole_day(at) {
        Some(_) => format!("due {day}"),
        None => format!("due {day} {}", time_text(at)),
    }
}

#[cfg(test)]
mod tests;
