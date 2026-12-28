//! The standup: done, running, next and stuck.

use std::collections::{HashMap, HashSet};

use jiff::{Timestamp, ToSpan};
use serde_json::Value;
use tasqx_core::datetime::local_day::{
    clock_instant, deadline_date,
    distance::{distance, Distance},
};
use tasqx_core::filter::overdue_at;
use tasqx_core::markdown::dur_compact;

use crate::html::model::Task;
use crate::html::page::{Page, Scope};
use crate::html::period::day_of;
use crate::html::values::esc;
use crate::html::words::{age_text, count, day_name, secs};
use crate::html::STANDUP_ROWS;

/// `40m`, `3h`: a time that is today, so also the 25 hours of the day the clock goes
/// back stay hours (D387).
fn today_text(secs: i64) -> String {
    let rounded = |unit: i64| (secs + unit / 2) / unit;
    if secs < 3_600 {
        format!("{}m", rounded(60).max(1))
    } else {
        format!("{}h", rounded(3_600))
    }
}

/// Why a deadline puts a task under Next: it is late, or less than four days off.
fn due_reason(due: Timestamp, now: Timestamp) -> Option<String> {
    if overdue_at(due, now) {
        let late = match distance(due, now) {
            Distance::Days(days) => format!("{}d", days.abs()),
            // A date without a time is not late on its own day.
            Distance::Today => return None,
            Distance::Seconds(secs) => today_text(secs.abs()),
        };
        Some(format!("overdue by {late}"))
    } else if secs(clock_instant(due), now) < 4 * 86_400 {
        Some(format!("due {}", day_name(deadline_date(due))))
    } else {
        None
    }
}

