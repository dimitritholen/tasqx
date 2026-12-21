//! The date grammar and the duration helpers, one file per topic. This one holds
//! the fixed instant they share.

use super::*;
use jiff::Timestamp;

mod clock_times;
mod dates;
mod durations;
mod names;

/// Fixed reference: Wednesday, 2026-07-15T12:00:00Z.
fn now() -> Timestamp {
    "2026-07-15T12:00:00Z".parse().unwrap()
}

/// The parser reads no zone (D132), so this suite is machine-independent
/// as written. `tests/utc_clock.rs` proves that under a non-UTC `TZ`.
fn p(s: &str) -> String {
    parse_when(s, now()).unwrap()
}
