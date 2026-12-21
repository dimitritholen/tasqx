//! Fitting a line of facts to the terminal: what goes, what is cut, what continues below.

use crate::columns;
use crate::columns::Column;
use crate::render::echo::fact::Fact;
use crate::render::{keep_ranked, truncate, width, wrap_words};
use crate::theme::Ctx;

/// Cells between two facts: one more than a table's [`columns::GAP`], so that
/// a fact's own inner spaces (`H ▄▄▄▄ 17.2`, `due Fri`) never read as a gap.
pub(super) const FACT_GAP: usize = 3;

pub(super) const GAP_SEP: &str = "   ";

/// What joins the members of one set (a tag set) that were laid out as facts
/// of their own so that a long set can continue on the next line.
pub(super) const MEMBER: &str = " ";

/// The cells in front of fact `i`.
fn gap_before(i: usize, f: &Fact) -> usize {
    if i == 0 {
        0
    } else {
        width(f.sep)
    }
}

/// How a fact gives way when its line is too narrow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Give {
    /// Never: the outcome, the change, `rev`. Past the edge it continues on
    /// the next line (see [`pack`]).
    Keep,
    /// Whole, by rank: `list`'s context, carrying the rank D125 gives it —
    /// what the reader loses without it, which is not where it prints.
    Drop(u8),
    /// Cut with an ellipsis down to [`CUT_FLOOR`] cells, and only then
    /// dropped: a title, which still identifies its task when cut.
    Cut,
}

/// Cells a cut title keeps before it is dropped instead.
const CUT_FLOOR: usize = 8;

/// A fact's width as a `columns::fit` column: `fit` counts its own GAP
/// between columns, so the card's gap before this fact rides on its width.
fn col_width(i: usize, f: &Fact) -> usize {
    (width(&f.plain) + gap_before(i, f)).saturating_sub(if i == 0 { 0 } else { columns::GAP })
}

/// Fit a line's facts into `budget` cells with the one fitter every table
/// uses (D120), in two passes over it. First `list`'s context goes, whole
/// and from the right; then, if the line is still too wide, a title gives
/// cells down to [`CUT_FLOOR`] and goes only after that. One pass would cut
/// the title while the context beside it survived, because `fit` shrinks
/// before it drops.
pub(super) fn fit_facts(ctx: &Ctx, all: &[(Fact, Give)], budget: usize) -> Vec<Fact> {
    let kept: Vec<&(Fact, Give)> = all
        .iter()
        .zip(drop_by_rank(all, budget))
        .filter(|(_, k)| *k)
        .map(|(f, _)| f)
        .collect();
    let second: Vec<Column> = kept
        .iter()
        .enumerate()
        .map(|(i, (f, give))| {
            let w = col_width(i, f);
            match give {
                Give::Cut => Column::drops(w, w.min(CUT_FLOOR + gap_before(i, f))),
                _ => Column::fixed(w),
            }
        })
        .collect();
    let widths = columns::fit(&second, budget);
    kept.iter()
        .enumerate()
        .zip(widths)
        .filter(|(_, w)| *w > 0)
        .map(|((i, (f, give)), w)| {
            let full = col_width(i, f);
            if *give == Give::Cut && w < full {
                cut(ctx, f, width(&f.plain) - (full - w))
            } else {
                f.clone()
            }
        })
        .collect()
}

