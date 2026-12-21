//! Drift guards for the command wiki under `docs/wiki/`.
//!
//! The wiki is prose with no generator behind it, exactly like the README —
//! and the README's history says what happens next: sentences go stale in the
//! commit that makes them wrong, and nothing in the build can see it. Prose
//! *content* still cannot be asserted, but two structural claims can be, and
//! both are the kind whose failure a visitor hits before anyone here does:
//! a command with no wiki section, and a link that 404s on the repo page.
//! A third is that every `tasqx …` command the wiki and the guides show
//! still parses (#705), and a fourth that every API method, MCP tool and
//! config key they name still exists (#707).
//!
//! Same conventions as `tests/readme`: deliberately minimal parsing (heading
//! prefixes and `](…)` spans, no markdown model), and every scan pins a floor
//! so an empty iteration cannot pass as a clean one.

#[path = "../common/mod.rs"]
mod common;

mod dashboard_page;
mod doc_commands;
mod doc_names;
mod fixture_excerpts;
mod page_structure;
mod reference_rosters;
mod support;
