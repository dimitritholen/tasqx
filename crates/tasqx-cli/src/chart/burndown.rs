//! Burndown: the open tasks at the end of each day.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use serde_json::Value;

use crate::chart::members::{lifecycle_moves, open_on, Lifecycle, Member};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemainingPoint {
    pub date: Date,
    pub remaining: u32,
}

/// Historically-correct remaining-open series over the last `days_n` days.
///
/// **Reconstructed BACKWARDS from today's status, not forwards from a default.**
/// That inversion is the whole design, and it is what makes the function total:
/// forwards, a task with no closing event in the window had to be *guessed* at,
/// and the guess was "open". Three reachable paths made that guess wrong —
///
/// * `store.import` writes one `import` event per task, for done tasks too
///   (`engine/transfer/import.rs`), and the export carries no history, so an imported
///   done task's only lifecycle row is a birth that nothing ever closes;
/// * a task added *and* finished before the window has no events in it at all,
///   and `member_ids` came from an unbounded `task.list` while the events came
///   from a bounded `event.list {from}` — "no events in the window" is not "no
///   events";
/// * `task.modify {status: "cancelled"}` — the JSON API's and MCP's only
///   cancellation path — writes `op: "modify"`, not `"cancel"`.
///
/// each of which drew a closed task as open on every day of the chart, and put
/// the last point above the number the status bar printed beside it.
///
/// Backwards there is nothing to guess. The state on day D is: it did not exist
/// if `created > D`; otherwise the first close-or-reopen strictly after D says
/// what it was just before that event (a task that closed was open; a task that
/// reopened was closed); and if nothing has happened since D, it is whatever it
/// is now. The inversion is total because the engine's preconditions are:
/// `done` only from pending/active, `cancel` only from backlog/pending/active,
/// `reopen` only from done/cancelled.
///
/// Births are no longer lifecycle events. `created` answers existence, so
/// `add`/`import` carry no information the snapshot does not already have —
/// which is exactly why the import case stops mattering.
///
/// Replay is ordered by parsed `Timestamp`. It cannot be ordered by the `ts`
/// string (jiff's fractional second is variable-length, so text order is not
/// time order — see `storage::event_id_floor`), and not by event id alone,
/// which comes from a clock read of its own. The id breaks a tie: events that
/// share a timestamp happened in the order of their ids.
///
/// **The intra-day rule is unchanged from D59**: the state at the end of day D
/// is the state before the first event of the next day that has one. What is
/// kept per member is the raw ascending event list rather than a per-day
/// collapse, because the inverse of "the last event of this day left it open"
/// is not well defined, while the inverse of one event always is.
pub fn burndown(
    result: &Value,
    members: &[Member],
    days_n: usize,
    anchor: Date,
) -> Vec<RemainingPoint> {
    burndown_with_scope(result, members, &Default::default(), days_n, anchor).0
}

/// [`burndown`], and the scope beside it: on each day, the tasks open that day
/// plus those finished since the window opened (D318). So scope less open is
/// the work done in the window, on every day of it, and a cancelled or deleted
/// task leaves the scope the day it is closed, also when it was reopened since.
///
/// `done_on` is the day each done task was completed, by id, from the same
/// `task.list` the members come from. The event log cannot answer it alone: an
/// imported done task has no `done` event.
pub fn burndown_with_scope(
    result: &Value,
    members: &[Member],
    done_on: &std::collections::HashMap<&str, Date>,
    days_n: usize,
    anchor: Date,
) -> (Vec<RemainingPoint>, Vec<u32>) {
    let days_n = days_n.max(1);
    let moves = lifecycle_moves(result, members);
    let start = anchor.saturating_sub(((days_n - 1) as i64).days());
    let day_of = |at: &Timestamp| at.to_zoned(TimeZone::UTC).date();
    let mut open = Vec::with_capacity(days_n);
    let mut scope = Vec::with_capacity(days_n);
    let mut d = start;
    for _ in 0..days_n {
        let (mut remaining, mut finished) = (0u32, 0u32);
        for m in members {
            let mine = moves.get(m.id.as_str()).map(Vec::as_slice);
            if open_on(m, d, mine) {
                remaining += 1;
                continue;
            }
            // Closed that day. In scope when it was finished in the window
            // and still is, or when the close that held that day, before a
            // later reopen, finished it in the window.
            let mine = mine.unwrap_or_default();
            let reopened = mine.iter().any(|(at, _)| day_of(at) > d);
            let counts = if reopened {
                mine.iter()
                    .rev()
                    .find(|(at, _)| day_of(at) <= d)
                    .is_some_and(|(at, to)| *to == Lifecycle::Done && day_of(at) >= start)
            } else {
                done_on
                    .get(m.id.as_str())
                    .is_some_and(|on| (start..=d).contains(on))
            };
            finished += u32::from(counts);
        }
        open.push(RemainingPoint { date: d, remaining });
        scope.push(remaining + finished);
        d = d.saturating_add(1i64.days());
    }
    (open, scope)
}

#[cfg(test)]
mod tests;
