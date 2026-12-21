//! Throughput as rows of bars.

use crate::chart::throughput::WeekBucket;
use crate::theme::Ctx;

/// Render a series the caller has already computed.
///
/// The series is a PARAMETER, not something this function derives for itself,
/// so `--json` and the sparkline are two views of one computation rather than
/// two computations that happen to agree today. (Same rule as `report`'s two
/// modes sharing one request object.)
///
/// `velocity` is likewise a parameter rather than derived from `buckets` here
/// (#234 item 4): the "4-wk" figure must come from the last four COMPLETE ISO
/// weeks regardless of how many weeks `--weeks` put on screen, and deriving it
/// from whatever `buckets` happened to hold made a 1-week window report a
/// single partial week's rate under a "4-wk" label. `buckets.last()` is always
/// the ISO week containing the anchor (`today` — see `throughput`'s window
/// construction), so it is marked "(partial)" unconditionally: "today" has, by
/// definition, not finished its week.
///
/// `store_empty` is a PARAMETER for the same reason: whether the store has
/// ever held a task is a fact about the whole store, and a real user whose
/// current window simply has no activity yet (a quiet week on an otherwise
/// long-lived store) produces the identical all-zero `buckets` a genuinely
/// fresh store does — only the caller, which already lists every task to
/// build `buckets`, can tell the two apart (#233.2).
pub fn render_throughput(
    ctx: &Ctx,
    buckets: &[WeekBucket],
    velocity: f64,
    store_empty: bool,
) -> String {
    // An entirely empty store is a fact, not a grid of zeros to draw —
    // twelve identical "added 0 done 0 net 0" rows plus "WIP steady" reads
    // as a broken tool, and `report` already has the right one-line
    // treatment for this.
    if store_empty {
        return "No events recorded yet — add a task to start the history.\n".to_string();
    }
    let max = buckets
        .iter()
        .map(|b| b.added.max(b.done))
        .max()
        .unwrap_or(0)
        .max(1);
    let width = 10usize;

    // The facts open the chart, where `list` and `agenda` put theirs (D117
    // rule 8), so the rows underneath are only rows.
    let recent_net: i64 = buckets.iter().rev().take(4).map(|b| b.net()).sum();
    let trend = if recent_net < 0 {
        "WIP trending down"
    } else if recent_net > 0 {
        "WIP trending up"
    } else {
        "WIP steady"
    };
    let mut out = format!(
        "{}   {}\n\n",
        ctx.paint("header", "weekly throughput"),
        ctx.paint(
            "muted",
            &format!(
                "4-wk velocity {velocity:.1} done/wk {m} {trend}",
                m = ctx.mid()
            )
        )
    );

    // A header row, once, instead of the words `added`, `done` and `net`
    // printed on every line — thirty-six of them on a twelve-week chart, each
    // saying what the column above it already said. D117 rule 11, and rule 12
    // for the role it is painted in: a column label is not a title.
    out.push_str(&ctx.paint(
        "table.label",
        &format!(
            "  {:<4}  {:>3} {:<width$}  {:>4} {:<width$}   {:>4}",
            "WEEK", "ADD", "", "DONE", "", "NET"
        ),
    ));
    out.push('\n');

    let last_idx = buckets.len().saturating_sub(1);
    for (i, b) in buckets.iter().enumerate() {
        // The counts sit LEFT of their bars and the bars are padded out to a
        // fixed cell budget, so every number in the column starts at the same
        // place. Drawn the other way round — a ragged-length bar and then its
        // number — each row's figures landed wherever that row's bar happened to
        // end, and the chart read as four columns that could not agree on where
        // they were. A bar is a magnitude; a magnitude belongs on a grid.
        let added_s = bar_cell(b.added, max, width, ctx, "accent");
        let done_s = bar_cell(b.done, max, width, ctx, "timer.active");
        let net = b.net();
        let net_s = if net > 0 {
            format!("+{net}")
        } else {
            net.to_string()
        };
        // The sign already says which way the week went, so "burning down"
        // beside a negative number is the same fact twice. `partial` stays:
        // nothing else on the row says the week is still running.
        let note = if i == last_idx { "  partial" } else { "" };
        // Padded first, painted second. `format!("{:<4}", painted)` counts the
        // escape bytes as width, so the cell comes out unpadded and every
        // column to its right drifts by however long the SGR happened to be —
        // the failure `render::cell` exists to prevent, rebuilt here.
        out.push_str(&format!(
            "  {}  {:>3} {added_s}  {:>4} {done_s}   {}{}\n",
            ctx.paint("muted", &format!("{:<4}", b.label())),
            b.added,
            b.done,
            ctx.paint("muted", &format!("{net_s:>4}")),
            ctx.paint("muted", note),
        ));
    }
    out
}

/// A painted bar padded out to its full `width` in cells — the fixed-size box
/// the row after it is aligned against.
///
/// The padding is added AFTER painting so the trailing spaces carry no SGR
/// state (a themed background would otherwise draw an empty bar as a filled
/// one, which is the opposite of what it means).
fn bar_cell(n: u32, max: u32, width: usize, ctx: &Ctx, role: &str) -> String {
    let b = bar(n, max, width, ctx);
    let filled = b.chars().count();
    format!(
        "{}{}",
        ctx.paint(role, &b),
        " ".repeat(width.saturating_sub(filled))
    )
}

/// A block-glyph bar of `n/max` over `width` cells, ASCII `#` when no Unicode.
fn bar(n: u32, max: u32, width: usize, ctx: &Ctx) -> String {
    if max == 0 {
        return String::new();
    }
    let filled = ((n as f64 / max as f64) * width as f64).round() as usize;
    // A week with one task in it rounds to nothing against a peak of
    // forty-four, and a bar of nothing reads exactly like a bar for zero. Any
    // non-zero count draws at least one cell: the number beside it carries the
    // magnitude, and what the bar has to carry is "this week was not empty".
    let filled = filled.max(usize::from(n > 0)).min(width);
    if ctx.caps.unicode {
        // `▄`, not `█`. A full block fills its cell top to bottom, so bars on
        // consecutive rows touch and a column of them reads as one L-shaped
        // mass rather than as a bar per week. The half block leaves a gap above
        // each bar, which is the only thing separating one row from the next in
        // a chart with no rules on it.
        "▄".repeat(filled)
    } else {
        "#".repeat(filled)
    }
}

#[cfg(test)]
mod tests;
