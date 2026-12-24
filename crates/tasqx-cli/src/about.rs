//! `tasqx about` — who made it, where to find it, and what build this is.
//!
//! The house style, on a screen whose every value is a thing to copy:
//! no rules drawn (rule 7); `header` for the title and `table.label` for the
//! labels (rule 12); and the author, the links and the paths at the terminal's
//! own foreground, because they are what the row is read for (rule 1).
//!
//! **A value here is copied text.** A URL, a store path, a build id pasted into
//! an issue: none is ever wrapped, cut or decorated. A terminal too narrow for
//! one overflows instead — the manual's `verbatim` rule (D123), on the screen
//! where every row is verbatim.

use crate::columns::{self, Column, GAP};
use crate::render::{pad, width};
use crate::theme::Ctx;

const AUTHOR: &str = "Dimitri Tholen";
const LINKEDIN: &str = "https://www.linkedin.com/in/dimitri-tholen-436825231/";
const GITHUB: &str = "https://github.com/dimitritholen/tasqx";
/// Where a row starts, as on every other page of this terminal.
const INDENT: usize = 2;

/// The facts the screen states, resolved once.
pub(crate) struct Facts {
    /// What `--version` prints: crate version plus the commit it was built
    /// from. The same constant, never a second source — a credits screen that
    /// disagreed with `--version` about the build would be worse than silent.
    pub version: &'static str,
    /// The store this build WOULD open, resolved read-only: `db_path` creates
    /// the platform data directory on its way, and a screen that only says
    /// where things are must not author one.
    pub store: String,
    /// The time zone of the times that are typed and shown (D382).
    pub zone: String,
    /// `$TASQX_NOW`, when this process is running on a pinned clock (D149) —
    /// `None` on the wall clock, which is every ordinary run.
    ///
    /// The screen already answers "which store am I about to write to"; a pin
    /// changes what gets written INTO it, since a task added under one is
    /// stamped with the pinned instant. So the same screen answers "on which
    /// clock", or the hazard is invisible. The value is copied text, like the
    /// store path above it.
    ///
    /// The INSTANT alone, with no prose and no separator: those are the
    /// renderer's, because the separator is [`Ctx::mid`] and depends on what
    /// the terminal can draw. A `·` baked in here would reach a non-Unicode
    /// console as mojibake on the one row that exists to be believed.
    pub pin: Option<String>,
}

impl Facts {
    pub(crate) fn gather() -> Facts {
        Facts {
            version: crate::VERSION,
            store: crate::backend::db_path_read_only()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|e| e),
            zone: tasqx_core::datetime::local_day::clock::zone_text(crate::clock::now()),
            pin: crate::clock::pin().map(|ts| ts.to_string()),
        }
    }
}

pub(crate) fn render(ctx: &Ctx, f: &Facts) -> String {
    // `times`: which clock a time that is typed or shown is on (D382), for who
    // works on a server or has `TZ` set: no other screen names it. `clock` sits
    // directly under it and appears only when the clock is pinned (D149): an
    // absent row is the ordinary case, and a row that said "wall clock" on
    // every run would be noise around the one state worth noticing.
    let clock;
    let mut rows: Vec<(&str, &str)> = vec![
        ("made by", AUTHOR),
        ("linkedin", LINKEDIN),
        ("github", GITHUB),
        ("build", f.version),
        ("store", &f.store),
        ("times", &f.zone),
    ];
    if let Some(pin) = &f.pin {
        // `ctx.mid()`, not a literal `·`: the separator is a capability, and a
        // legacy console that cannot draw it gets `-` like every other row on
        // every other screen.
        clock = format!("pinned by TASQX_NOW {} {pin}", ctx.mid());
        rows.push(("clock", &clock));
    }
    // `columns::fit` sizes the label column and the gap, as it does for every
    // other table here. Both columns are FIXED, for the same reason a number
    // is: a cut label is not a label, and a cut URL is a different URL. When
    // the row does not fit, it overflows rather than lose either.
    let w = columns::fit(
        &[
            Column::fixed(rows.iter().map(|(l, _)| width(l)).max().unwrap_or(0)),
            Column::fixed(rows.iter().map(|(_, v)| width(v)).max().unwrap_or(0)),
        ],
        ctx.cols.saturating_sub(INDENT),
    );
    let mut s = ctx.paint("header", "tasqx");
    s.push_str("\n\n");
    for (label, value) in rows {
        s.push_str(&format!(
            "{}{}{}{value}\n",
            " ".repeat(INDENT),
            ctx.paint("table.label", &pad(label, w[0])),
            " ".repeat(GAP),
        ));
    }
    s
}

#[cfg(test)]
mod tests;
