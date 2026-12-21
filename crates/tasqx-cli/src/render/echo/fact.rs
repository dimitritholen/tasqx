//! One fact on a card: its text as measured, and as painted.

use jiff::Timestamp;
use serde_json::Value;
use tasqx_core::markdown::dur_compact;

use crate::render::echo::fit::GAP_SEP;
use crate::render::san;
use crate::theme::{Ctx, Style};

/// One fact on a card's second line: its text as measured, and as painted.
#[derive(Clone, Debug)]
pub(super) struct Fact {
    pub(super) plain: String,
    pub(super) painted: String,
    /// What joins it to the fact before it: a gap for a fact of its own,
    /// ` · ` for the detail of the one before, one space for the next member
    /// of the same set.
    pub(super) sep: &'static str,
    /// The one style the whole fact is painted in, when it has one, so a fact
    /// too long for a line can be wrapped and each piece painted alike.
    pub(super) style: Option<Style>,
}

impl Fact {
    pub(super) fn new(plain: impl Into<String>, painted: impl Into<String>) -> Fact {
        Fact {
            plain: plain.into(),
            painted: painted.into(),
            sep: GAP_SEP,
            style: None,
        }
    }

    pub(super) fn styled(ctx: &Ctx, style: Style, text: &str) -> Fact {
        Fact {
            plain: text.to_string(),
            painted: style.paint(text, &ctx.caps),
            sep: GAP_SEP,
            style: Some(style),
        }
    }

    /// The detail of the fact before it, such as the title of the task that
    /// blocks this one: `blocked by #50 · Fix the thing`.
    pub(super) fn detail(ctx: &Ctx, text: &str) -> Fact {
        Fact {
            sep: attach(ctx),
            ..Fact::role(ctx, "card.label", text)
        }
    }

    /// A fact in one role, and never bold: bold is the write's (D126), and
    /// several roles carry bold of their own (`danger`, and most of `mono`).
    pub(super) fn role(ctx: &Ctx, role: &str, text: &str) -> Fact {
        Fact::styled(ctx, quiet_style(ctx, role), text)
    }

    /// A fact the write changed: its role, made bold.
    pub(super) fn changed(ctx: &Ctx, role: &str, text: &str) -> Fact {
        // And never dim: `mono` paints `project` dim, and bold on dim
        // renders dim, which hid the change it was meant to mark.
        let mut style = ctx.theme.role(role).bold();
        style.dim = false;
        Fact::styled(ctx, style, text)
    }
}

/// A role's style without its bold.
fn quiet_style(ctx: &Ctx, role: &str) -> Style {
    let mut style = ctx.theme.role(role);
    style.bold = false;
    style
}

/// Text in a role, never bold (see [`Fact::role`]).
pub(super) fn quiet(ctx: &Ctx, role: &str, text: &str) -> String {
    quiet_style(ctx, role).paint(text, &ctx.caps)
}

/// What joins a detail to the fact it details: ` · `, or ` - ` in ASCII.
pub(super) fn attach(ctx: &Ctx) -> &'static str {
    if ctx.caps.unicode {
        " · "
    } else {
        " - "
    }
}

/// What introduces the pointer after a note: ` — `, or ` - ` in ASCII.
pub(super) fn dash(unicode: bool) -> &'static str {
    if unicode {
        " — "
    } else {
        " - "
    }
}

/// A duration a reader compares against an estimate: `3h41`, `52m`, `4h`,
/// by `dur_compact`, the spelling every human surface gives a tracked time or
/// an estimate. `detail.time_format = iso` still prints the ISO text.
pub(super) fn exact_duration(ctx: &Ctx, iso: &str) -> String {
    if ctx.time_format == tasqx_core::markdown::TimeFormat::Iso {
        return iso.to_string();
    }
    dur_compact(secs(iso))
}

/// How long a timer has been running, `for 12m`, exact to the minute.
///
/// The echo used to answer "since when" with `due_cell`, which spells a
/// deadline's clock in UTC: at 18:22 CEST a timer started a minute earlier
/// read `since today 18:21` only by luck of the offset, and `16:21` in fact.
/// Elapsed time has no timezone to be wrong about, and it is the answer to the
/// question a re-run `start` raises (D126 l).
pub(super) fn running_for(ctx: &Ctx, since: Timestamp, now: Timestamp) -> Option<Fact> {
    let secs = (now.as_second() - since.as_second()).max(0);
    // A zero prints as nothing (D126 c): inside the first second `for 0s` is
    // the zero that rule is about, and `already running` on its own already
    // says everything true of a timer that has just started.
    if secs == 0 {
        return None;
    }
    let value = dur_compact(secs);
    Some(Fact::new(
        format!("for {value}"),
        format!("{} {value}", quiet(ctx, "card.label", "for")),
    ))
}

pub(super) fn sid(v: &Value) -> i64 {
    v.get("short_id").and_then(Value::as_i64).unwrap_or(0)
}

pub(super) fn secs(iso: &str) -> i64 {
    tasqx_core::datetime::duration_secs(iso).unwrap_or(0).max(0)
}

pub(super) fn tag_list(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(san).collect())
        .unwrap_or_default()
}

pub(super) fn plus(tags: &[String]) -> String {
    tags.iter()
        .map(|t| format!("+{t}"))
        .collect::<Vec<_>>()
        .join(" ")
}