/// Which facts survive the width, by D125's one rule for a line of facts
/// ([`keep_ranked`]): the droppable ones are taken in rank order and the first
/// that does not fit ends the line, so nothing less important survives a fact
/// that was dropped. The echo used to hand them to `columns::fit` as columns
/// that drop from the RIGHT, which is where they print and not what they are
/// worth: at 40 columns a 32-cell project name took the deadline with it, the
/// exact defect D125 wrote this rule to stop (`next_and_add_drop_facts_from_
/// the_least_important_up`).
///
/// Two things differ from `next`'s use of it. The facts that never drop (the
/// outcome, the change, `rev`) are not offered to the rule at all; they are
/// subtracted from the budget first. And `keep_ranked` always keeps its
/// lowest-ranked part, because a line with nothing on it says less — on a card
/// the outcome is already on the line, so a context fact with no room for it
/// is dropped rather than forced on.
fn drop_by_rank(all: &[(Fact, Give)], budget: usize) -> Vec<bool> {
    // Cells as they are actually printed — the fact plus the separator in
    // front of it. NOT `col_width`, which speaks `columns::fit`'s convention
    // (the shared gap subtracted, for `fit` to re-add between columns): fed to
    // `keep_ranked`, whose `sep` is then 0, that measure is two cells short
    // per fact, and the line kept facts that did not fit. It showed up as a
    // recurrence fact spilling onto a third line of a two-line card.
    let cells = |i: usize, f: &Fact| width(&f.plain) + gap_before(i, f);
    // A fact that never drops is spoken for before the rule runs, a title at
    // its full width: `list`'s context gives way first, and only then does the
    // title shrink (the second pass below).
    let reserved: usize = all
        .iter()
        .enumerate()
        .filter(|(_, (_, give))| !matches!(give, Give::Drop(_)))
        .map(|(i, (f, _))| cells(i, f))
        .sum();
    let avail = budget.saturating_sub(reserved);
    let droppable: Vec<(usize, usize, u8)> = all
        .iter()
        .enumerate()
        .filter_map(|(i, (f, give))| match give {
            Give::Drop(rank) => Some((i, cells(i, f), *rank)),
            _ => None,
        })
        .collect();
    let widths: Vec<usize> = droppable.iter().map(|(_, w, _)| *w).collect();
    let ranks: Vec<u8> = droppable.iter().map(|(_, _, r)| *r).collect();
    let kept = keep_ranked(&widths, &ranks, 0, avail);
    let mut out = vec![true; all.len()];
    for ((i, w, _), k) in droppable.iter().zip(kept) {
        out[*i] = k && *w <= avail;
    }
    out
}

/// A fact cut to `cells` with an ellipsis and painted in its own style.
fn cut(ctx: &Ctx, f: &Fact, cells: usize) -> Fact {
    let text = truncate(&f.plain, cells, ctx.caps.unicode);
    let painted = f
        .style
        .map_or_else(|| text.clone(), |st| st.paint(&text, &ctx.caps));
    Fact {
        plain: text,
        painted,
        ..f.clone()
    }
}

/// Facts laid into lines of at most `budget` cells, greedily and whole; every
/// line after the first starts `indent` cells in. A fact that will not fit
/// even a line of its own is wrapped at words by [`wrap_words`], each piece
/// painted in the fact's style, rather than run past the edge; only a fact of
/// several styles (none is that long) is left whole.
pub(super) fn pack(ctx: &Ctx, facts: &[Fact], budget: usize, indent: usize) -> Vec<Vec<Fact>> {
    let room = budget.saturating_sub(indent).max(12);
    let mut lines: Vec<Vec<Fact>> = vec![Vec::new()];
    let mut used = 0;
    for f in facts {
        let line = lines.last_mut().expect("never empty");
        let need = gap_before(line.len(), f) + width(&f.plain);
        if line.is_empty() || used + need <= budget {
            used += need;
            line.push(f.clone());
            continue;
        }
        match f.style {
            Some(style) if width(&f.plain) > room => {
                for piece in wrap_words(&f.plain, room) {
                    let mut p = Fact::styled(ctx, style, &piece);
                    p.sep = f.sep;
                    used = indent + width(&piece);
                    lines.push(vec![p]);
                }
            }
            _ => {
                used = indent + width(&f.plain);
                lines.push(vec![f.clone()]);
            }
        }
    }
    lines
}

pub(super) fn join(facts: &[Fact]) -> String {
    let mut out = String::new();
    for (i, f) in facts.iter().enumerate() {
        if i > 0 {
            out.push_str(f.sep);
        }
        out.push_str(&f.painted);
    }
    out
}

#[cfg(test)]
mod tests;
