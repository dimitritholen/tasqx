//! The heatmap as a grid of days, with its legend.

use jiff::civil::Date;

use crate::chart::day_word;
use crate::chart::heatmap::{best_streak, current_streak, DayCount};
use crate::theme::Ctx;

/// Render a day series the caller has already computed. See `render_throughput`.
///
/// `store_empty` is a PARAMETER for the same reason `velocity` is on
/// `render_throughput`: whether the store has ever held a task is a fact
/// about the whole store, not something a zero-filled `days` window can
/// stand in for. A real user whose current window simply has no completions
/// yet — the first week of an otherwise long-lived store — produces the
/// identical all-zero `days` a genuinely fresh store does; only the caller,
/// which already lists every task to build `days` in the first place, can
/// tell the two apart (#233.2, and the collision it had with #234 item 8's
/// deliberately all-zero, all-future single-week fixture).
pub fn render_heatmap(ctx: &Ctx, days: &[DayCount], anchor: Date, store_empty: bool) -> String {
    if store_empty {
        return "No events recorded yet — add a task to start the history.\n".to_string();
    }
    let weeks_n = days.len() / 7;

    let mut out = String::new();
    out.push_str(&ctx.paint(
        "header",
        &format!("Completions {} last {weeks_n} weeks", ctx.mid()),
    ));
    out.push_str(&format!("   {}\n", heatmap_legend(ctx)));

    // A month strip over the columns. Twelve weeks of grid with no date on it
    // anywhere is a shape a reader cannot place: "when was that gap" has no
    // answer. A label is written once, at the first column whose week opens a
    // new month, and only where it fits without colliding with the last one.
    const ROW: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let mut months = String::new();
    let mut last_month: Option<i8> = None;
    let mut written = 0usize; // columns of `months` already committed
    for w in 0..weeks_n {
        let Some(dc) = days.get(w * 7) else { continue };
        let m = dc.date.month();
        let at = w * 2; // each column is a glyph plus its trailing space
        if last_month != Some(m) && at >= written {
            let name = tasqx_core::datetime::month_abbrev(m).unwrap_or("???");
            months.push_str(&" ".repeat(at - written));
            months.push_str(name);
            written = at + name.len();
        }
        last_month = Some(m);
    }
    out.push_str(&format!("      {}\n", ctx.paint("muted", &months)));
    let mut total = 0u32;
    for dc in days {
        total += dc.count;
    }
    for (wd, label) in ROW.iter().enumerate() {
        // Show alternate weekday labels only (Mon/Wed/Fri/Sun) to stay compact.
        let shown = if wd % 2 == 0 { *label } else { "   " };
        let mut line = format!("  {} ", ctx.paint("muted", shown));
        for w in 0..weeks_n {
            let idx = w * 7 + wd;
            if let Some(dc) = days.get(idx) {
                // #234 item 8: the grid is padded to whole weeks, so the
                // current (incomplete) week always carries a few days that
                // have not happened yet. Those must not draw as "zero
                // completions" — a day that has not occurred is not an idle
                // one — so they get their own blank glyph instead of `cell`'s
                // 0-count glyph.
                // Two glyphs per day, with no gap between days.
                //
                // A terminal cell is about twice as tall as it is wide, so one
                // glyph per day drew a grid of tall thin bars — the shape read
                // as twelve vertical stripes rather than as a calendar of days.
                // Two glyphs is a square, which is what a day should look like
                // beside the day next to it, and it costs the same two columns
                // the glyph-plus-separator already spent.
                if dc.date > anchor {
                    line.push_str(&ctx.paint("muted", "  "));
                } else {
                    line.push_str(&cell(dc.count, ctx));
                }
            }
        }
        out.push_str(&line);
        out.push('\n');
    }

    let cur = current_streak(days, anchor);
    let best = best_streak(days);
    out.push_str(&format!(
        "  {}\n",
        ctx.paint(
            "muted",
            &format!(
                "{a} {total} done {m} current streak {cur} {day} {m} best {best}",
                a = ctx.arrow(),
                m = ctx.mid(),
                day = day_word(cur),
            )
        )
    ));
    out
}

/// The heatmap's legend: one real grid swatch per level, not a description of
/// one.
///
/// It used to be a single string painted as ONE span in ONE role (`muted`),
/// so every bucket — the empty day and the busiest one alike — came out the
/// same dim slate colour and the same weight; only the glyph inside told them
/// apart, and in the `mono` theme even the swatch for "5+" was not bold like
/// the grid's own `5+` cells are. A legend is a key to the grid, so each
/// swatch is built by calling `cell` with a representative count for that
/// bucket — the exact function, and therefore the exact painted bytes, the
/// grid itself uses for a day at that level. Only the number labels beside
/// the swatches stay `muted`; they are captions, not data.
fn heatmap_legend(ctx: &Ctx) -> String {
    let dash = if ctx.caps.unicode { "–" } else { "-" };
    let entries: [(u32, String); 4] = [
        (0, "0".to_string()),
        (1, format!("1{dash}2")),
        (3, format!("3{dash}4")),
        (5, "5+".to_string()),
    ];
    let mut out = String::new();
    for (i, (level, label)) in entries.iter().enumerate() {
        if i > 0 {
            out.push_str("  ");
        }
        out.push_str(&cell(*level, ctx));
        out.push(' ');
        out.push_str(&ctx.paint("muted", label));
    }
    out
}

/// A density cell colored by the urgency ramp bucket for its count.
/// One day of the completion grid.
///
/// `░▒▓█` IS the scale — those four glyphs differ by ink density and nothing
/// else, which is what a magnitude wants. So the colour does not encode the
/// count a second time.
///
/// It used to: every non-zero cell went through `ramp_style`, which runs cold
/// to HOT, so five completions in a day were painted the same red this UI uses
/// for overdue and for danger. The best thing that can appear on this chart was
/// drawn in the colour reserved for the worst thing on every other one. Fixing
/// the direction alone would have left two channels carrying one number; taking
/// the colour off the variable entirely fixes both at once.
pub(super) fn cell(count: u32, ctx: &Ctx) -> String {
    let glyph = match count {
        0 => {
            if ctx.caps.unicode {
                '░'
            } else {
                '.'
            }
        }
        1..=2 => {
            if ctx.caps.unicode {
                '▒'
            } else {
                ':'
            }
        }
        3..=4 => {
            if ctx.caps.unicode {
                '▓'
            } else {
                '+'
            }
        }
        _ => {
            if ctx.caps.unicode {
                '█'
            } else {
                '#'
            }
        }
    };
    let g = glyph.to_string().repeat(2);
    if count == 0 {
        ctx.paint("muted", &g)
    } else {
        ctx.paint("accent", &g)
    }
}

#[cfg(test)]
mod tests;
