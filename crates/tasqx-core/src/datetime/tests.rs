//! The date grammar and the duration helpers, one file per topic. This one holds
//! the fixed instant they share.

use super::*;
use jiff::Timestamp;

mod clock_times;
mod dates;
mod durations;
mod local_clocks;
mod names;

/// Fixed reference: Wednesday, 2026-07-15T12:00:00Z.
fn now() -> Timestamp {
    "2026-07-15T12:00:00Z".parse().unwrap()
}

/// These run in UTC, which `.cargo/config.toml` sets. `local_clocks` pins other
/// zones, and `tests/local_clock.rs` runs in one.
fn p(s: &str) -> String {
    parse_when(s, now()).unwrap()
}
