//! Native terminal charts (DESIGN.md §8) — pure clients of the core API.
//!
//! The core returns numbers (`event.list`, `task.list`); this module buckets
//! them and draws with Unicode block/braille glyphs, degrading to ASCII bars
//! under dumb/piped/legacy-console (the same `caps.unicode` signal the tables
//! use). Under `NO_COLOR` the glyphs are *kept* — NO_COLOR governs color only,
//! and the stream is still a Unicode-capable TTY — but color is dropped, so the
//! bars read in monochrome. Color comes from the active theme's
//! `urgency.ramp` / `accent` roles.
//!
//! The *data* functions (`throughput`, `heatmap`, `burndown`) are separated from
//! the glyph rendering so they can be unit-tested against a seeded event set.

use jiff::civil::Date;

mod burndown;
mod burndown_draw;
mod events;
mod heatmap;
mod heatmap_draw;
mod members;
mod step_line;
#[cfg(test)]
mod test_support;
mod throughput;
mod throughput_draw;

pub use burndown::{burndown, burndown_with_scope, RemainingPoint};
pub use burndown_draw::render_burndown;
pub use heatmap::{best_streak, current_streak, heatmap};
pub use heatmap_draw::render_heatmap;
pub(crate) use members::{lifecycle_moves, open_on, Lifecycle, LIFECYCLE_OPS};
pub use members::{members_of, Member};
pub use throughput::{throughput, velocity_4wk};
pub use throughput_draw::render_throughput;

/// Today's date on this machine (D377) — the anchor for every "last N" window.
pub fn today() -> Date {
    tasqx_core::datetime::local_day::local_date(crate::clock::now())
}

/// "day" for 1, "days" otherwise (#234 item 9) — shared by the heatmap streak
/// line and the burndown trend line, the two summary sentences people paste
/// into a standup note and the one place an ungrammatical "1 days" is public.
fn day_word(n: impl Into<i64>) -> &'static str {
    if n.into() == 1 {
        "day"
    } else {
        "days"
    }
}

/// The chart window length in WEEKS: an explicit `--weeks` wins, otherwise 52
/// for the year-shaped heatmap and 12 for everything else.
///
/// One function rather than a default per call site, because `chart` and
/// `heatmap` echo this number straight back as `"weeks"` in their JSON: a
/// second copy of the default is how the window that was drawn and the window
/// that was reported drift apart with nothing to catch it. It does not clamp —
/// see `MAX_CHART_WEEKS` in `command/parsers.rs` for why an out-of-range `--weeks` is
/// refused at parse time instead of quietly rewritten here.
pub fn default_weeks(is_year: bool, weeks: Option<usize>) -> usize {
    if let Some(w) = weeks {
        return w;
    }
    if is_year {
        52
    } else {
        12
    }
}
