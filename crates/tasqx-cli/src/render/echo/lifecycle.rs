//! A task from `add` to `done`, and its clock in between.

use jiff::Timestamp;
use serde_json::Value;

use crate::render::echo::card::{draw, moved, outcome, released, Card};
use crate::render::echo::context::Weight;
use crate::render::echo::fact::{exact_duration, running_for, secs, sid, Fact};
use crate::render::echo::Titles;
use crate::render::{day_ago, due_cell, field_ts, s, san, InstantKind};
use crate::theme::Ctx;

/// `tasqx add`. `task` is the task as `task.get` reads it back; the write's own
/// five-field result carries no priority or estimate.
pub fn added(ctx: &Ctx, task: &Value, now: Timestamp) -> String {
    let mut card = Card::new(task, outcome(ctx, "added"));
    card.context.recur = true;
    // Finding #10 (audit-2026-09): a task that landed in no project must say
    // so and name the way out, not just omit the project, which reads like
    // every other add.
    // A task filed behind a future `wait` is out of `list`'s default view, so
    // the echo is the one place the reader learns it went to the backlog.
    if s(task, "status") == "backlog" {
        let until = field_ts(task, "wait")
            .map(|w| format!("backlog until {}", due_cell(w, now)))
            .unwrap_or_else(|| "backlog".to_string());
        card.lead.push(Fact::role(ctx, "muted", &until));
    }
    if s(task, "project").is_empty() {
        card.lead.push(Fact::role(ctx, "warn", "no project"));
        card.lead
            .push(Fact::detail(ctx, "set a default with tasqx use <project>"));
    }
    draw(ctx, card, now)
}

/// `tasqx start`. `task` is the read-back (the write's result when that failed);
/// `titles` names the tasks D6 auto-stopped to make room.
pub fn started(ctx: &Ctx, result: &Value, task: &Value, titles: &Titles, now: Timestamp) -> String {
    let already = result
        .get("already_running")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut card = if already {
        // Finding #9: a re-run start is not a start, and nothing changed, so
        // nothing is bold. Since when is the one thing it can add.
        let mut c = Card::new(task, Fact::new("already running", "already running"));
        if let Some(since) =
            field_ts(result, "interval_started").or_else(|| field_ts(task, "active_since"))
        {
            c.lead.extend(running_for(ctx, since, now));
        }
        c
    } else {
        Card::new(task, outcome(ctx, "started"))
    };
    card.below = result
        .get("auto_stopped")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|x| {
                    // `tracked` on an auto-stopped entry is the interval just
                    // closed, not the task's total (task/start.rs: `elapsed_iso`).
                    // Not bold: bold is the card's, for what this write
                    // changed on the task it named.
                    let what =
                        Fact::role(ctx, "timer.active", &interval_fact(ctx, &s(x, "tracked")));
                    moved(ctx, None, sid(x), what, titles)
                })
                .collect()
        })
        .unwrap_or_default();
    draw(ctx, card, now)
}

/// `stopped after 5m`: the one spelling of a closed interval (D126), whatever
/// closed it. A zero interval says `stopped` and no more.
fn interval_fact(ctx: &Ctx, interval: &str) -> String {
    if secs(interval) == 0 {
        return "stopped".to_string();
    }
    format!("stopped after {}", exact_duration(ctx, interval))
}

/// `tracked 3h41 of 4h`; `None` for a zero total. Bold only where the write
/// is known to have changed the total: `stop` closed an interval into it, and
/// `done` may or may not have, which its result does not say.
pub(super) fn tracked_fact(ctx: &Ctx, tracked: &str, est: &str, weight: Weight) -> Option<Fact> {
    let changed = weight == Weight::Changed;
    if secs(tracked) == 0 {
        return None;
    }
    let mut text = format!("tracked {}", exact_duration(ctx, tracked));
    if !est.is_empty() {
        // The estimate at the total's precision: `of 3h30`, not a rounded
        // `of 4h` that reads as under it when the total is 11m over.
        text.push_str(&format!(" of {}", exact_duration(ctx, est)));
    }
    Some(if changed {
        Fact::changed(ctx, "card.strong", &text)
    } else {
        Fact::role(ctx, "card.strong", &text)
    })
}

