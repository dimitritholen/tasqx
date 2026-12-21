//! The card: the task, what happened to it, and what else moved.

use jiff::Timestamp;
use serde_json::Value;

use crate::render::echo::context::{context_facts, rev_fact, Context};
use crate::render::echo::fact::{quiet, sid, Fact};
use crate::render::echo::fit::{fit_facts, join, pack, Give, FACT_GAP, GAP_SEP};
use crate::render::echo::Titles;
use crate::render::{rail_marker, rail_role, s, truncate, width, wrap_words};
use crate::theme::Ctx;

/// A card: the task, what happened to it, and what else moved.
pub(super) struct Card<'a> {
    task: &'a Value,
    outcome: Fact,
    /// The change. Never dropped.
    pub(super) lead: Vec<Fact>,
    /// The user's own words (an annotation): wrapped, never cut.
    pub(super) words: Option<String>,
    /// Droppable, but only after `list`'s context has gone: detail belonging
    /// to the change, such as the title of the task that now blocks this one.
    /// It sits left of the context, and the fit drops from the right.
    pub(super) detail: Vec<(Fact, Give)>,
    pub(super) context: Context,
    pub(super) below: Vec<String>,
}

impl<'a> Card<'a> {
    pub(super) fn new(task: &'a Value, outcome: Fact) -> Card<'a> {
        Card {
            task,
            outcome,
            lead: Vec::new(),
            words: None,
            detail: Vec::new(),
            context: Context::LIST,
            below: Vec::new(),
        }
    }
}

/// The outcome word, bold.
pub(super) fn outcome(ctx: &Ctx, text: &str) -> Fact {
    Fact::changed(ctx, "card.strong", text)
}

/// A card's `#N  Title` line and second line are drawn fitted whenever the
/// output is a terminal, which is what gives it a width: a pipe has none. Not
/// "whenever it can draw Unicode", which sent a legacy console the pipe's
/// unfitted layout.
pub(super) fn on_terminal(ctx: &Ctx) -> bool {
    ctx.caps.ansi || ctx.caps.unicode
}

/// The rail cell of a card's second line or of a line under it: `▶`/`⊘` for a
/// task that is running or blocked, in the rail's colour.
fn state_glyph(ctx: &Ctx, task: &Value) -> Option<String> {
    rail_marker(task, ctx.caps.unicode).map(|(role, glyph)| quiet(ctx, role, glyph))
}

pub(super) fn draw(ctx: &Ctx, card: Card, now: Timestamp) -> String {
    let task = card.task;
    let id = format!("#{}", sid(task));
    let title = s(task, "title");
    let glyph = state_glyph(ctx, task);
    let fitted = on_terminal(ctx);
    let mut facts: Vec<(Fact, Give)> = vec![(card.outcome, Give::Keep)];
    facts.extend(card.lead.into_iter().map(|f| (f, Give::Keep)));
    facts.extend(card.detail);
    facts.extend(
        context_facts(ctx, task, card.context, now)
            .into_iter()
            .map(|(f, rank)| (f, Give::Drop(rank))),
    );
    facts.extend(rev_fact(ctx, task, card.context).map(|f| (f, Give::Keep)));

    // The rail is drawn where Unicode is; without it the glyph is `*`/`B` at
    // column 0 and an ordinary line starts at column 0.
    let (rail, rail_w) = if ctx.caps.unicode {
        (format!("{} ", quiet(ctx, rail_role(task), "▌")), 2)
    } else {
        (String::new(), 0)
    };
    let (cell, cell_w) = match glyph {
        Some(g) => (format!("{g} "), 2),
        None => (rail.clone(), rail_w),
    };
    let budget = if fitted {
        ctx.cols.saturating_sub(cell_w.max(rail_w)).max(20)
    } else {
        usize::MAX
    };
    let title = if fitted {
        truncate(
            &title,
            ctx.cols.saturating_sub(rail_w + width(&id) + 2),
            ctx.caps.unicode,
        )
    } else {
        title
    };
    let mut out = format!(
        "{rail}{}  {}",
        quiet(ctx, "card.label", &id),
        ctx.paint("card.strong", &title)
    )
    .trim_end()
    .to_string();
    out.push('\n');

    let continuation = |indent: usize| format!("{rail}{}", " ".repeat(indent));
    if let Some(words) = &card.words {
        // The note is the whole of the change: wrapped under itself, and no
        // context after it, since facts trailing someone's sentence read as
        // part of it.
        let head: Vec<Fact> = facts
            .iter()
            .filter(|(_, give)| *give == Give::Keep)
            .map(|(f, _)| f.clone())
            .collect();
        let indent = width(
            &head
                .iter()
                .map(|f| f.plain.as_str())
                .collect::<Vec<_>>()
                .join(GAP_SEP),
        ) + FACT_GAP;
        let lines = if fitted {
            wrap_words(words, budget.saturating_sub(indent).max(12))
        } else {
            vec![words.clone()]
        };
        for (i, l) in lines.iter().enumerate() {
            if i == 0 {
                out.push_str(&format!("{cell}{}{GAP_SEP}{l}\n", join(&head)));
            } else {
                out.push_str(&format!("{}{l}\n", continuation(indent)));
            }
        }
    } else {
        let kept = fit_facts(ctx, &facts, budget);
        // A change too long for one line (a long tag set, several fields at
        // once) continues under itself rather than be cut, since the change
        // is what the echo is for.
        let indent = width(&kept[0].plain) + FACT_GAP;
        for (i, line) in pack(ctx, &kept, budget, indent).iter().enumerate() {
            if i == 0 {
                out.push_str(&format!("{cell}{}\n", join(line)));
            } else {
                out.push_str(&format!("{}{}\n", continuation(indent), join(line)));
            }
        }
    }
    for line in card.below {
        out.push_str(&line);
    }
    out
}

/// A line under a card for another task the write moved: its `▶`/`⊘` in the
/// rail column, then `#N  <what happened> · <title>`, the title cut to fit.
pub(super) fn moved(
    ctx: &Ctx,
    glyph: Option<(&str, &str)>,
    id: i64,
    what: Fact,
    titles: &Titles,
) -> String {
    let cell = match glyph {
        Some((role, g)) => format!("{} ", quiet(ctx, role, g)),
        None => "  ".to_string(),
    };
    let mut facts = vec![
        (Fact::role(ctx, "card.label", &format!("#{id}")), Give::Keep),
        (Fact { sep: TWO, ..what }, Give::Keep),
    ];
    if let Some(title) = titles.get(&id).filter(|t| !t.is_empty()) {
        facts.push((Fact::detail(ctx, title), Give::Cut));
    }
    // The same fit as the card's line, over the cells after the rail column.
    let facts = if on_terminal(ctx) {
        fit_facts(ctx, &facts, ctx.cols.saturating_sub(2))
    } else {
        facts.into_iter().map(|(f, _)| f).collect()
    };
    format!("{cell}{}\n", join(&facts))
}

/// What sits between a moved task's id and what happened to it.
const TWO: &str = "  ";

pub(super) fn blocked_glyph(ctx: &Ctx) -> (&'static str, &'static str) {
    ("danger", if ctx.caps.unicode { "⊘" } else { "B" })
}

/// The others a closing verb released (D11, D69).
pub(super) fn released(ctx: &Ctx, result: &Value, titles: &Titles) -> Vec<String> {
    result
        .get("unblocked")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_i64)
                .map(|n| moved(ctx, None, n, Fact::role(ctx, "accent", "unblocked"), titles))
                .collect()
        })
        .unwrap_or_default()
}
