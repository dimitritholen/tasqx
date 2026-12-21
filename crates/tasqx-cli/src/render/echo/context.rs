//! `list`'s facts, which a card prints after the change.

use jiff::Timestamp;
use serde_json::Value;
use tasqx_core::filter::overdue_at;

use crate::render::echo::fact::{exact_duration, plus, quiet, tag_list, Fact};
use crate::render::{due_cell, field_ts, s, status_is_open, urgency_meter, urgency_scale};
use crate::theme::Ctx;

/// Which of `list`'s facts a card draws after the change. A fact the change
/// already carries is switched off, so nothing is said twice (rule 11).
#[derive(Clone, Copy, Debug)]
pub(super) struct Context {
    pub(super) urgency: bool,
    pub(super) project: bool,
    pub(super) due: bool,
    pub(super) tags: bool,
    pub(super) est: bool,
    pub(super) recur: bool,
    pub(super) rev: bool,
}

impl Context {
    pub(super) const LIST: Context = Context {
        urgency: true,
        project: true,
        due: true,
        tags: true,
        est: true,
        recur: false,
        rev: false,
    };

    pub(super) const NONE: Context = Context {
        urgency: false,
        project: false,
        due: false,
        tags: false,
        est: false,
        recur: false,
        rev: false,
    };
}

/// Whether a fact is one the write set, drawn bold, or context beside it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Weight {
    Changed,
    Unchanged,
}

/// `list`'s urgency cell, `H ▄▄▄▄ 17.2` (D117c, D119), with the priority letter
/// bold when this write set the priority. Without Unicode the gauge goes and
/// the cell is `H 17.2`.
pub(super) fn urgency_fact(ctx: &Ctx, task: &Value, weight: Weight) -> Fact {
    let changed = weight == Weight::Changed;
    let urg = task.get("urgency").and_then(Value::as_f64).unwrap_or(0.0);
    let prio = task
        .get("priority")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
        .unwrap_or("-");
    let prio_role = match prio {
        "H" => "priority.H",
        "M" => "priority.M",
        "L" => "priority.L",
        _ => "muted",
    };
    // The letter's role is bold for H in every built-in, which on a card
    // would claim a change that did not happen: bold here is the write's.
    let mut style = ctx.theme.role(prio_role);
    style.bold = changed;
    let letter = style.paint(prio, &ctx.caps);
    // The ramp's top band is bold in every built-in, which on a card claimed
    // the write had moved the urgency (D126 b). The figure is never what a
    // write changed — the priority letter above is — so the band keeps its
    // hue and gives up its weight, here and on the meter below.
    let mut ramp = ctx.theme.ramp_style(urgency_scale(urg));
    ramp.bold = false;
    let figure = ramp.paint(&format!("{urg:.1}"), &ctx.caps);
    if !ctx.caps.unicode {
        return Fact::new(format!("{prio} {urg:.1}"), format!("{letter} {figure}"));
    }
    let (bar, track) = urgency_meter(urgency_scale(urg));
    Fact::new(
        format!("{prio} {bar}{track} {urg:.1}"),
        format!(
            "{letter} {}{} {figure}",
            ramp.paint(&bar, &ctx.caps),
            quiet(ctx, "muted", &track)
        ),
    )
}

pub(super) fn project_fact(ctx: &Ctx, task: &Value, weight: Weight) -> Option<Fact> {
    let changed = weight == Weight::Changed;
    let p = s(task, "project");
    if p.is_empty() {
        return None;
    }
    Some(if changed {
        Fact::changed(ctx, "project", &p)
    } else {
        Fact::role(ctx, "project", &p)
    })
}

/// [`due_cell`] for a write's echo: a clock it prints is tagged ` UTC`, because
/// every stored instant is UTC and a reader in another zone would take
/// `tomorrow 17:00` for their own clock (#1124). A day with no clock is
/// unchanged. The stored value is not touched.
pub(super) fn echo_cell(at: Timestamp, now: Timestamp) -> String {
    let cell = due_cell(at, now);
    if cell.contains(':') {
        format!("{cell} UTC")
    } else {
        cell
    }
}