/// `tasqx stop`: the interval it closed, and the total when that says more.
pub fn stopped(ctx: &Ctx, result: &Value, task: &Value, now: Timestamp) -> String {
    let interval = s(result, "interval");
    let tracked = s(result, "tracked");
    let est = s(task, "estimate");
    let what = interval_fact(ctx, &interval);
    let mut card = Card::new(task, Fact::changed(ctx, "timer.active", &what));
    // "Says more" is judged on what the reader sees: a total that reads the
    // same as the interval beside it is the same fact twice (rule 11).
    if exact_duration(ctx, &tracked) != exact_duration(ctx, &interval) {
        if let Some(f) = tracked_fact(ctx, &tracked, &est, Weight::Changed) {
            card.lead.push(f);
            card.context.est = false;
        }
    }
    draw(ctx, card, now)
}

/// `tasqx claim`: who holds the task now and until when (D236). `op` says
/// whether this took, renewed or took over the lease.
pub fn claimed(ctx: &Ctx, result: &Value, task: &Value, now: Timestamp) -> String {
    let verb = match s(result, "op").as_str() {
        "renew" => "renewed",
        "takeover" => "taken over",
        _ => "claimed",
    };
    let expires = s(result, "claim_expires");
    let mut until = crate::render::instant_value(ctx, InstantKind::Stamp, &expires, now);
    // D132: a clock on screen is UTC and says so, after the clock.
    let (day, rest) = until.split_at(until.find(" (").unwrap_or(until.len()));
    if day.contains(':') && !day.ends_with('Z') {
        until = format!("{day} UTC{rest}");
    }
    let what = format!("{verb} by {} until {until}", san(&s(result, "claimed_by")));
    draw(ctx, Card::new(task, outcome(ctx, &what)), now)
}

/// `tasqx release`: the claim given up (D236).
pub fn claim_released(ctx: &Ctx, result: &Value, task: &Value, now: Timestamp) -> String {
    let mut what = format!("released by {}", san(&s(result, "released_by")));
    if result.get("forced").and_then(Value::as_bool) == Some(true) {
        what.push_str(", forced");
    }
    draw(ctx, Card::new(task, outcome(ctx, &what)), now)
}

/// `tasqx adjust`: the correction, signed, and the total it left (D166).
pub fn adjusted(ctx: &Ctx, result: &Value, task: &Value, now: Timestamp) -> String {
    let delta = s(result, "delta");
    let (sign, magnitude) = match delta.strip_prefix('-') {
        Some(m) => ("-", m.to_string()),
        None => ("+", delta.clone()),
    };
    let what = format!("adjusted {sign}{}", exact_duration(ctx, &magnitude));
    let mut card = Card::new(task, outcome(ctx, &what));
    if let Some(f) = tracked_fact(
        ctx,
        &s(result, "tracked"),
        &s(task, "estimate"),
        Weight::Changed,
    ) {
        card.lead.push(f);
        card.context.est = false;
    }
    draw(ctx, card, now)
}

/// `tasqx done`: tracked against the estimate when anything was tracked, the
/// dependents it released, and the next occurrence of a recurring task. A
/// closed task has no urgency to rank, so the cell goes (D126).
pub fn done(ctx: &Ctx, result: &Value, task: &Value, titles: &Titles, now: Timestamp) -> String {
    // When it was done, as a calendar day (P1b: the moment reaches the human
    // surface) — through `day_ago`, the past-facing half of the vocabulary,
    // which prints no clock. `due_cell` spells a deadline, and a deadline's
    // clock is UTC: rendered at 18:22 CEST it said `done today 16:22`, which
    // reads as the wall clock and is wrong by the offset (D126 l).
    let when = field_ts(result, "completed")
        .map(|c| format!("done {}", day_ago(c, now)))
        .unwrap_or_else(|| "done".to_string());
    let mut card = Card::new(task, outcome(ctx, &when));
    card.context.urgency = false;
    let est = s(result, "estimate");
    if let Some(f) = tracked_fact(ctx, &s(result, "tracked"), &est, Weight::Unchanged) {
        card.lead.push(f);
        if !est.is_empty() {
            card.context.est = false;
        }
    }
    card.below = released(ctx, result, titles);
    if let Some(sp) = result.get("spawned") {
        let when = field_ts(sp, "due")
            .map(|d| format!("next, due {}", due_cell(d, now)))
            .or_else(|| {
                field_ts(sp, "scheduled").map(|d| format!("next, sched {}", due_cell(d, now)))
            })
            .unwrap_or_else(|| "next".to_string());
        card.below.push(moved(
            ctx,
            None,
            sid(sp),
            Fact::role(ctx, "accent", &when),
            &Titles::new(),
        ));
    }
    draw(ctx, card, now)
}

#[cfg(test)]
mod tests;
