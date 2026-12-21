//! The heatmap: completions per day, and the streaks in them.

use jiff::civil::Date;
use jiff::ToSpan;
use serde_json::Value;

use crate::chart::events::{entity_id_of, ev_date, events_of, op_of, ts_of};
use crate::chart::members::Member;

/// One cell of the completion heatmap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DayCount {
    pub date: Date,
    pub count: u32,
}

/// Completions per day across the last `weeks` weeks, ending on `anchor`.
/// Returns a contiguous day series (oldest→newest), aligned so the last column
/// is the week containing `anchor`.
///
/// `members` (#164) makes this agree with `report`/`throughput`: a raw `done`
/// EVENT tally double-counts a task closed, reopened and closed again (one
/// task, two events, one of them superseded) — so only members whose CURRENT
/// status is "done" are tallied, at their LATEST `done` event's date.
pub fn heatmap(result: &Value, members: &[Member], weeks: usize, anchor: Date) -> Vec<DayCount> {
    let weeks = weeks.max(1);
    use std::collections::HashMap;
    let done_now: std::collections::HashSet<&str> = members
        .iter()
        .filter(|m| m.status == "done")
        .map(|m| m.id.as_str())
        .collect();
    // Each currently-done member's LATEST `done` event date.
    let mut latest_done: HashMap<&str, Date> = HashMap::new();
    for ev in events_of(result) {
        if op_of(ev) != "done" {
            continue;
        }
        let Some(id) = entity_id_of(ev) else { continue };
        if !done_now.contains(id) {
            continue;
        }
        if let Some(d) = ts_of(ev).and_then(ev_date) {
            latest_done
                .entry(id)
                .and_modify(|cur| {
                    if d > *cur {
                        *cur = d;
                    }
                })
                .or_insert(d);
        }
    }
    let mut tally: HashMap<Date, u32> = HashMap::new();
    for d in latest_done.into_values() {
        *tally.entry(d).or_insert(0) += 1;
    }

    // Window: from the Monday `weeks-1` weeks before the anchor's Monday,
    // through the anchor's Sunday — a whole-week grid.
    let days_from_mon = anchor.weekday().to_monday_zero_offset() as i64;
    let this_monday = anchor.saturating_sub(days_from_mon.days());
    let start = this_monday.saturating_sub((((weeks - 1) * 7) as i64).days());
    let total_days = weeks * 7;

    let mut out = Vec::with_capacity(total_days);
    let mut d = start;
    for _ in 0..total_days {
        out.push(DayCount {
            date: d,
            count: *tally.get(&d).unwrap_or(&0),
        });
        d = d.saturating_add(1i64.days());
    }
    out
}

/// Longest run of consecutive days (up to & including `anchor`) with ≥1 done.
pub fn current_streak(days: &[DayCount], anchor: Date) -> u32 {
    let mut streak = 0u32;
    let mut d = anchor;
    let map: std::collections::HashMap<Date, u32> =
        days.iter().map(|dc| (dc.date, dc.count)).collect();
    loop {
        match map.get(&d) {
            Some(c) if *c > 0 => {
                streak += 1;
                d = d.saturating_sub(1i64.days());
            }
            _ => break,
        }
    }
    streak
}

/// Longest run of consecutive done-days anywhere in the series.
pub fn best_streak(days: &[DayCount]) -> u32 {
    let mut best = 0u32;
    let mut cur = 0u32;
    for dc in days {
        if dc.count > 0 {
            cur += 1;
            best = best.max(cur);
        } else {
            cur = 0;
        }
    }
    best
}

#[cfg(test)]
mod tests;
