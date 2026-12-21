//! Throughput: tasks added and done per ISO week.

use jiff::civil::Date;
use jiff::ToSpan;
use serde_json::Value;

use crate::chart::events::{entity_id_of, ev_date, events_of, op_of, ts_of};
use crate::chart::members::Member;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeekBucket {
    pub iso_year: i16,
    pub iso_week: i8,
    pub added: u32,
    pub done: u32,
}

impl WeekBucket {
    pub fn label(&self) -> String {
        format!("W{:02}", self.iso_week)
    }
    pub fn net(&self) -> i64 {
        self.added as i64 - self.done as i64
    }
}

/// Bucket `add` vs `done` events into the last `weeks` ISO weeks (oldest→newest),
/// including empty weeks so the series is contiguous.
///
/// `members` (#164, #162) is what makes this agree with `report`, on both the
/// membership axis and the double-counting axis: a raw event tally
/// double-counts `done` for a task closed, reopened and closed again (one task,
/// two events), counts `add` for a task that was later cancelled (which
/// `report` excludes by default, D24), and — with no membership scoping at all
/// — draws for the whole store while every other stat on a filtered `report
/// --html <filter>` page answered the filter (#162), because `report --html`
/// hands this function the store-wide `event.list` result (D59 bounds it by
/// time, not by scope). Neither bucket can be answered from the event log
/// alone — it has no idea what a task's status is NOW, or whether it is even
/// in scope.
///
///  * only events for an id present in `members` are counted at all.
///  * `added` skips a task whose CURRENT status is cancelled, matching D24.
///  * `done` counts each CURRENTLY-done task once, at its LATEST `done` event
///    — the event log's other `done` rows for that id (superseded by a
///    `reopen`) are not a second completion.
///
/// Every caller passes the membership it actually has — the terminal `chart
/// throughput` command's own unfiltered run computes the full-store list via
/// `burndown_members(engine, &[])`, a filtered one via its own filter-DSL
/// argv (#663/D173), same as a filtered report computes its scoped one — so
/// this takes `&[Member]`, not an `Option`, and is never asked to count
/// anonymously.
pub fn throughput(
    result: &Value,
    members: &[Member],
    weeks: usize,
    anchor: Date,
) -> Vec<WeekBucket> {
    let weeks = weeks.max(1);
    // Build the ordered list of (iso_year, iso_week) keys for the window.
    let mut keys: Vec<(i16, i8)> = Vec::with_capacity(weeks);
    let mut d = anchor;
    for _ in 0..weeks {
        let iso = d.iso_week_date();
        keys.push((iso.year(), iso.week()));
        d = d.saturating_sub(7i64.days());
    }
    keys.reverse(); // oldest first
    let mut buckets: Vec<WeekBucket> = keys
        .iter()
        .map(|(y, w)| WeekBucket {
            iso_year: *y,
            iso_week: *w,
            added: 0,
            done: 0,
        })
        .collect();

    use std::collections::HashMap;
    // Doubles as the membership scope (#162): an id absent from `members` has
    // no entry here at all, so `status_of.get(id)` returning `None` excludes
    // it from both `added` and `done` just as surely as a separate id-set
    // would — one lookup answers "in scope?" and "what status?" together.
    let status_of: HashMap<&str, &str> = members
        .iter()
        .map(|m| (m.id.as_str(), m.status.as_str()))
        .collect();

    let mut bump_added = |date: Date| {
        let iso = date.iso_week_date();
        if let Some(b) = buckets
            .iter_mut()
            .find(|b| b.iso_year == iso.year() && b.iso_week == iso.week())
        {
            b.added += 1;
        }
    };

    // Each currently-done member's LATEST `done` event date — a task closed,
    // reopened and closed again must count once, on the completion that
    // actually stands today, not once per historical event.
    let mut latest_done: HashMap<&str, Date> = HashMap::new();

    for ev in events_of(result) {
        let (Some(ts), op) = (ts_of(ev), op_of(ev)) else {
            continue;
        };
        if op != "add" && op != "done" {
            continue;
        }
        let Some(id) = entity_id_of(ev) else { continue };
        let Some(&status) = status_of.get(id) else {
            continue; // not in scope
        };
        let Some(date) = ev_date(ts) else { continue };
        match op {
            "add" => {
                if status != "cancelled" {
                    bump_added(date);
                }
            }
            "done" => {
                if status == "done" {
                    latest_done
                        .entry(id)
                        .and_modify(|d| {
                            if date > *d {
                                *d = date;
                            }
                        })
                        .or_insert(date);
                }
            }
            _ => unreachable!(),
        }
    }
    for date in latest_done.into_values() {
        let iso = date.iso_week_date();
        if let Some(b) = buckets
            .iter_mut()
            .find(|b| b.iso_year == iso.year() && b.iso_week == iso.week())
        {
            b.done += 1;
        }
    }
    buckets
}

/// 4-week average done/week (velocity) over the last four ISO weeks that have
/// FULLY elapsed as of `anchor` — independent of whatever window `--weeks`
/// asked to display (#234 item 4).
///
/// Averaging over whatever `buckets` happen to be on screen made `--weeks 1`
/// report a single partial week's rate under the label "4-wk velocity", which
/// doubled the true figure the moment the window narrowed to include today's
/// (necessarily incomplete) ISO week. Anchoring on the Sunday before the
/// current week's Monday always lands on four COMPLETE weeks, however wide the
/// caller's own display window is.
pub fn velocity_4wk(result: &Value, members: &[Member], anchor: Date) -> f64 {
    let days_from_mon = anchor.weekday().to_monday_zero_offset() as i64;
    let this_monday = anchor.saturating_sub(days_from_mon.days());
    let last_complete_sunday = this_monday.saturating_sub(1i64.days());
    let buckets = throughput(result, members, 4, last_complete_sunday);
    if buckets.is_empty() {
        return 0.0;
    }
    let sum: u32 = buckets.iter().map(|b| b.done).sum();
    sum as f64 / buckets.len() as f64
}

#[cfg(test)]
mod tests;
