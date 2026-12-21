//! The tasks a chart counts, and the replay that says when each was open.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use serde_json::Value;

use crate::chart::events::{entity_id_of, events_of, op_of, ts_of};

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
/// The three facts the reconstruction needs, and all three come from the same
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
}

/// Project `task.list` rows into burndown members.
///
/// One reader, because three surfaces need it — the dashboard, `tasqx chart
/// burndown` and the HTML report — and three copies of "which tasks, and were
/// they open" is three chances to answer one question differently. A row
/// missing `id` or `created` is skipped rather than guessed at.
pub fn members_of(tasks: &Value) -> Vec<Member> {
    tasks
        .get("tasks")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|t| {
                    let status = t.get("status").and_then(Value::as_str).unwrap_or("");
                    Some(Member {
                        id: t.get("id").and_then(Value::as_str)?.to_string(),
                        created: t
                            .get("created")
                            .and_then(Value::as_str)?
                            .parse::<Timestamp>()
                            .ok()?
                            .to_zoned(TimeZone::UTC)
                            .date(),
                        open_now: crate::render::status_is_open(status),
                        status: status.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Each member's close/reopen events, ascending — the replay [`open_on`]
/// reads. Split out of [`burndown`] so the HTML report asks the same question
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
        let state = match op_of(ev) {
            "done" => Lifecycle::Done,
            "cancel" => Lifecycle::Cancelled,
            "reopen" => Lifecycle::Open,
            // `task.modify {status: "cancelled"}` is a cancellation wearing a
            // `modify`, and it is the only cancel the JSON API and MCP can
            // write. Read the payload rather than the op name, or every
            // agent-cancelled task hangs open on the chart forever.
            "modify" => match ev
                .get("payload")
                .and_then(|p| p.get("status"))
                .and_then(Value::as_str)
            {
                Some("done") => Lifecycle::Done,
                Some("cancelled") => Lifecycle::Cancelled,
                Some("pending") | Some("active") | Some("backlog") => Lifecycle::Open,
                _ => continue,
            },
            _ => continue,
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

/// Whether `m` was open at the end of day `d`.
pub(crate) fn open_on(m: &Member, d: Date, moves: Option<&[(Timestamp, Lifecycle)]>) -> bool {
    if m.created > d {
        return false;
    }
    // The first change strictly AFTER day d tells us what it was just before:
    // something that closed had been open, something that reopened had been
    // closed.
    let next = moves.and_then(|v| {
        v.iter()
            .find(|(at, _)| at.to_zoned(TimeZone::UTC).date() > d)
            .map(|(_, state)| *state)
    });
    match next {
        Some(Lifecycle::Done | Lifecycle::Cancelled) => true,
        Some(Lifecycle::Open) => false,
        None => m.open_now,
    }
}