impl<'a> Page<'a> {
    pub(super) fn standup(&self, s: &Scope) -> String {
        let m = self.m;
        let now = m.now;
        let today = day_of(now);
        let yesterday = today.saturating_sub(1.day());
        let t = |i: usize| &m.tasks[i];
        let pj = |i: usize| {
            if s.all() && self.single().is_none() {
                format!("{} · ", esc(t(i).project))
            } else {
                String::new()
            }
        };

        let mut done: Vec<usize> = s
            .ix
            .iter()
            .copied()
            .filter(|&i| m.is(i, "done") && t(i).completed.is_some_and(|c| day_of(c) == yesterday))
            .collect();
        done.sort_by_key(|&i| std::cmp::Reverse(t(i).completed));
        let done_rows = list(&done, "Nothing finished yesterday.", |i| {
            let x = t(i);
            let unproven = x.checks.0 > 0 && x.checks.1 < x.checks.0;
            let time = match (x.tracked > 0, x.est) {
                (true, Some(e)) => format!(
                    "{} tracked of {} est.",
                    dur_compact(x.tracked),
                    dur_compact(e)
                ),
                (true, None) => format!("{} tracked, no estimate", dur_compact(x.tracked)),
                (false, Some(e)) => format!("no time tracked, {} est.", dur_compact(e)),
                (false, None) => "no time tracked, no estimate".to_string(),
            };
            format!(
                "<li class=\"st-done\">{}<span class=\"meta\">{}{time}{}</span></li>",
                tlink(x),
                pj(i),
                if unproven { " · <b>unproven</b>" } else { "" }
            )
        });

        let since = |x: &Task| x.started.unwrap_or(x.created);
        let mut active: Vec<usize> =
            s.ix.iter()
                .copied()
                .filter(|&i| m.is(i, "active"))
                .collect();
        active.sort_by_key(|&i| since(t(i)));
        let active_rows = list(&active, "Nothing started.", |i| {
            let x = t(i);
            let age = secs(now, since(x));
            let stale = age > 5 * 86_400;
            format!(
                "<li class=\"{}\">{}<span class=\"meta\">{}started {} ago{}</span></li>",
                if stale { "st-over" } else { "st-active" },
                tlink(x),
                pj(i),
                age_text(age),
                if stale { " · <b>stale</b>" } else { "" }
            )
        });

        let mut blocked: Vec<(usize, usize)> =
            s.ix.iter()
                .copied()
                .filter(|&i| t(i).blocked_now)
                .map(|i| (i, m.depth(i, &mut HashSet::new())))
                .collect();
        blocked.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then(prio_rank(t(a.0).priority).cmp(&prio_rank(t(b.0).priority)))
                .then(t(a.0).created.cmp(&t(b.0).created))
        });
        let ids: Vec<usize> = blocked.iter().map(|b| b.0).collect();
        let depth: HashMap<usize, usize> = blocked.iter().copied().collect();
        let blocked_rows = list(&ids, "Nothing blocked.", |i| {
            let x = t(i);
            let on = x
                .deps
                .iter()
                .copied()
                .find(|&j| m.open_on(j, today))
                .map(|j| format!("#{} <b>{}</b>", t(j).short, esc(t(j).title)))
                .unwrap_or_else(|| {
                    "<span class=\"redact\">a task outside this report</span>".to_string()
                });
            let d = depth.get(&i).copied().unwrap_or(1);
            format!(
                "<li class=\"st-blocked\">{}<span class=\"meta\">{}waiting on {on}{}</span></li>",
                tlink(x),
                pj(i),
                if d > 1 {
                    format!(" · chain of {}", d + 1)
                } else {
                    String::new()
                }
            )
        });

        let mut next: Vec<(usize, f64, String)> =
            s.ix.iter()
                .copied()
                .filter(|&i| t(i).working && m.is(i, "pending") && !t(i).blocked_now)
                .map(|i| {
                    let x = t(i);
                    let mut why: Vec<String> = Vec::new();
                    why.extend(x.due.and_then(|due| due_reason(due, now)));
                    if x.priority == "H" {
                        why.push("high priority".to_string());
                    }
                    let unblocks = x.blocks.iter().filter(|&&j| m.open_on(j, today)).count();
                    if unblocks > 0 {
                        why.push(format!("unblocks {}", count(unblocks, "task")));
                    }
                    if let Some(r) = x.reopened {
                        why.push(format!("reopened {} ago", age_text(secs(now, r))));
                    }
                    if why.is_empty() {
                        why.push(format!(
                            "ready task, open {}",
                            age_text(secs(now, x.created))
                        ));
                    }
                    why.truncate(2);
                    let urgency = x.v.get("urgency").and_then(Value::as_f64).unwrap_or(0.0);
                    (i, urgency, why.join(" · "))
                })
                .collect();
        next.sort_by(|a, b| b.1.total_cmp(&a.1).then(t(a.0).short.cmp(&t(b.0).short)));
        next.truncate(5);
        let reasons: HashMap<usize, String> = next.iter().map(|n| (n.0, n.2.clone())).collect();
        let next_ids: Vec<usize> = next.iter().map(|n| n.0).collect();
        let next_rows = list(&next_ids, "Nothing ready.", |i| {
            let x = t(i);
            let over = x.due.is_some_and(|d| overdue_at(d, now));
            // D236: whose it is, when someone else holds a live claim on it.
            // The export carries the claim as stored; liveness is the one rule.
            let held = match (
                x.v.get("claimed_by").and_then(Value::as_str),
                x.v.get("claim_expires").and_then(Value::as_str),
            ) {
                (Some(by), Some(until))
                    if tasqx_core::engine::task::lease_is_live(until, now)
                        && by != tasqx_core::engine::task::SHELL_HOLDER =>
                {
                    format!("claimed by {} · ", esc(by))
                }
                _ => String::new(),
            };
            format!(
                "<li class=\"{}\">{}<span class=\"meta\">{}{held}<b>{}</b></span></li>",
                if over { "st-over" } else { "" },
                tlink(x),
                pj(i),
                esc(reasons.get(&i).map_or("", String::as_str))
            )
        });

        // D238: proposals are not ranked until accepted, so they are counted
        // under the ranking rather than in it.
        let triage = s.ix.iter().filter(|&&i| m.is(i, "triage")).count();
        format!(
            "<div><h3>Done yesterday <span class=\"count\">{}</span></h3>{done_rows}</div>\
             <div><h3>In progress <span class=\"count\">{}</span></h3>{active_rows}</div>\
             <div><h3>Blocked <span class=\"count\">{}</span></h3>{blocked_rows}</div>\
             <div><h3>Next 5</h3>{next_rows}<p class=\"triage\">{triage} in triage, \
             not ranked until accepted · <code>tasqx triage</code></p></div>",
            done.len(),
            active.len(),
            ids.len(),
        )
    }
}

/// The standup's rows, `STANDUP_ROWS` of them, and how many more.
fn list(ix: &[usize], none: &str, row: impl Fn(usize) -> String) -> String {
    if ix.is_empty() {
        return format!("<p class=\"empty\">{none}</p>");
    }
    let mut s = String::from("<ul class=\"rows\">");
    for &i in ix.iter().take(STANDUP_ROWS) {
        s.push_str(&row(i));
    }
    if ix.len() > STANDUP_ROWS {
        s.push_str(&format!(
            "<li class=\"more\">+{} more — search below</li>",
            ix.len() - STANDUP_ROWS
        ));
    }
    s + "</ul>"
}

/// A task's id, which opens it in the overlay, and its title.
pub(super) fn tlink(t: &Task) -> String {
    format!(
        "<button type=\"button\" class=\"tid\" data-id=\"{0}\">#{0}</button> {1}",
        t.short,
        esc(t.title)
    )
}

fn prio_rank(p: &str) -> u8 {
    match p {
        "H" => 0,
        "M" => 1,
        "L" => 2,
        _ => 3,
    }
}
