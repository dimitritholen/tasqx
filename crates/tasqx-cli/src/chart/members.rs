//! The tasks a chart counts, and the replay that says when each was open.

use jiff::civil::Date;
use jiff::Timestamp;
use serde_json::Value;
use tasqx_core::datetime::local_day::local_date;

use crate::chart::events::{entity_id_of, events_of, op_of, ts_of};
use tasqx_core::engine::replay::{status_after, status_before};

/// What a lifecycle event leaves the task as. Done and cancelled both close
/// it, and only the first is work that got finished (D318).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lifecycle {
    Open,
    Done,
    Cancelled,
}

/// One task the burndown counts, as the caller already knows it.
///
/// The facts the reconstruction needs, and all of them come from the same
/// `task.list` snapshot the rest of the screen is built from — which is the
/// point: the burndown and the header can no longer disagree about a task,
/// because they are reading one answer.
#[derive(Clone, Debug)]
pub struct Member {
    pub id: String,
    /// When the task was created. Existence comes from here, not from an `add`
    /// event, so a window that clipped the birth off costs nothing.
    pub created: Date,
    /// Whether it is open NOW — `Status::is_open()`, the same predicate the
    /// status bar counts.
    pub open_now: bool,
    /// The current status text (`"done"`, `"cancelled"`, `"pending"`, …).
    ///
    /// `open_now` alone cannot tell `heatmap`/`throughput` what they need
    /// (#164): both "done" and "cancelled" are `!open_now`, but only "done"
    /// belongs on a completions chart, and only "cancelled" is the D24
    /// exclusion `report` already applies to `added`. Compared by literal
    /// string, the same choice `burndown`'s `modify` arm already makes for
    /// the same reason — tasqx has no closed enum for a status a *different*
    /// build of core might have written.
    pub status: String,
    /// The day a done task was completed, never later than today: a date a
    /// fast clock put in the future is work that is finished now.
    pub done_on: Option<Date>,
}

impl Member {
    /// A task as the snapshot of `today` has it.
    pub fn new(
        id: &str,
        status: &str,
        created: Timestamp,
        completed: Option<Timestamp>,
        today: Date,
    ) -> Member {
        Member {
            id: id.to_string(),
            created: local_date(created),
            open_now: crate::render::status_is_open(status),
            status: status.to_string(),
            done_on: completed
                .filter(|_| status == "done")
                .map(|at| local_date(at).min(today)),
        }
    }
}

/// Project `task.list` rows into burndown members.
///
/// One reader, because three surfaces need it — the dashboard, `tasqx chart
/// burndown` and the HTML report — and three copies of "which tasks, and were
/// they open" is three chances to answer one question differently. A row
/// missing `id` or `created` is skipped rather than guessed at.
pub fn members_of(tasks: &Value, today: Date) -> Vec<Member> {
    let member = |row: &Value| {
        let text = |key: &str| row.get(key).and_then(Value::as_str);
        let instant = |key: &str| text(key)?.parse::<Timestamp>().ok();
        Some(Member::new(
            text("id")?,
            text("status").unwrap_or(""),
            instant("created")?,
            instant("completed"),
            today,
        ))
    };
    tasks
        .get("tasks")
        .and_then(Value::as_array)
        .map(|rows| rows.iter().filter_map(member).collect())
        .unwrap_or_default()
}

/// Each member's close/reopen events, ascending — the replay [`open_on`]
/// reads. Split out of `burndown` so the HTML report asks the same question
/// per task and per day (D212) rather than keeping a second replay.
pub(crate) fn lifecycle_moves<'a>(
    result: &Value,
    members: &'a [Member],
) -> std::collections::HashMap<&'a str, Vec<(Timestamp, Lifecycle)>> {
    use std::collections::{HashMap, HashSet};
    let ids: HashSet<&str> = members.iter().map(|m| m.id.as_str()).collect();

    // Births are deliberately
    // absent — `Member::created` carries existence.
    let mut moves: HashMap<&str, Vec<(Timestamp, &str, Lifecycle)>> = HashMap::new();
    for ev in events_of(result) {
        let Some(id) = entity_id_of(ev) else { continue };
        let Some(&id) = ids.get(id) else { continue };
        let Some(at) = ts_of(ev).and_then(|s| s.parse::<Timestamp>().ok()) else {
            continue;
        };
        let Some(state) = lifecycle_of(ev) else {
            continue;
        };
        let event = ev.get("id").and_then(Value::as_str).unwrap_or("");
        moves.entry(id).or_default().push((at, event, state));
    }
    moves
        .into_iter()
        .map(|(id, mut v)| {
            // `event.list` answers newest first, so events that share a
            // timestamp arrive in reverse; their ids ascend as they were written.
            v.sort_unstable_by_key(|(at, event, _)| (*at, *event));
            (id, v.into_iter().map(|(at, _, to)| (at, to)).collect())
        })
        .collect()
}

/// The operations that can open or close a task: what [`lifecycle_moves`]
/// reads, and all a burndown asks `event.list` for, so a page that tags and
/// notes filled cannot push a task's own moves off it.
pub(crate) const LIFECYCLE_OPS: [&str; 5] = ["done", "cancel", "reopen", "modify", "undo"];

/// What one event leaves its task as, when it opens or closes it.
fn lifecycle_of(ev: &Value) -> Option<Lifecycle> {
    let op = op_of(ev);
    if !LIFECYCLE_OPS.contains(&op) {
        return None;
    }
    let payload = ev.get("payload").unwrap_or(&Value::Null);
    let after = lifecycle_of_status(status_after(op, payload)?)?;
    // An `undo` of a `start` or a `stop` finds the task open and leaves it open.
    // Read as a reopening, it says that the task was closed the day before.
    let before = status_before(op, payload).and_then(lifecycle_of_status);
    (before != Some(Lifecycle::Open) || after != Lifecycle::Open).then_some(after)
}

fn lifecycle_of_status(status: &str) -> Option<Lifecycle> {
    match status {
        "done" => Some(Lifecycle::Done),
        "cancelled" => Some(Lifecycle::Cancelled),
        "pending" | "active" | "backlog" | "triage" => Some(Lifecycle::Open),
        _ => None,
    }
}

/// Whether `m` was open at the end of day `d`.
pub(crate) fn open_on(m: &Member, d: Date, moves: Option<&[(Timestamp, Lifecycle)]>) -> bool {
    if m.created > d {
        return false;
    }
    // The first change strictly AFTER day d tells us what it was just before:
    // something that closed had been open, something that reopened had been
    // closed. With none, it is what it is now, except that a done task's last
    // close is dated by its `completed` (D339): an import carries the date
    // and not the event. Only moves after d are read, so a log cut before d
    // gives the same answer.
    let next = moves.and_then(|v| {
        v.iter()
            .find(|(at, _)| local_date(*at) > d)
            .map(|(_, state)| *state)
    });
    match next {
        Some(Lifecycle::Done | Lifecycle::Cancelled) => true,
        Some(Lifecycle::Open) => false,
        None => m.open_now || m.done_on.is_some_and(|on| on > d),
    }
}
