//! Golden tests for the MCP task-detail view.
//!
//! These compare the WHOLE output byte-for-byte rather than asserting on
//! fragments. The promise this feature makes is "the same task reads the same
//! for everyone", and a test that checks a substring cannot tell the difference
//! between that promise and a near-miss.
//!
//! Each module in `markdown_detail/` holds one part of the view; the options every
//! one of them renders with stand here.

use tasqx_scratch as _;

#[path = "markdown_detail/annotations.rs"]
mod annotations;
#[path = "markdown_detail/coverage.rs"]
mod coverage;
#[path = "markdown_detail/fields.rs"]
mod fields;
#[path = "markdown_detail/time_format.rs"]
mod time_format;
#[path = "markdown_detail/wire.rs"]
mod wire;

use tasqx_core::markdown::{DetailOpts, TimeFormat};

/// A fixed instant so relative formatting is testable. Nothing here calls the
/// clock: the renderer takes `now` as a parameter precisely so this is possible.
fn at(iso: &str) -> jiff::Timestamp {
    iso.parse().expect("fixture timestamp parses")
}

fn iso_opts() -> DetailOpts {
    DetailOpts {
        time: TimeFormat::Iso,
        now: at("2026-07-29T11:00:00Z"),
    }
}