/// `due Fri`, in `overdue` when an open task is past it, as its row in
/// `list` is.
pub(super) fn due_fact(ctx: &Ctx, task: &Value, now: Timestamp, weight: Weight) -> Option<Fact> {
    let changed = weight == Weight::Changed;
    let due = field_ts(task, "due")?;
    let cell = echo_cell(due, now);
    let late = overdue_at(due, now) && status_is_open(&s(task, "status"));
    let plain = format!("due {cell}");
    // A changed fact is bold whole, label and all; an unchanged one keeps
    // `list`'s weights, where only a late deadline is loud.
    let painted = match (late, changed) {
        (true, true) => ctx.paint("overdue", &plain),
        (false, true) => ctx.paint("card.strong", &plain),
        // An overdue deadline this write did not touch keeps `list`'s red and
        // loses its bold: the `overdue` role is bold by default, and on a card
        // bold is the write's alone (D126 b). Before this, `tag 48 +x` bolded
        // the deadline it had not moved and left the tag it added unbolded.
        (true, false) => format!(
            "{} {}",
            quiet(ctx, "card.label", "due"),
            quiet(ctx, "overdue", &cell)
        ),
        (false, false) => format!("{} {cell}", quiet(ctx, "card.label", "due")),
    };
    Some(Fact::new(plain, painted))
}

fn tags_fact(ctx: &Ctx, task: &Value) -> Option<Fact> {
    let tags = tag_list(task, "tags");
    if tags.is_empty() {
        return None;
    }
    Some(Fact::role(ctx, "tag", &plus(&tags)))
}

pub(super) fn est_fact(ctx: &Ctx, task: &Value, weight: Weight) -> Option<Fact> {
    let changed = weight == Weight::Changed;
    let est = s(task, "estimate");
    if est.is_empty() {
        return None;
    }
    let value = exact_duration(ctx, &est);
    let plain = format!("est {value}");
    let painted = if changed {
        ctx.paint("card.strong", &plain)
    } else {
        format!("{} {value}", quiet(ctx, "card.label", "est"))
    };
    Some(Fact::new(plain, painted))
}

pub(super) fn recur_fact(ctx: &Ctx, task: &Value) -> Option<Fact> {
    let rec = s(task, "recurrence");
    if rec.is_empty() {
        return None;
    }
    let mark = if ctx.caps.unicode { "↻" } else { "repeats" };
    Some(Fact::new(
        format!("{mark} {rec}"),
        format!("{} {rec}", quiet(ctx, "card.label", mark)),
    ))
}

/// `list`'s facts that are still to say, in `list`'s order.
pub(super) fn context_facts(
    ctx: &Ctx,
    task: &Value,
    c: Context,
    now: Timestamp,
) -> Vec<(Fact, u8)> {
    // The ranks are `next`'s (D125): what the reader loses without each, not
    // where it prints. Urgency and the deadline say why this task at all; the
    // project and the tags only say where it lives.
    let mut out: Vec<(Fact, u8)> = Vec::new();
    // A zero is not a fact (D126 c): no priority, no deadline and no age
    // score `- ▁▁▁▁ 0.0`, which says nothing.
    let urgent = task
        .get("urgency")
        .and_then(Value::as_f64)
        .is_some_and(|u| u > 0.0);
    if c.urgency && urgent {
        out.push((urgency_fact(ctx, task, Weight::Unchanged), 0));
    }
    if c.project {
        out.extend(project_fact(ctx, task, Weight::Unchanged).map(|f| (f, 3)));
    }
    if c.due {
        out.extend(due_fact(ctx, task, now, Weight::Unchanged).map(|f| (f, 1)));
    }
    if c.tags {
        out.extend(tags_fact(ctx, task).map(|f| (f, 4)));
    }
    if c.est {
        out.extend(est_fact(ctx, task, Weight::Unchanged).map(|f| (f, 5)));
    }
    if c.recur {
        out.extend(recur_fact(ctx, task).map(|f| (f, 6)));
    }
    out
}

/// `rev N`, which `--expected-rev` needs (#188). Last in `list`'s order, and
/// never dropped: a narrow terminal lets `list`'s context go first.
pub(super) fn rev_fact(ctx: &Ctx, task: &Value, c: Context) -> Option<Fact> {
    let rev = task.get("_rev").and_then(Value::as_i64).filter(|_| c.rev)?;
    Some(Fact::role(ctx, "card.label", &format!("rev {rev}")))
}

#[cfg(test)]
mod tests;
